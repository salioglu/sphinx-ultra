use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::config::{config_type, registered_name, BuildConfig, Setting};
use crate::confval_registry::REGISTRY;
use crate::html::pytext::PyLiteral;
// Python 3.12's keywords (`keyword.kwlist`), which no assignment binds:
// before a colon, one starts a compound statement's one-line body
// (`else: x = 1`), not an annotated assignment.
use crate::py::expr::KEYWORDS;

/// Python configuration parser for conf.py files.
///
/// This is a *parser*, not an executor: it handles the declarative subset of
/// Python used by typical conf.py files (assignments of literals, including
/// multi-line lists/dicts/tuples, string concatenation, and triple-quoted
/// strings). Every construct it cannot handle produces a [`ConfigWarning`] —
/// silent dropping is banned. Full execution arrives with the Python sidecar
/// (ROADMAP M5).
pub struct PythonConfigParser {
    conf_namespace: HashMap<String, serde_json::Value>,
    warnings: Vec<ConfigWarning>,
    /// For a key of [`MUST_EVALUATE`], the first statement since the last
    /// one this reader evaluated for it that binds it to something it
    /// cannot evaluate, the first such deferred one ([`Pending`]) a `-D`
    /// override replaces, and the first one none does
    /// ([`Unevaluable::overridable`]): at most three per key.
    unevaluable: Vec<Pending>,
    /// For every name the namespace holds, the Python type of the literal
    /// it holds (`type(value).__name__`, [`Self::literal_type`]).
    literal_types: HashMap<String, &'static str>,
    /// For a name the namespace holds a dict literal under, the order the
    /// literal wrote its keys in, which the dict's JSON form, sorted by
    /// key, does not keep: `source_suffix`'s first key is data
    /// ([`crate::config::SourceSuffix`]).
    dict_key_orders: HashMap<String, Vec<String>>,
    /// For a value Sphinx registers ([`registered_name`]) that the namespace
    /// holds: the literal with its order and its types, unless
    /// [`parse_python_literal_ordered`] rejects it.
    ordered_literals: BTreeMap<String, PyLiteral>,
    /// The names whose latest binding is a top-level dict literal this
    /// reader evaluated, and no statement since has named
    /// ([`Self::plain_dict_item`]).
    plain_dicts: HashSet<String>,
    /// The names a statement in a `def` or a `class` body has named: a
    /// call may rebind them at any later point ([`Self::plain_dict_item`]).
    rebindable: HashSet<String>,
    /// Whether a statement has reached the module's namespace otherwise
    /// than by name (`globals()`, `exec`, a star import, ...): no name is
    /// then known to hold a plain dict ([`Self::plain_dict_item`]).
    namespace_reached: bool,
    /// The values Sphinx registers whose value at the end of `conf.py` is
    /// not known, each with whether no later assignment makes it known
    /// ([`Self::watch`]).
    uncertain: HashMap<&'static str, bool>,
    /// The names a statement so far has bound to what reaches the module's
    /// namespace ([`names_bound_to_a_reach`]): a statement that holds one
    /// reaches it too ([`Self::watch`]).
    tainted: HashSet<String>,
    /// The names in the code of a `def`, a `class` or a `lambda` so far,
    /// which may run at any later point.
    deferred: HashSet<String>,
    /// What [`unloadable`] says of the file last read, kept here because
    /// the caller prints it when the parse fails too.
    unloadable: Option<Unloadable>,
}

/// The names a statement that reaches the module's namespace otherwise
/// than by a name it binds holds ([`PythonConfigParser::plain_dict_item`]).
const NAMESPACE_REACHES: [&str; 14] = [
    "globals",
    "vars",
    "locals",
    "exec",
    "eval",
    "compile",
    "setattr",
    "delattr",
    "__dict__",
    "__import__",
    "modules",
    "builtins",
    "__builtins__",
    "__globals__",
];

/// The names a statement that looks an attribute, an item or a module up by
/// a name in a string holds: `getattr(b, 'exec')`.
const ATTRIBUTE_LOOKUPS: [&str; 10] = [
    "getattr",
    "__getattribute__",
    "attrgetter",
    "methodcaller",
    "itemgetter",
    "import_module",
    "import_object",
    "locate",
    "resolve_name",
    "f_globals",
];

/// An [`Unevaluable`] binding while the parse goes on.
#[derive(Debug, Clone)]
struct Pending {
    binding: Unevaluable,
    /// Whether the module's name is bound once the statements so far have
    /// run: a top-level statement binds it whenever `conf.py` runs, one in
    /// a block may not.
    definite: bool,
    /// Whether the binding runs when something calls the function it is
    /// in (`setup(app)`, an event handler), or changes an attribute or an
    /// item of another object (`app.config.rst_prolog`,
    /// `app.config['rst_prolog']`, `setattr(...)`): after every top-level
    /// statement, so no later statement binds the key again.
    deferred: bool,
}

/// The keys whose `conf.py` value this reader must evaluate or fail the
/// configuration with, unless a `-D` override sets them and replaces what
/// `conf.py` binds them to (wave 5a T17b; [`Unevaluable::overridable`]):
/// Sphinx reads `rst_prolog` and `rst_epilog` around every document, and
/// `source_suffix` decides which files are documents (T17c-06, under
/// ruling D2), so a value dropped would read the project differently. In
/// this order: a statement's bindings of two keys on one line are
/// reported in it.
const MUST_EVALUATE: [&str; 3] = ["rst_prolog", "rst_epilog", "source_suffix"];

/// The keys whose values Sphinx's discovery joins, `exclude_patterns +
/// templates_path + get_asset_paths()` (the HTML builder's
/// `html_extra_path + html_static_path`), and whose `include_patterns` it
/// matches (`find_files`, `SP/sphinx/environment/__init__.py:488-495`).
pub const DISCOVERY_KEYS: [&str; 5] = [
    "exclude_patterns",
    "include_patterns",
    "templates_path",
    "html_static_path",
    "html_extra_path",
];

/// A conf.py construct that could not be parsed and was dropped.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ConfigWarning {
    /// 1-based line in conf.py where the construct starts.
    pub line: usize,
    pub message: String,
    /// The module-level name whose value was dropped, for an assignment or
    /// an import that binds one.
    pub key: Option<String>,
}

/// A statement binding a key of [`MUST_EVALUATE`] (`rst_prolog`,
/// `rst_epilog`, `source_suffix`) that this reader cannot evaluate: a
/// configuration error, unless it is
/// [`Self::overridable`] and a `-D` override sets the key
/// ([`crate::config::BuildConfig::check_evaluated`]), as Sphinx then
/// never reads what `conf.py` bound it to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unevaluable {
    /// The key the statement binds.
    pub key: &'static str,
    /// 1-based line in conf.py where the statement starts.
    pub line: usize,
    /// Why the reader cannot evaluate it.
    pub reason: String,
    /// The configuration file's name, as the message names it
    /// (`conf.py`); empty for a parse of a text with no file.
    pub file: String,
    /// Whether a `-D` override of the key replaces the binding, as it
    /// replaces any binding of the module's name: Sphinx 9.1.0's
    /// `Config.__getattr__` takes the override before `conf.py`'s
    /// namespace (`config.py:446-465`), which an item of `globals()`
    /// binds too, and one of `vars()` or `locals()` at the top level
    /// (scratch `t17b-fix3/specs/globals_*`, `vars_module*`,
    /// `locals_module*`). A binding of an attribute or an item named like
    /// the key, or a `setattr` call naming it, is not replaced. On
    /// Sphinx's configuration (`app.config.rst_prolog = ...` in
    /// `setup(app)`, `config.rst_epilog += ...` in a `config-inited`
    /// handler, `app.config['rst_prolog'] = ...`, `setattr(app.config,
    /// 'rst_prolog', ...)`), `Config.__setattr__` (`:434-444`, which
    /// `__setitem__` calls, `:481-482`) stores it in the instance's
    /// `__dict__`, which Python reads before it ever calls `__getattr__`,
    /// so Sphinx reads it over any override (`t17b-fix2/specs/attr_*`,
    /// `t17b-fix3/specs/item_setup*`, `setattr_setup*`); a `del` of it
    /// crashes Sphinx (`del_item_setup*`). This reader cannot tell any
    /// other object from Sphinx's configuration, so it takes no override
    /// for those either.
    pub overridable: bool,
}

impl std::fmt::Display for Unevaluable {
    /// The configuration error as sphinx-build mode words it
    /// ([`Unevaluable::write_message`]).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.write_message(f, false)
    }
}

impl Unevaluable {
    /// The configuration error as the native subcommand words it, which
    /// takes no `-D`: the override it offers is spelled in the sphinx-build
    /// form of the command ([`Unevaluable::write_message`]).
    pub fn native_message(&self) -> String {
        struct Native<'a>(&'a Unevaluable);
        impl std::fmt::Display for Native<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.write_message(f, true)
            }
        }
        Native(self).to_string()
    }

    /// The configuration error: Sphinx names its configuration file the
    /// same way when it cannot compile it, `(conf.py, line N)`. It offers
    /// the `-D` override that builds without an edit to `conf.py` only for
    /// a binding the override replaces; any other changes an attribute or
    /// an item of that name, of Sphinx's configuration or of an object
    /// this reader cannot tell from it, which no override replaces. With
    /// `native`, for the native subcommand, which has no `-D`, the
    /// override is offered as the sphinx-build form of the command.
    fn write_message(&self, f: &mut std::fmt::Formatter<'_>, native: bool) -> std::fmt::Result {
        let file = if self.file.is_empty() {
            "conf.py"
        } else {
            &self.file
        };
        let key = self.key;
        let (literals, rescue) = match key {
            // `source_suffix` is typed `Any`: an override is the text as
            // given, which `convert_source_suffix` makes one suffix of
            // reStructuredText (S/t19b8a/specs/ss_concat_D*.json).
            "source_suffix" => (
                "source_suffix must be a string, list, tuple or dict literal",
                " (the override is one suffix, read as reStructuredText)",
            ),
            _ => ("rst_prolog and rst_epilog must be string literals", ""),
        };
        write!(
            f,
            "cannot evaluate {key} ({file}, line {line}: {reason}): sphinx-ultra reads conf.py \
             without running it, so {literals}; ",
            line = self.line,
            reason = self.reason,
        )?;
        if self.overridable && native {
            write!(
                f,
                "run `sphinx-ultra SOURCEDIR OUTPUTDIR -D {key}=...` (`sphinx-ultra build` takes \
                 no -D) to build without editing conf.py{rescue}"
            )
        } else if self.overridable {
            write!(
                f,
                "set it with -D {key}=... to build without editing conf.py{rescue}"
            )
        } else {
            write!(
                f,
                "conf.py changes an attribute or item of that name, which a -D {key}=... \
                 override does not replace, so edit conf.py"
            )
        }
    }
}

/// A statement of conf.py on which Sphinx 9.1.0 crashes while it sets its
/// configuration up (decision 13), after running conf.py: the binding of a
/// key of [`MUST_EVALUATE`] this reader also records as
/// [`Unevaluable`], which no `-D` override replaces, and that Sphinx
/// cannot carry out ([`PythonConfigParser::config_crashes`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigCrash {
    /// The key the statement binds.
    pub key: &'static str,
    /// 1-based line in conf.py where the statement starts.
    pub line: usize,
    /// When Sphinx runs the statement.
    pub point: ConfigCrashPoint,
    /// The crash Sphinx reports.
    pub crash: crate::rst::SphinxCrash,
}

/// When Sphinx 9.1.0 runs a [`ConfigCrash`]'s statement: it runs conf.py's
/// `setup(app)` (`SP/sphinx/application.py:309-316`), then logs the
/// ignored `-D` overrides (`:324`), then emits `config-inited` (`:325`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigCrashPoint {
    /// In `setup(app)`, before Sphinx logs anything about the
    /// configuration, with or without a `-D` override of the key.
    Setup,
    /// In a `config-inited` handler at the default priority, 500: after
    /// the override warnings and before every handler of Sphinx's own
    /// (790 and 800), unless a `-D` override sets the key.
    ConfigInited,
}

/// Represents a parsed conf.py configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfPyConfig {
    // Project information
    pub project: Option<String>,
    pub version: Option<String>,
    pub release: Option<String>,
    /// `today` (`config.py:227`), `None` when conf.py said nothing.
    pub today: Option<String>,
    /// `today_fmt` (`config.py:229`), `None` when conf.py said nothing or
    /// set it to `None`, both of which leave Sphinx's default.
    pub today_fmt: Option<String>,
    pub copyright: Option<String>,
    pub author: Option<String>,

    // General configuration
    pub extensions: Vec<String>,
    pub templates_path: Vec<String>,
    pub exclude_patterns: Vec<String>,
    pub include_patterns: Vec<String>,
    /// `source_suffix` as `convert_source_suffix` normalizes it, or what
    /// Sphinx makes of a value it cannot use; `None` when conf.py said
    /// nothing.
    pub source_suffix:
        Option<std::result::Result<crate::config::SourceSuffix, crate::config::SourceSuffixError>>,
    pub root_doc: Option<String>,
    pub language: Option<String>,
    pub locale_dirs: Vec<String>,
    pub gettext_compact: Option<bool>,

    // HTML output options
    pub html_theme: Option<String>,
    pub html_theme_options: HashMap<String, serde_json::Value>,
    pub html_title: Option<String>,
    pub html_short_title: Option<String>,
    pub html_logo: Option<String>,
    pub html_favicon: Option<String>,
    pub html_css_files: Vec<String>,
    pub html_js_files: Vec<String>,
    pub html_static_path: Vec<String>,
    pub html_extra_path: Vec<String>,
    pub html_use_index: Option<bool>,
    pub html_split_index: Option<bool>,
    pub html_copy_source: Option<bool>,
    pub html_show_sourcelink: Option<bool>,
    pub html_sourcelink_suffix: Option<String>,
    pub html_use_opensearch: Option<String>,
    pub html_file_suffix: Option<String>,
    pub html_link_suffix: Option<String>,
    pub html_show_copyright: Option<bool>,
    pub html_show_sphinx: Option<bool>,
    pub html_context: HashMap<String, serde_json::Value>,
    pub html_output_encoding: Option<String>,
    pub html_compact_lists: Option<bool>,
    pub html_secnumber_suffix: Option<String>,
    pub html_search_language: Option<String>,
    pub html_search_options: HashMap<String, serde_json::Value>,
    pub html_search_scorer: Option<String>,
    pub html_scaled_image_link: Option<bool>,
    pub html_baseurl: Option<String>,
    pub html_codeblock_linenos_style: Option<String>,
    pub html_math_renderer: Option<String>,
    pub html_math_renderer_options: HashMap<String, serde_json::Value>,

    // LaTeX output options
    pub latex_engine: Option<String>,
    pub latex_documents: Vec<(String, String, String, String, String)>,
    pub latex_logo: Option<String>,
    pub latex_appendices: Vec<String>,
    pub latex_domain_indices: Option<bool>,
    pub latex_show_pagerefs: Option<bool>,
    pub latex_show_urls: Option<String>,
    pub latex_use_latex_multicolumn: Option<bool>,
    pub latex_use_xindy: Option<bool>,
    pub latex_toplevel_sectioning: Option<String>,
    pub latex_docclass: HashMap<String, String>,
    pub latex_additional_files: Vec<String>,
    pub latex_elements: HashMap<String, String>,

    // ePub output options
    pub epub_title: Option<String>,
    pub epub_author: Option<String>,
    pub epub_language: Option<String>,
    pub epub_publisher: Option<String>,
    pub epub_copyright: Option<String>,
    pub epub_identifier: Option<String>,
    pub epub_scheme: Option<String>,
    pub epub_uid: Option<String>,
    pub epub_cover: Option<(String, String)>,
    pub epub_css_files: Vec<String>,
    pub epub_pre_files: Vec<(String, String)>,
    pub epub_post_files: Vec<(String, String)>,
    pub epub_exclude_files: Vec<String>,
    pub epub_tocdepth: Option<i32>,
    pub epub_tocdup: Option<bool>,
    pub epub_tocscope: Option<String>,
    pub epub_fix_images: Option<bool>,
    pub epub_max_image_width: Option<i32>,
    pub epub_show_urls: Option<String>,
    pub epub_use_index: Option<bool>,
    pub epub_description: Option<String>,
    pub epub_contributor: Option<String>,
    pub epub_writing_mode: Option<String>,

    // Extension-specific configurations
    pub extension_configs: HashMap<String, HashMap<String, serde_json::Value>>,

    // Build options
    pub needs_sphinx: Option<String>,
    pub needs_extensions: HashMap<String, String>,
    pub manpages_url: Option<String>,
    pub nitpicky: Option<bool>,
    pub nitpick_ignore: Vec<(String, String)>,
    pub nitpick_ignore_regex: Vec<(String, String)>,
    pub numfig: Option<bool>,
    pub numfig_format: HashMap<String, String>,
    pub numfig_secnum_depth: Option<i32>,
    pub math_number_all: Option<bool>,
    pub math_eqref_format: Option<String>,
    pub math_numfig: Option<bool>,
    pub tls_verify: Option<bool>,
    pub tls_cacerts: Option<crate::intersphinx::TlsCacerts>,
    pub user_agent: Option<String>,

    // The warning stream (`config.py:262-263`).
    /// `suppress_warnings` as written (a list or a tuple); empty when
    /// conf.py said nothing, which is also Sphinx's default.
    pub suppress_warnings: Vec<String>,
    /// `show_warning_types`, `None` when conf.py said nothing.
    pub show_warning_types: Option<bool>,
    /// `keep_warnings` (`config.py:261`), `None` when conf.py said nothing.
    pub keep_warnings: Option<bool>,
    /// `trim_doctest_flags` (`config.py:267`), `None` when conf.py said
    /// nothing.
    pub trim_doctest_flags: Option<bool>,

    // Smart quotes (`config.py:289-295`).
    /// `smartquotes`: `Some` for a conf.py bool only. `SphinxSmartQuotes`
    /// tests the value with `is False`
    /// (`SP/sphinx/transforms/__init__.py:389`), so any other value
    /// (`0`, `None`, `''`) leaves Sphinx's `True` in place.
    pub smartquotes: Option<bool>,
    /// `smartquotes_action`, `None` when conf.py said nothing.
    pub smartquotes_action: Option<String>,
    /// `smartquotes_excludes`, `None` when conf.py said nothing; a dict is
    /// read key by key, as `.get(key, [])` reads it.
    pub smartquotes_excludes: Option<crate::config::SmartquotesExcludes>,

    // The read-side keys (`config.py:257`, `:268`).
    /// `primary_domain`: `None` when conf.py said nothing, `Some(None)` for
    /// an explicit `primary_domain = None`.
    pub primary_domain: Option<Option<String>>,
    /// `highlight_language`, `None` when conf.py said nothing.
    pub highlight_language: Option<String>,
    /// `default_role`: `None` when conf.py said nothing, `Some(None)` for
    /// an explicit `default_role = None`.
    pub default_role: Option<Option<String>>,
    /// `math_numsep`, `None` when conf.py said nothing.
    pub math_numsep: Option<String>,
    /// `rst_prolog` (`config.py:266`): `None` when conf.py said nothing or
    /// set it to `None`, which Sphinx's reader reads alike. A value this
    /// reader cannot evaluate is in [`Self::unevaluable`].
    pub rst_prolog: Option<String>,
    /// `rst_epilog` (`config.py:265`), read as `rst_prolog` is.
    pub rst_epilog: Option<String>,
    /// The bindings of the keys of [`MUST_EVALUATE`] this reader could not
    /// evaluate ([`PythonConfigParser::unevaluable_bindings`]): a
    /// configuration error unless a `-D` override of the key replaces them
    /// ([`crate::config::BuildConfig::check_evaluated`]).
    #[serde(skip)]
    pub unevaluable: Vec<Unevaluable>,
    /// The statements on which Sphinx crashes as it sets its configuration
    /// up, in the order it runs them ([`PythonConfigParser::config_crashes`]).
    #[serde(skip)]
    pub config_crashes: Vec<ConfigCrash>,
    /// The Python type of the literal conf.py holds for each of the keys
    /// whose values Sphinx's discovery joins ([`DISCOVERY_KEYS`]), as
    /// [`PythonConfigParser::literal_type`] names it; a key conf.py gives no
    /// literal is not in it.
    #[serde(skip)]
    pub discovery_types: BTreeMap<&'static str, &'static str>,
    /// `(key, python type name)` for a true `rst_prolog` or `rst_epilog`
    /// that is no `str`, on which Sphinx's reader crashes
    /// ([`crate::config::BuildConfig::decoration_crashes`]).
    pub decoration_crashes: Vec<(String, String)>,

    // Object-signature / py-domain family. `None` means "conf.py did not
    // mention it", which is what keeps sphinx's own default in place —
    // notably distinct from `Some(0)` for the two line-length keys, where
    // the difference decides `PySigConfig::max_len`.
    pub maximum_signature_line_length: Option<i64>,
    pub python_maximum_signature_line_length: Option<i64>,
    pub python_trailing_comma_in_multi_line_signatures: Option<bool>,
    pub python_display_short_literal_types: Option<bool>,
    pub python_use_unqualified_type_names: Option<bool>,
    pub toc_object_entries: Option<bool>,
    pub toc_object_entries_show_parents: Option<String>,
    /// `source_encoding` as written, `None` when conf.py said nothing.
    pub source_encoding: Option<String>,
    pub add_function_parentheses: Option<bool>,
    pub add_module_names: Option<bool>,
    pub strip_signature_backslash: Option<bool>,
    pub modindex_common_prefix: Vec<String>,

    // intersphinx
    /// The raw `intersphinx_mapping` value, exactly as `conf.py` wrote it.
    /// Normalisation and validation happen in [`ConfPyConfig::to_build_config`],
    /// where a failure can abort configuration the way Sphinx's `ConfigError`
    /// aborts the build.
    pub intersphinx_mapping: serde_json::Value,
    pub intersphinx_disabled_reftypes: Option<Vec<String>>,
    pub intersphinx_resolve_self: Option<String>,
    pub intersphinx_cache_limit: Option<i64>,
    pub intersphinx_timeout: Option<f64>,

    // Internationalization
    pub gettext_uuid: Option<bool>,
    pub gettext_location: Option<bool>,
    pub gettext_auto_build: Option<bool>,
    pub gettext_additional_targets: Vec<String>,

    // Custom configurations (catch-all for extension-specific or custom settings)
    pub custom_configs: HashMap<String, serde_json::Value>,

    /// Every assignment the conf.py made, as parsed: the raw namespace the
    /// typed fields above are extracted from. Carried into
    /// [`BuildConfig::conf_values`].
    pub raw_values: BTreeMap<String, serde_json::Value>,

    /// The ordered literal of each value Sphinx registers that `raw_values`
    /// holds, where the ordered reader reads it. Carried into
    /// [`BuildConfig::conf_literals`].
    #[doc(hidden)]
    pub raw_literals: BTreeMap<String, PyLiteral>,

    /// The Python type of each value Sphinx registers that conf.py is known
    /// to give it. Carried into [`BuildConfig::conf_types`].
    #[doc(hidden)]
    #[serde(skip)]
    pub raw_types: BTreeMap<String, &'static str>,
}

impl PythonConfigParser {
    /// Create a new Python configuration parser
    pub fn new() -> Result<Self> {
        Ok(Self {
            conf_namespace: HashMap::new(),
            warnings: Vec::new(),
            unevaluable: Vec::new(),
            literal_types: HashMap::new(),
            dict_key_orders: HashMap::new(),
            ordered_literals: BTreeMap::new(),
            plain_dicts: HashSet::new(),
            rebindable: HashSet::new(),
            namespace_reached: false,
            uncertain: HashMap::new(),
            tainted: HashSet::new(),
            deferred: HashSet::new(),
            unloadable: None,
        })
    }

    /// What `conf.py` tells of `key`, a value Sphinx registers, or
    /// `extensions`.
    pub(crate) fn setting(&self, key: &str) -> Setting {
        if self.uncertain.contains_key(key) {
            Setting::Unknown
        } else if self.conf_namespace.contains_key(key) {
            Setting::Known
        } else {
            Setting::Unset
        }
    }

    /// Notes what `stmt`, at `indent` in `scopes`, tells of the values
    /// Sphinx registers and of `extensions` ([`watched_name`]). One it may bind is uncertain until a literal is
    /// assigned to it at the top level, unconditionally: an assignment
    /// binds its targets, when all are names ([`name_targets`]), any other
    /// statement may bind every name in it (an import too, whose names the
    /// parse warns about), and one that reaches the module's namespace
    /// otherwise than by name ([`reaches_namespace`]), or by one bound to
    /// such a reach ([`Self::tainted`]), every key. What a
    /// `def` or a `class` body may bind stays uncertain, as a call may bind
    /// it at any later point.
    fn watch(&mut self, stmt: &str, indent: usize, scopes: &[Scope]) {
        let (reached, in_a_body) = self.reach(stmt, !scopes.is_empty());
        // An `=` in a value that is no literal may be a walrus's.
        let target = name_targets(stmt)
            .filter(|(_, value)| !value.contains('=') || parse_python_literal_typed(value).is_ok());
        let bound: Vec<&'static str> = match &target {
            _ if reached => (REGISTRY.iter().map(|row| row.name))
                .chain(["extensions"])
                .collect(),
            Some((names, _)) => (names.iter())
                .filter(|name| binds_module_name(scopes, name))
                .filter_map(|name| watched_name(name))
                .collect(),
            None => (words_of(stmt).into_iter())
                .filter(|name| *name != "extensions" || may_change_extensions(stmt))
                .filter_map(watched_name)
                .collect(),
        };
        for name in bound {
            *self.uncertain.entry(name).or_default() |= in_a_body;
        }
        let Some((mut names, value)) = target.filter(|_| indent == 0 && scopes.is_empty()) else {
            return;
        };
        let shared = names.len() > 1;
        names.retain(|name| self.uncertain.get(*name) == Some(&false));
        if names.is_empty() {
            return;
        }
        let Ok((_, type_name)) = parse_python_literal_typed(value) else {
            return;
        };
        for name in names {
            // The items of a list two names hold may change through the
            // other name. Of the other keys only the type is asked.
            if !(shared && name == "epub_css_files" && type_name == "list") {
                self.uncertain.remove(name);
            }
        }
    }

    /// Whether `stmt` reaches the module's namespace, by itself
    /// ([`reaches_namespace`]) or by a tainted name its code holds, and
    /// whether what it binds may be bound at any later point: it is in a
    /// body (`in_a_body`), or it taints a name that a body before it holds.
    fn reach(&mut self, stmt: &str, in_a_body: bool) -> (bool, bool) {
        let code = code_of(stmt);
        let words = words_of(&code);
        let holds_a_reach = |text: &str| {
            words_of(text)
                .iter()
                .any(|word| NAMESPACE_REACHES.contains(word) || self.tainted.contains(*word))
        };
        let reached = reaches_namespace(stmt) || holds_a_reach(&code);
        let bound = match reached {
            true => names_bound_to_a_reach(&code, holds_a_reach),
            false => Vec::new(),
        };
        let deferred = bound.iter().any(|name| self.deferred.contains(*name));
        self.tainted.extend(bound.into_iter().map(str::to_string));
        let holds_a_body = ["def", "class", "lambda"].iter().any(|k| words.contains(k));
        if in_a_body || holds_a_body {
            let words = words.into_iter().map(str::to_string);
            self.deferred.extend(words);
        }
        (reached, in_a_body || deferred)
    }

    /// Whether `stmt`, at `indent` in `scopes`, assigns only items of a
    /// plain dict, named like a key of [`MUST_EVALUATE`] or not, which
    /// binds none of the keys however it names them: the statement is at
    /// the module's top level, a plain assignment whose every target is an
    /// item of one bare name, and the latest binding of that name this
    /// reader holds is a dict literal it evaluated, which no statement
    /// since has named ([`Self::plain_dicts`]). Such a dict is neither
    /// Sphinx's configuration nor the module's namespace
    /// (`html_context['source_suffix'] = source_suffix`; Sphinx 9.1.0 builds,
    /// scratch tfinal/fix1/item5/ctx_item_suffix.out). Any other item named
    /// like a key stays a binding no override replaces (ruling R10). Also
    /// notes what `stmt` tells of the names: one it names is no longer
    /// known to hold a plain dict, unless it is that statement's dict; one
    /// a body names may be rebound by a call; a reach into the namespace
    /// forgets every name.
    fn plain_dict_item(&mut self, stmt: &str, indent: usize, scopes: &[Scope]) -> bool {
        let words = words_of(stmt);
        if reaches_namespace(stmt) {
            self.namespace_reached = true;
        }
        if !scopes.is_empty() {
            self.rebindable
                .extend(words.iter().map(|word| word.to_string()));
        }
        let base = (indent == 0 && scopes.is_empty())
            .then(|| dict_item_base(stmt))
            .flatten()
            .filter(|base| {
                !self.namespace_reached
                    && self.plain_dicts.contains(*base)
                    && !self.rebindable.contains(*base)
            });
        self.plain_dicts
            .retain(|name| Some(name.as_str()) == base || !words.contains(name.as_str()));
        base.is_some()
    }

    /// Constructs dropped during the last parse (never silently discarded).
    pub fn warnings(&self) -> &[ConfigWarning] {
        &self.warnings
    }

    /// Why Sphinx cannot load the file the last parse read, when its text
    /// shows it.
    pub(crate) fn unloadable(&self) -> Option<&Unloadable> {
        self.unloadable.as_ref()
    }

    /// The Python type (`type(value).__name__`: `str`, `bytes`, `int`,
    /// `float`, `bool`, `NoneType`, `list`, `tuple`, `dict`) of the literal
    /// the namespace holds for `key`, or `None` when it holds nothing for
    /// it. Its JSON form cannot always tell: a tuple's is an array, as a
    /// list's is, and a `bytes` reads as the `str` its bytes are the
    /// Latin-1 code points of, or as no value for `rst_prolog` and
    /// `rst_epilog` when it is empty. Sphinx reads the type: its type check
    /// names it, and its discovery cannot join a tuple to a list
    /// (`find_files`, `SP/sphinx/environment/__init__.py:490-494`).
    pub(crate) fn literal_type(&self, key: &str) -> Option<&'static str> {
        self.literal_types.get(key).copied()
    }

    /// The first statement binding a key of [`MUST_EVALUATE`] that the
    /// last parse could not evaluate, and that no later statement it could
    /// evaluate bound again (by line; at one line, in the order of
    /// [`MUST_EVALUATE`]).
    pub fn unevaluable(&self) -> Option<&Unevaluable> {
        self.unevaluable_bindings().into_iter().next()
    }

    /// Every such binding, the first by line first (at one line, in the
    /// order of [`MUST_EVALUATE`]), at most two per key: a key's first that
    /// a `-D` override replaces, and its first that none does
    /// ([`Unevaluable::overridable`]), which an earlier binding of the key
    /// must not hide.
    pub fn unevaluable_bindings(&self) -> Vec<&Unevaluable> {
        let mut bindings: Vec<&Unevaluable> = self
            .unevaluable
            .iter()
            .map(|pending| &pending.binding)
            .collect();
        bindings.sort_by_key(|binding| {
            let order = MUST_EVALUATE.iter().position(|key| *key == binding.key);
            (binding.line, order)
        });
        let mut kinds = Vec::new();
        bindings.retain(|binding| {
            let kind = (binding.key, binding.overridable);
            let first = !kinds.contains(&kind);
            kinds.push(kind);
            first
        });
        bindings
    }

    /// Parse a conf.py file and extract configuration. A value of a
    /// key of [`MUST_EVALUATE`] it cannot evaluate is carried, naming
    /// the key ([`ConfPyConfig::unevaluable`]), into the build
    /// configuration, which fails once the `-D` overrides are in unless
    /// one of the key replaces it
    /// ([`crate::config::BuildConfig::check_evaluated`]);
    /// [`Self::warnings`] holds what the parse dropped.
    pub fn parse_conf_py<P: AsRef<Path>>(&mut self, conf_py_path: P) -> Result<ConfPyConfig> {
        let conf_py_path = conf_py_path.as_ref();
        let _conf_dir = conf_py_path
            .parent()
            .ok_or_else(|| anyhow!("Invalid conf.py path"))?;

        let conf_py_content =
            std::fs::read_to_string(conf_py_path).map_err(|error| match error.kind() {
                std::io::ErrorKind::InvalidData => anyhow!(
                    "cannot read {}: sphinx-ultra reads conf.py as UTF-8, and this file is not \
                     (Sphinx reads it by its coding line)",
                    conf_py_path.display()
                ),
                _ => error.into(),
            })?;
        let conf_py_content = normalised(&conf_py_content);
        self.unloadable = unloadable(&conf_py_content);

        self.parse_statements(&conf_py_content)?;

        // Extract configuration values
        let mut config = self.extract_configuration()?;
        config.config_crashes = self.config_crashes(&conf_py_content);
        let file = conf_py_path
            .file_name()
            .map_or_else(|| "conf.py".into(), |name| name.to_string_lossy());
        for binding in &mut config.unevaluable {
            binding.file = file.to_string();
        }
        Ok(config)
    }

    /// Parse the declarative subset of a conf.py: literal assignments, with a
    /// warning recorded for every construct that had to be dropped. A
    /// statement that binds a key of [`MUST_EVALUATE`] ([`bindings`]) is
    /// evaluated or recorded as [`Self::unevaluable`] for the key, and is
    /// warned about only when it binds anything else, which this reader
    /// drops: a `-D` override of the key may lift the error, never the
    /// drop. An assignment of any other name in a `def` or a `class` body
    /// binds a local variable or a class attribute, which the namespace
    /// does not hold, unless the body declares the name `global`
    /// ([`binds_module_name`]).
    fn parse_statements(&mut self, content: &str) -> Result<()> {
        let lines = logical_statements(content);
        // Each statement of each logical line, at the line's number and
        // indentation: a line of simple statements joined by `;` holds as
        // many, each read on its own ([`simple_statements`]).
        let statements = lines.iter().flat_map(|(line, raw)| {
            let indent = indentation(raw);
            simple_statements(raw.trim())
                .into_iter()
                .map(move |stmt| (*line, indent, stmt))
        });
        // The `def` and `class` statements whose bodies the statements are
        // in, innermost last.
        let mut scopes: Vec<Scope> = Vec::new();
        for (line, indent, stmt) in statements {
            if stmt.is_empty() {
                continue;
            }
            while scopes.last().is_some_and(|scope| scope.indent >= indent) {
                scopes.pop();
            }

            self.watch(stmt, indent, &scopes);

            // A change in place of a key's list or dict, read in the
            // scopes around the statement, before a header opens its own.
            let changed = in_place_changes(stmt, indent, &scopes);
            // An item of a plain dict binds no key: it is dropped as any
            // other item is.
            let (mut found, others) = match self.plain_dict_item(stmt, indent, &scopes) {
                true => (Vec::new(), true),
                false => bindings(stmt, indent, &mut scopes),
            };
            found.extend(changed);

            // An import is skipped without a notice, and what it binds is
            // lost: `from m import <key>` binds that key, and
            // `from m import *` any key `m` holds, to values this reader
            // cannot see without running `m`, so an earlier value of the key
            // stands. Only a value the HTML builder has is warned about.
            // ([`bindings`] reports an import naming a key of
            // [`MUST_EVALUATE`]; a star import binding one is unseen too.)
            let imported = imported_names(stmt);
            for name in imported.iter().flatten() {
                if !MUST_EVALUATE.contains(name)
                    && crate::html::config::classified(name).is_some()
                    && binds_module_name(&scopes, name)
                {
                    self.drop_value(line, name, "an import", stmt, &scopes);
                }
            }

            if !found.is_empty() {
                for (key, binding) in found {
                    self.bind(line, key, binding);
                }
                if others {
                    self.warnings.push(ConfigWarning {
                        line,
                        message: format!("unsupported statement dropped: {}", snippet(stmt)),
                        key: None,
                    });
                }
                continue;
            }

            if imported.is_some() {
                continue;
            }

            if let Some((names, value_src)) = name_targets(stmt) {
                match parse_python_literal_typed(value_src) {
                    Ok((value, type_name)) => {
                        // In a `def` or `class` body, a local variable or a
                        // class attribute, unless the body declares the name
                        // `global` (scratch `t17b-rr1/specs/generic_local.json`,
                        // `t19b1/specs/generic_*`).
                        for name in names
                            .into_iter()
                            .filter(|name| binds_module_name(&scopes, name))
                        {
                            if type_name == "dict" && indent == 0 && scopes.is_empty() {
                                self.plain_dicts.insert(name.to_string());
                            }
                            self.hold(name, value_src, value.clone(), type_name);
                        }
                    }
                    Err(reason) => {
                        for name in names {
                            self.drop_value(line, name, &reason, value_src, &scopes);
                        }
                    }
                }
                continue;
            }
            // A docstring, or any string on its own, does nothing in Python.
            if matches!(parse_python_literal_typed(stmt), Ok((_, "str" | "bytes"))) {
                continue;
            }
            // Any other statement: a chained assignment with a target that is
            // no name among them, whose line is for the names in that target.
            self.warnings.push(ConfigWarning {
                line,
                message: format!("unsupported statement dropped: {}", snippet(stmt)),
                key: None,
            });
            self.drop_chained_names(line, stmt, &scopes);
        }

        Ok(())
    }

    /// `name`, a module-level one, now holds `value`, the literal
    /// `value_src` of Python type `type_name`.
    fn hold(
        &mut self,
        name: &str,
        value_src: &str,
        value: serde_json::Value,
        type_name: &'static str,
    ) {
        match python_dict_key_order(value_src).filter(|_| value.is_object()) {
            Some(order) => self.dict_key_orders.insert(name.to_string(), order),
            None => self.dict_key_orders.remove(name),
        };
        self.hold_literal(name, parse_python_literal_ordered(value_src).ok());
        self.conf_namespace.insert(name.to_string(), value);
        self.literal_types.insert(name.to_string(), type_name);
    }

    /// `literal` is what the ordered reader makes of the value `name` now
    /// holds, `None` for one it rejects.
    fn hold_literal(&mut self, name: &str, literal: Option<PyLiteral>) {
        match literal.filter(|_| registered_name(name).is_some()) {
            Some(literal) => self.ordered_literals.insert(name.to_string(), literal),
            None => self.ordered_literals.remove(name),
        };
    }

    /// Warns that the value `source` gives `name` on `line` is dropped. The
    /// warning has a key only when the statement, in `scopes`, binds the
    /// module's name.
    fn drop_value(
        &mut self,
        line: usize,
        name: &str,
        reason: &str,
        source: &str,
        scopes: &[Scope],
    ) {
        self.warnings.push(ConfigWarning {
            line,
            message: format!(
                "unsupported value for '{name}' dropped ({reason}): {}",
                snippet(source)
            ),
            key: binds_module_name(scopes, name).then(|| name.to_string()),
        });
    }

    /// Warns of each name that `stmt`, a chained assignment this reader
    /// drops for a target that is no name (a tuple, an attribute, an item),
    /// binds beside it.
    fn drop_chained_names(&mut self, line: usize, stmt: &str, scopes: &[Scope]) {
        let Some((targets, value)) = chained_assignment(stmt) else {
            return;
        };
        for name in targets.into_iter().filter_map(bare_name) {
            self.drop_value(line, name, "a chained assignment", value, scopes);
        }
    }

    /// Applies `binding`, the statement on `line`'s binding of `key` (a
    /// key of [`MUST_EVALUATE`]): evaluates it into the namespace, or
    /// records it as [`Self::unevaluable`]. Only three statements are
    /// evaluated, all at the top level: an assignment of a literal to the
    /// key alone (a `bytes` `source_suffix` aside); `key += <literal>`
    /// where Python's `+=` gives a value this reader holds, a `str` joined
    /// to a `str` held (implicit concatenation of literals included), a list
    /// or a tuple extended by one of its own type; and `del key` while the
    /// key is bound, which leaves it to Sphinx's default.
    fn bind(&mut self, line: usize, key: &'static str, binding: Binding<'_>) {
        match binding {
            Binding::Local => {}
            Binding::Assign(value_src) => match parse_python_literal_typed(value_src) {
                // A true `bytes` crashes Sphinx's reader where docutils first
                // matches a pattern against one of its lines, after whatever
                // records the parse makes before it, which this reader cannot
                // place among them. A `bytes` `source_suffix`, which
                // `convert_source_suffix` rejects, cannot be told from the
                // `str` its JSON form reads as (`ss_bytes.json`).
                Ok((value, "bytes")) if is_true(&value) || key == "source_suffix" => {
                    self.opaque(key, line, "a bytes literal".to_string(), true, false, true);
                }
                Ok((value, type_name)) => {
                    let value = if type_name == "bytes" {
                        serde_json::Value::Null
                    } else {
                        value
                    };
                    match python_dict_key_order(value_src).filter(|_| value.is_object()) {
                        Some(order) => self.dict_key_orders.insert(key.to_string(), order),
                        None => self.dict_key_orders.remove(key),
                    };
                    self.hold_literal(key, parse_python_literal_ordered(value_src).ok());
                    self.evaluated(key, value, type_name);
                }
                Err(reason) => self.opaque(key, line, reason, true, false, true),
            },
            Binding::Augment { plus, value_src } => {
                // What the key holds and its Python type, unless a binding
                // since the last value this reader evaluated left it
                // unknown.
                let held = match self.pending(key) {
                    Some(_) => None,
                    None => self
                        .conf_namespace
                        .get(key)
                        .zip(self.literal_types.get(key).copied()),
                };
                // Python's `+=` where it gives a value this reader holds:
                // a `str` joined to a `str`, a list extended by a list, a
                // tuple by a tuple.
                let joined = match (plus, held, parse_python_literal_typed(value_src)) {
                    (
                        true,
                        Some((serde_json::Value::String(held), "str")),
                        Ok((serde_json::Value::String(added), "str")),
                    ) => Some((serde_json::Value::String(format!("{held}{added}")), "str")),
                    (
                        true,
                        Some((serde_json::Value::Array(held), held_type @ ("list" | "tuple"))),
                        Ok((serde_json::Value::Array(added), added_type)),
                    ) if added_type == held_type => {
                        let items = held.iter().chain(&added).cloned().collect();
                        Some((serde_json::Value::Array(items), held_type))
                    }
                    _ => None,
                };
                match joined {
                    Some((value, type_name)) => {
                        self.dict_key_orders.remove(key);
                        self.hold_literal(key, None);
                        self.evaluated(key, value, type_name);
                    }
                    None => self.opaque(
                        key,
                        line,
                        "an augmented assignment".to_string(),
                        true,
                        false,
                        true,
                    ),
                }
            }
            Binding::Delete => {
                // `del` of a name that is not bound raises `NameError`,
                // which fails Sphinx's configuration.
                let bound = match self.pending(key) {
                    Some(pending) => pending.definite,
                    None => self.conf_namespace.contains_key(key),
                };
                if bound {
                    self.conf_namespace.remove(key);
                    self.literal_types.remove(key);
                    self.dict_key_orders.remove(key);
                    self.hold_literal(key, None);
                    self.unevaluable
                        .retain(|pending| pending.binding.key != key || pending.deferred);
                } else {
                    let reason = "a del of a name that may not be bound".to_string();
                    self.opaque(key, line, reason, false, false, true);
                }
            }
            Binding::Opaque {
                reason,
                definite,
                deferred,
                overridable,
            } => self.opaque(
                key,
                line,
                reason.to_string(),
                definite,
                deferred,
                overridable,
            ),
        }
    }

    /// The binding of `key` since the last value this reader evaluated
    /// for it that it could not evaluate, if any: a deferred one stands
    /// whatever the top-level statements do.
    fn pending(&self, key: &str) -> Option<&Pending> {
        self.unevaluable
            .iter()
            .find(|pending| pending.binding.key == key && !pending.deferred)
    }

    /// `key` now holds `value`, a literal of Python type `type_name`: the
    /// binding Python's last one wins over, unless it is deferred.
    fn evaluated(&mut self, key: &'static str, value: serde_json::Value, type_name: &'static str) {
        self.conf_namespace.insert(key.to_string(), value);
        self.literal_types.insert(key.to_string(), type_name);
        self.unevaluable
            .retain(|pending| pending.binding.key != key || pending.deferred);
    }

    /// Records a binding of `key` on `line` this reader cannot evaluate,
    /// unless an earlier one of its kind since the last value it evaluated
    /// stands: the first is the one reported. Its kind is whether it is
    /// `deferred` ([`Pending`]) and whether a `-D` override replaces it
    /// (`overridable`, [`Unevaluable::overridable`]; a top-level binding
    /// always is), so a binding Sphinx reads over an override never hides
    /// behind one it does not, nor the reverse.
    fn opaque(
        &mut self,
        key: &'static str,
        line: usize,
        reason: String,
        definite: bool,
        deferred: bool,
        overridable: bool,
    ) {
        if let Some(pending) = self.unevaluable.iter_mut().find(|pending| {
            pending.binding.key == key
                && pending.deferred == deferred
                && pending.binding.overridable == overridable
        }) {
            pending.definite |= definite;
            return;
        }
        self.unevaluable.push(Pending {
            binding: Unevaluable {
                key,
                line,
                reason,
                file: String::new(),
                overridable,
            },
            definite,
            deferred,
        });
    }

    /// The statements of `content`, the conf.py the last parse read, on
    /// which Sphinx 9.1.0 crashes as it sets its configuration up, in the
    /// order it runs them; each is also a binding this reader records as
    /// [`Self::unevaluable`], which no `-D` override replaces. Read from
    /// the last top-level `def setup(...)` whose body is a block, at its
    /// body's own level, so that the statements run whenever Sphinx calls
    /// it:
    ///
    /// - `del <object>.<key>` or `del <object>['<key>']` crashes Sphinx with
    ///   `AttributeError` (`Config` has no `__delattr__`, and
    ///   `Config.__delitem__` calls `delattr`, `SP/sphinx/config.py:484-485`),
    ///   unless a statement of `setup()` before it binds that attribute or
    ///   item: that ends the list ([`ConfigCrashPoint::Setup`]);
    /// - `<object>.connect('config-inited', <name>)`, with no priority,
    ///   connects the top-level function `<name>`, whose block runs at
    ///   `config-inited` in the order the calls connect them: there
    ///   `<object>.<key> += <literal>`, for `rst_prolog` or `rst_epilog`,
    ///   adds to `None` and raises `TypeError`, which Sphinx's event manager
    ///   raises as `ExtensionError` (`SP/sphinx/events.py:452`), when
    ///   conf.py gives the key no value but `None`, no binding of the module's
    ///   name a `-D` override would replace leaves it unknown, and no
    ///   statement of `setup()` or of a handler run before binds that
    ///   attribute or item ([`ConfigCrashPoint::ConfigInited`]): unless a
    ///   `-D` override sets the key, which the caller checks.
    ///
    /// Any other statement keeps the configuration error of its binding.
    fn config_crashes(&self, content: &str) -> Vec<ConfigCrash> {
        let lines = logical_statements(content);
        let statements: Vec<(usize, usize, &str)> = lines
            .iter()
            .flat_map(|(line, raw)| {
                let indent = indentation(raw);
                simple_statements(raw.trim())
                    .into_iter()
                    .map(move |stmt| (*line, indent, stmt))
            })
            .filter(|(_, _, stmt)| !stmt.is_empty())
            .collect();
        let Some(setup) = function_body(&statements, "setup") else {
            return Vec::new();
        };
        // The keys whose attribute or item a statement run so far may have
        // bound.
        let mut bound: Vec<&'static str> = Vec::new();
        let mut handlers: Vec<&str> = Vec::new();
        for &(line, indent, stmt) in &setup.statements {
            let direct = indent == setup.indent;
            if let Some(targets) = keyword_rest(stmt, "del") {
                let targets = target_bindings(targets);
                for key in MUST_EVALUATE {
                    let deleted = targets.attributes.contains(&key)
                        || targets.items.iter().any(|(base, index)| {
                            key_named(index) == Some(key) && namespace_call(base).is_none()
                        });
                    if direct && deleted && !bound.contains(&key) {
                        return vec![ConfigCrash {
                            key,
                            line,
                            point: ConfigCrashPoint::Setup,
                            crash: crate::rst::SphinxCrash::python(
                                "AttributeError",
                                format!("'Config' object has no attribute '{key}'"),
                                crate::rst::LogLocation::None,
                            ),
                        }];
                    }
                }
                continue;
            }
            note_attribute_bindings(stmt, &mut bound);
            if direct {
                handlers.extend(config_inited_handler(stmt));
            }
        }
        let unset = |key: &str| {
            matches!(
                self.conf_namespace.get(key),
                None | Some(serde_json::Value::Null)
            ) && !self
                .unevaluable
                .iter()
                .any(|pending| pending.binding.key == key && pending.binding.overridable)
        };
        let mut crashes = Vec::new();
        for handler in handlers {
            let Some(body) = function_body(&statements, handler) else {
                continue;
            };
            for &(line, indent, stmt) in &body.statements {
                let added = assignment(stmt);
                if let ([target], Some("+"), true) =
                    (&added.targets[..], added.augmented, indent == body.indent)
                {
                    let attributes = target_bindings(target).attributes;
                    let key = ["rst_prolog", "rst_epilog"]
                        .into_iter()
                        .find(|key| attributes.contains(key));
                    let right = parse_python_literal_typed(added.value).map(|(_, right)| right);
                    if let (Some(key), Ok(right)) = (key, right) {
                        if unset(key) && !bound.contains(&key) {
                            crashes.push(ConfigCrash {
                                key,
                                line,
                                point: ConfigCrashPoint::ConfigInited,
                                crash: crate::rst::SphinxCrash::extension_error(
                                    "Extension error",
                                    handler,
                                    "config-inited",
                                    &format!(
                                        "unsupported operand type(s) for +=: 'NoneType' and \
                                         '{right}'"
                                    ),
                                ),
                            });
                        }
                    }
                }
                note_attribute_bindings(stmt, &mut bound);
            }
        }
        crashes
    }

    /// Extract configuration values from the parsed Python namespace
    fn extract_configuration(&self) -> Result<ConfPyConfig> {
        let mut config = ConfPyConfig::default();

        // Helper function to extract optional string values
        let extract_string = |key: &str| -> Option<String> {
            self.conf_namespace
                .get(key)
                .and_then(|val| val.as_str().map(|s| s.to_string()))
        };

        // Helper function to extract optional bool values
        let extract_bool = |key: &str| -> Option<bool> {
            self.conf_namespace.get(key).and_then(|val| val.as_bool())
        };

        // Helper function to extract optional int values
        let extract_int = |key: &str| -> Option<i32> {
            self.conf_namespace
                .get(key)
                .and_then(|val| val.as_i64().map(|i| i as i32))
        };

        // Helper function to extract list of strings
        let extract_string_list = |key: &str| -> Vec<String> {
            self.conf_namespace
                .get(key)
                .and_then(|val| val.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default()
        };

        // Helper function to extract a list of 2-string tuples
        // (`nitpick_ignore`'s `[('py:func', 'foo'), ...]` shape).
        let extract_pair_list = |key: &str| -> Vec<(String, String)> {
            self.conf_namespace
                .get(key)
                .and_then(|val| val.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|pair| {
                            let pair = pair.as_array()?;
                            let first = pair.first()?.as_str()?;
                            let second = pair.get(1)?.as_str()?;
                            Some((first.to_string(), second.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };

        // Helper function to extract dictionary
        let extract_dict = |key: &str| -> HashMap<String, serde_json::Value> {
            self.conf_namespace
                .get(key)
                .and_then(|val| val.as_object())
                .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default()
        };

        // Extract project information
        config.project = extract_string("project");
        config.version = extract_string("version");
        config.release = extract_string("release");
        config.today = extract_string("today");
        config.today_fmt = extract_string("today_fmt");
        config.copyright = extract_string("copyright");
        config.author = extract_string("author");

        // Extract general configuration
        config.extensions = extract_string_list("extensions");
        config.templates_path = extract_string_list("templates_path");
        config.exclude_patterns = extract_string_list("exclude_patterns");
        config.include_patterns = extract_string_list("include_patterns");
        config.source_suffix = self.conf_namespace.get("source_suffix").map(|value| {
            let source_suffix = crate::config::SourceSuffix::from_conf_value(value)?;
            Ok(match self.dict_key_orders.get("source_suffix") {
                Some(order) => source_suffix.in_order(order),
                None => source_suffix,
            })
        });
        // `master_doc` and `root_doc` are one setting (`Config.__setattr__`
        // copies either into the other, `config.py:434-439`), and
        // `check_confval_types` reads `master_doc` first (`:239-240`): its
        // value is the root, in whichever order conf.py assigns the two.
        config.root_doc = extract_string("master_doc").or_else(|| extract_string("root_doc"));
        config.language = extract_string("language");
        config.locale_dirs = extract_string_list("locale_dirs");
        config.gettext_compact = extract_bool("gettext_compact");

        // Extract HTML output options
        config.html_theme = extract_string("html_theme");
        config.html_theme_options = extract_dict("html_theme_options");
        config.html_title = extract_string("html_title");
        config.html_short_title = extract_string("html_short_title");
        config.html_logo = extract_string("html_logo");
        config.html_favicon = extract_string("html_favicon");
        config.html_css_files = extract_string_list("html_css_files");
        config.html_js_files = extract_string_list("html_js_files");
        config.html_static_path = extract_string_list("html_static_path");
        config.html_extra_path = extract_string_list("html_extra_path");
        config.html_use_index = extract_bool("html_use_index");
        config.html_split_index = extract_bool("html_split_index");
        config.html_copy_source = extract_bool("html_copy_source");
        config.html_show_sourcelink = extract_bool("html_show_sourcelink");
        config.html_sourcelink_suffix = extract_string("html_sourcelink_suffix");
        config.html_use_opensearch = extract_string("html_use_opensearch");
        config.html_file_suffix = extract_string("html_file_suffix");
        config.html_link_suffix = extract_string("html_link_suffix");
        config.html_show_copyright = extract_bool("html_show_copyright");
        config.html_show_sphinx = extract_bool("html_show_sphinx");
        config.html_context = extract_dict("html_context");
        config.html_output_encoding = extract_string("html_output_encoding");
        config.html_compact_lists = extract_bool("html_compact_lists");
        config.html_secnumber_suffix = extract_string("html_secnumber_suffix");
        config.html_search_language = extract_string("html_search_language");
        config.html_search_options = extract_dict("html_search_options");
        config.html_search_scorer = extract_string("html_search_scorer");
        config.html_scaled_image_link = extract_bool("html_scaled_image_link");
        config.html_baseurl = extract_string("html_baseurl");
        config.html_codeblock_linenos_style = extract_string("html_codeblock_linenos_style");
        config.html_math_renderer = extract_string("html_math_renderer");
        config.html_math_renderer_options = extract_dict("html_math_renderer_options");

        // Extract build options
        config.needs_sphinx = extract_string("needs_sphinx");
        config.manpages_url = extract_string("manpages_url");
        config.nitpicky = extract_bool("nitpicky");
        config.nitpick_ignore = extract_pair_list("nitpick_ignore");
        config.nitpick_ignore_regex = extract_pair_list("nitpick_ignore_regex");
        config.numfig = extract_bool("numfig");
        // `numfig_format` is a str -> str dict; a non-string value is not a
        // format string sphinx could interpolate, so it is dropped here
        // rather than carried as JSON.
        config.numfig_format = extract_dict("numfig_format")
            .into_iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
            .collect();
        config.numfig_secnum_depth = extract_int("numfig_secnum_depth");
        config.math_number_all = extract_bool("math_number_all");
        config.math_eqref_format = extract_string("math_eqref_format");
        config.math_numfig = extract_bool("math_numfig");
        config.tls_verify = extract_bool("tls_verify");
        // `tls_cacerts` is `str | dict[str, str] | None` (`config.py:287`):
        // one CA bundle for everything, or one per host.
        config.tls_cacerts = self
            .conf_namespace
            .get("tls_cacerts")
            .and_then(|value| match value {
                serde_json::Value::String(path) => {
                    Some(crate::intersphinx::TlsCacerts::Bundle(path.clone()))
                }
                serde_json::Value::Object(map) => Some(crate::intersphinx::TlsCacerts::PerHost(
                    map.iter()
                        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                        .collect(),
                )),
                _ => None,
            });
        config.user_agent = extract_string("user_agent");
        config.suppress_warnings = extract_string_list("suppress_warnings");
        config.show_warning_types = extract_bool("show_warning_types");
        config.keep_warnings = extract_bool("keep_warnings");
        config.trim_doctest_flags = extract_bool("trim_doctest_flags");
        config.smartquotes = extract_bool("smartquotes");
        config.smartquotes_action = extract_string("smartquotes_action");
        config.smartquotes_excludes =
            self.conf_namespace
                .get("smartquotes_excludes")
                .map(|value| {
                    use crate::config::{ExcludedNames, SmartquotesExcludes};
                    let serde_json::Value::Object(excludes) = value else {
                        // No dict: Sphinx's `.get` on it raises `AttributeError`
                        // (decision 13), and its type check names its type.
                        return SmartquotesExcludes {
                            not_a_dict: Some(
                                self.literal_type("smartquotes_excludes")
                                    .unwrap_or_else(|| python_type_name(value))
                                    .to_string(),
                            ),
                            ..SmartquotesExcludes::empty()
                        };
                    };
                    // `excludes.get(key, [])`, which `name in` tests
                    // ([`crate::config::ExcludedNames`]): a list or a tuple by
                    // the names in it, a string by searching it, a dict by its
                    // keys. `in` raises `TypeError` on any other value
                    // (decision 13), which keeps its type.
                    let names = |key: &str| -> ExcludedNames {
                        match excludes.get(key) {
                            None => ExcludedNames::default(),
                            Some(serde_json::Value::Array(items)) => ExcludedNames::Names(
                                items
                                    .iter()
                                    .filter_map(|item| item.as_str().map(str::to_string))
                                    .collect(),
                            ),
                            Some(serde_json::Value::String(text)) => {
                                ExcludedNames::Text(text.clone())
                            }
                            Some(serde_json::Value::Object(map)) => {
                                ExcludedNames::Names(map.keys().cloned().collect())
                            }
                            Some(other) => ExcludedNames::NotIterable {
                                not_iterable: python_type_name(other).to_string(),
                            },
                        }
                    };
                    SmartquotesExcludes {
                        languages: names("languages"),
                        builders: names("builders"),
                        not_a_dict: None,
                    }
                });
        config.primary_domain = match self.conf_namespace.get("primary_domain") {
            Some(serde_json::Value::Null) => Some(None),
            Some(value) => value.as_str().map(|name| Some(name.to_string())),
            None => None,
        };
        config.highlight_language = extract_string("highlight_language");
        config.default_role = match self.conf_namespace.get("default_role") {
            Some(serde_json::Value::Null) => Some(None),
            Some(value) => value.as_str().map(|name| Some(name.to_string())),
            None => None,
        };
        config.math_numsep = extract_string("math_numsep");

        // Discovery reads the type of each of these values
        // ([`ConfPyConfig::discovery_types`]).
        for key in DISCOVERY_KEYS {
            if let Some(type_name) = self.literal_type(key) {
                config.discovery_types.insert(key, type_name);
            }
        }
        // `rst_prolog` and `rst_epilog` are `str` (`config.py:265-266`):
        // any other value but `None` is what `check_confval_types`
        // reports, and Sphinx's reader adds nothing for a
        // false one (`if not prologue: return`,
        // `SP/sphinx/util/rst.py:82-83`). On a true one it raises
        // `AttributeError` (`splitlines`), where it reads the first
        // document (decision 13; a true `bytes` is unevaluable,
        // [`PythonConfigParser::bind`]).
        for (key, slot) in [
            ("rst_prolog", &mut config.rst_prolog),
            ("rst_epilog", &mut config.rst_epilog),
        ] {
            let type_name = self.literal_types.get(key).copied();
            *slot = match (self.conf_namespace.get(key), type_name) {
                (_, Some("bytes")) | (None | Some(serde_json::Value::Null), _) => None,
                (Some(serde_json::Value::String(text)), _) => Some(text.clone()),
                (Some(value), _) => {
                    if is_true(value) {
                        let type_name = type_name.unwrap_or_else(|| python_type_name(value));
                        config
                            .decoration_crashes
                            .push((key.to_string(), type_name.to_string()));
                    }
                    None
                }
            };
        }
        config.unevaluable = self.unevaluable_bindings().into_iter().cloned().collect();

        // Object-signature / py-domain family. The two line-length keys are
        // `int | None`, so they read through `as_i64` rather than
        // `extract_int`: `x = None` in conf.py is a JSON null, which lands
        // as `None` exactly like an absent key, and `x = 0` stays `Some(0)`.
        // A value of any other type is left unset.
        let extract_none_default_int = |key: &str| -> Option<i64> {
            self.conf_namespace
                .get(key)
                .and_then(serde_json::Value::as_i64)
        };
        config.maximum_signature_line_length =
            extract_none_default_int("maximum_signature_line_length");
        config.python_maximum_signature_line_length =
            extract_none_default_int("python_maximum_signature_line_length");
        config.source_encoding = extract_string("source_encoding");
        config.python_trailing_comma_in_multi_line_signatures =
            extract_bool("python_trailing_comma_in_multi_line_signatures");
        config.python_display_short_literal_types =
            extract_bool("python_display_short_literal_types");
        config.python_use_unqualified_type_names =
            extract_bool("python_use_unqualified_type_names");
        config.toc_object_entries = extract_bool("toc_object_entries");
        config.toc_object_entries_show_parents = extract_string("toc_object_entries_show_parents");
        config.add_function_parentheses = extract_bool("add_function_parentheses");
        config.add_module_names = extract_bool("add_module_names");
        config.strip_signature_backslash = extract_bool("strip_signature_backslash");
        config.modindex_common_prefix = extract_string_list("modindex_common_prefix");

        // Extract intersphinx configuration. The mapping is carried raw:
        // validating it is `to_build_config`'s job, because that is where a
        // failure can be reported as a configuration error.
        config.intersphinx_mapping = self
            .conf_namespace
            .get("intersphinx_mapping")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        config.intersphinx_disabled_reftypes = self
            .conf_namespace
            .get("intersphinx_disabled_reftypes")
            .map(|_| extract_string_list("intersphinx_disabled_reftypes"));
        config.intersphinx_resolve_self = extract_string("intersphinx_resolve_self");
        config.intersphinx_cache_limit = self
            .conf_namespace
            .get("intersphinx_cache_limit")
            .and_then(serde_json::Value::as_i64);
        config.intersphinx_timeout = self
            .conf_namespace
            .get("intersphinx_timeout")
            .and_then(serde_json::Value::as_f64);

        // Extract internationalization
        config.gettext_uuid = extract_bool("gettext_uuid");
        config.gettext_location = extract_bool("gettext_location");
        config.gettext_auto_build = extract_bool("gettext_auto_build");
        config.gettext_additional_targets = extract_string_list("gettext_additional_targets");

        // Extract custom configurations
        for (key, value) in &self.conf_namespace {
            if !Self::is_standard_config_key(key) {
                config.custom_configs.insert(key.clone(), value.clone());
            }
        }
        config.raw_values = self
            .conf_namespace
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        config.raw_literals = self.ordered_literals.clone();
        // The value the namespace holds for an uncertain name may not be the
        // last one.
        config.raw_types = self
            .literal_types
            .iter()
            .filter(|(name, _)| {
                registered_name(name).is_some() && !self.uncertain.contains_key(name.as_str())
            })
            .map(|(name, type_name)| {
                // An int outside `i64` is a float in the JSON form, whose
                // type `literal_types` has.
                let literal = self.ordered_literals.get(name);
                let type_name = literal.map_or(*type_name, PyLiteral::type_name);
                (name.clone(), config_type(name, type_name))
            })
            .collect();

        Ok(config)
    }

    /// Check if a configuration key is a standard Sphinx configuration
    fn is_standard_config_key(key: &str) -> bool {
        matches!(
            key,
            "project"
                | "version"
                | "release"
                | "today"
                | "today_fmt"
                | "copyright"
                | "author"
                | "extensions"
                | "templates_path"
                | "exclude_patterns"
                | "include_patterns"
                | "source_suffix"
                | "source_encoding"
                | "root_doc"
                | "master_doc"
                | "language"
                | "locale_dirs"
                | "gettext_compact"
                | "html_theme"
                | "html_theme_options"
                | "html_title"
                | "html_short_title"
                | "html_logo"
                | "html_favicon"
                | "html_css_files"
                | "html_js_files"
                | "html_static_path"
                | "html_extra_path"
                | "html_use_index"
                | "html_split_index"
                | "html_copy_source"
                | "html_show_sourcelink"
                | "html_sourcelink_suffix"
                | "html_use_opensearch"
                | "html_file_suffix"
                | "html_link_suffix"
                | "html_show_copyright"
                | "html_show_sphinx"
                | "html_context"
                | "html_output_encoding"
                | "html_compact_lists"
                | "html_secnumber_suffix"
                | "html_search_language"
                | "html_search_options"
                | "html_search_scorer"
                | "html_scaled_image_link"
                | "html_baseurl"
                | "html_codeblock_linenos_style"
                | "html_math_renderer"
                | "html_math_renderer_options"
                | "needs_sphinx"
                | "nitpicky"
                | "nitpick_ignore"
                | "nitpick_ignore_regex"
                | "maximum_signature_line_length"
                | "python_maximum_signature_line_length"
                | "python_trailing_comma_in_multi_line_signatures"
                | "python_display_short_literal_types"
                | "python_use_unqualified_type_names"
                | "toc_object_entries"
                | "toc_object_entries_show_parents"
                | "add_function_parentheses"
                | "add_module_names"
                | "strip_signature_backslash"
                | "modindex_common_prefix"
                | "numfig"
                | "numfig_format"
                | "numfig_secnum_depth"
                | "manpages_url"
                | "math_number_all"
                | "math_eqref_format"
                | "math_numfig"
                | "tls_verify"
                | "tls_cacerts"
                | "user_agent"
                | "suppress_warnings"
                | "show_warning_types"
                | "keep_warnings"
                | "trim_doctest_flags"
                | "smartquotes"
                | "smartquotes_action"
                | "smartquotes_excludes"
                | "primary_domain"
                | "highlight_language"
                | "default_role"
                | "math_numsep"
                | "rst_prolog"
                | "rst_epilog"
                | "intersphinx_mapping"
                | "intersphinx_disabled_reftypes"
                | "intersphinx_resolve_self"
                | "intersphinx_cache_limit"
                | "intersphinx_timeout"
                | "gettext_uuid"
                | "gettext_location"
                | "gettext_auto_build"
                | "gettext_additional_targets"
        )
    }
}

/// The `type(value).__name__` sphinx's `check_confval_types` prints for a
/// conf.py literal, by way of its JSON shape. A python tuple arrives as a
/// list here, so it would be named `list` — a spelling-only difference in
/// a warning about an already-rejected value.
pub(crate) fn python_type_name(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "NoneType",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(number) if number.is_i64() || number.is_u64() => "int",
        serde_json::Value::Number(_) => "float",
        serde_json::Value::String(_) => "str",
        serde_json::Value::Array(_) => "list",
        serde_json::Value::Object(_) => "dict",
    }
}

/// `name` when it is a value Sphinx registers, or `extensions`, which it
/// reads from the namespace without registering it.
fn watched_name(name: &str) -> Option<&'static str> {
    match name {
        "extensions" => Some("extensions"),
        name => registered_name(name),
    }
}

/// Whether `stmt` names `extensions` otherwise than as an attribute
/// (`app.extensions`) or as what an `in` reads (`for e in extensions:`, `'x'
/// in extensions`), neither of which changes the list. A call or an item
/// after the name may (`in extensions.pop():`).
fn may_change_extensions(stmt: &str) -> bool {
    let code = code_of(stmt);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices("extensions").any(|(start, name)| {
        let (before, after) = (&code[..start], &code[start + name.len()..]);
        if before.ends_with(is_word) || after.starts_with(is_word) {
            return false;
        }
        let before = before.trim_end();
        let read = before
            .strip_suffix("in")
            .is_some_and(|rest| !rest.ends_with(is_word))
            && !after.trim_start().starts_with(['.', '[']);
        !(read || before.ends_with('.'))
    })
}

/// First ~60 chars of a construct's first line, for warning messages, which
/// are one line each: ` …` stands for the lines after it.
fn snippet(s: &str) -> String {
    let s = s.trim();
    let (first, more) = match s.split_once('\n') {
        Some((first, _)) => (first.trim_end(), " …"),
        None => (s, ""),
    };
    match first.char_indices().nth(60) {
        Some((idx, _)) => format!("{}…", &first[..idx]),
        None => format!("{first}{more}"),
    }
}

/// The text of a `conf.py` as Python's tokenizer reads it: without one
/// UTF-8 byte order mark at the start of the file, and with `\r\n` and `\r`
/// as `\n`, inside string literals too.
fn normalised(text: &str) -> String {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// Why Sphinx 9.1.0 on CPython 3.12 cannot load a `conf.py`, when its text
/// alone shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unloadable {
    pub(crate) line: usize,
    pub(crate) reason: &'static str,
}

/// Whether the text of a `conf.py` shows that Sphinx cannot load it:
/// CPython 3.12 does not compile it, or a `raise` at its top level ends it.
/// `content` is the file's text as [`PythonConfigParser::parse_conf_py`]
/// reads it (the byte order mark dropped, `\r\n` and `\r` made `\n`).
///
/// It is `Some` for no file Sphinx loads, and `None` for many it does not:
/// what needs a parser (`x = = 1`) or a run (a `NameError`, a failing
/// import, `sys.exit()`) is not looked for. One shape is told: a NUL, then
/// the first string or bracket that is wrong, then the first indentation
/// that is, then the first `raise`.
pub(crate) fn unloadable(content: &str) -> Option<Unloadable> {
    if let Some(nul) = content.find('\0') {
        let line = content[..nul].matches('\n').count() + 1;
        let reason = "a NUL byte";
        return Some(Unloadable { line, reason });
    }
    if declares_other_encoding(content) {
        return None;
    }
    match logical_lines(content) {
        Ok(lines) => wrong_indentation(&lines).or_else(|| top_level_raise(content)),
        Err(found) => Some(found),
    }
}

/// Whether a coding line, a comment in one of the first two lines, names an
/// encoding other than the ones listed here, which read ASCII bytes as the
/// characters they are in UTF-8. Another may not (`utf-7`, `gbk`,
/// `unicode_escape`): the text Python compiles is then not this one.
fn declares_other_encoding(content: &str) -> bool {
    const ASCII_AS_IS: [&str; 8] = [
        "utf-8",
        "utf8",
        "ascii",
        "us-ascii",
        "latin-1",
        "latin1",
        "iso-8859-1",
        "iso-latin-1",
    ];
    for line in content.split('\n').take(2) {
        let text = line.trim_start_matches(BLANKS);
        let Some(comment) = text.strip_prefix('#') else {
            if text.is_empty() {
                continue;
            }
            return false;
        };
        if let Some(name) = coding_name(comment) {
            let name = name.to_ascii_lowercase().replace('_', "-");
            // CPython reads `utf-8-unix` as `utf-8`, and `latin-1`,
            // `iso-8859-1` and `iso-latin-1` so too (`get_normal_name`). It
            // looks the other names up whole, with what follows a `-`: one
            // it does not know (`ascii-unix`) fails the load, and one it
            // does (`utf8-ucs2`) reads ASCII bytes as they are.
            return !ASCII_AS_IS.iter().any(|known| {
                name.strip_prefix(known)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
            });
        }
    }
    false
}

/// The encoding `comment` names, as CPython's `get_coding_spec` finds it:
/// the word after the first `coding:` or `coding=` that one follows.
fn coding_name(comment: &str) -> Option<&str> {
    comment.split("coding").skip(1).find_map(|rest| {
        let rest = rest.strip_prefix([':', '='])?;
        let rest = rest.trim_start_matches([' ', '\t']);
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(rest.len());
        (end > 0).then(|| &rest[..end])
    })
}

/// The blanks CPython's tokenizer skips between tokens.
const BLANKS: [char; 3] = [' ', '\t', '\x0c'];

/// A logical line, as CPython's tokenizer ends it.
struct LogicalLine {
    /// The physical lines it starts and ends on.
    first: usize,
    last: usize,
    /// Its indentation, when that is spaces only: a tab, a form feed and a
    /// backslash that continues the line in its indentation each have rules
    /// of their own, which are not followed here.
    column: Option<usize>,
    /// Whether its last character outside comments and blanks is a colon
    /// outside brackets and strings: a block must follow.
    opens_block: bool,
}

/// The logical lines of `content` that hold more than blanks and a comment,
/// or the first string or bracket CPython cannot read them past.
fn logical_lines(content: &str) -> std::result::Result<Vec<LogicalLine>, Unloadable> {
    let bytes = content.as_bytes();
    let wrong = |line, reason| Err(Unloadable { line, reason });
    let mut lines = Vec::new();
    let mut current: Option<LogicalLine> = None;
    let mut brackets: Vec<(u8, usize)> = Vec::new();
    let mut line_starts = true;
    let (mut i, mut line) = (0, 1);
    while i < bytes.len() {
        if std::mem::take(&mut line_starts) {
            let text = content[i..].trim_start_matches(BLANKS);
            let indent = &content[i..content.len() - text.len()];
            if !text.is_empty() && !text.starts_with(['\n', '#']) {
                let spaces = indent.bytes().all(|byte| byte == b' ') && !text.starts_with("\\\n");
                current = Some(LogicalLine {
                    first: line,
                    last: line,
                    column: spaces.then_some(indent.len()),
                    opens_block: false,
                });
            }
            i += indent.len();
            continue;
        }
        let start = i;
        i += 1;
        match bytes[start] {
            b' ' | b'\t' | b'\x0c' => continue,
            b'#' => {
                let rest = &bytes[start..];
                i = start + rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
                continue;
            }
            b'\\' if bytes.get(i) == Some(&b'\n') => {
                line += 1;
                i += 1;
                continue;
            }
            b'\n' => {
                if brackets.is_empty() {
                    if let Some(ended) = current.take() {
                        lines.push(LogicalLine {
                            last: line,
                            ..ended
                        });
                    }
                    line_starts = true;
                }
                line += 1;
                continue;
            }
            quote @ (b'\'' | b'"') => {
                let Some(end) = closed_literal(bytes, start, quote) else {
                    return wrong(line, "a string literal that is not closed");
                };
                line += content[start..end].matches('\n').count();
                i = end;
            }
            open @ (b'(' | b'[' | b'{') => brackets.push((open, line)),
            close @ (b')' | b']' | b'}') => match (brackets.pop(), close) {
                (Some((b'(', _)), b')') | (Some((b'[', _)), b']') | (Some((b'{', _)), b'}') => {}
                (None, _) => return wrong(line, "a closing bracket without an opening one"),
                _ => {
                    return wrong(
                        line,
                        "a closing bracket that does not match its opening one",
                    )
                }
            },
            _ => {}
        }
        if let Some(current) = &mut current {
            current.opens_block = bytes[start] == b':';
        }
    }
    if let Some((_, line)) = brackets.pop() {
        return wrong(line, "a bracket that is never closed");
    }
    lines.extend(current.map(|ended| LogicalLine {
        last: line,
        ..ended
    }));
    Ok(lines)
}

/// The index just past the string literal whose opening quote, `quote`, is
/// at `start`, or `None` where Python finds no end to it: an f-string as
/// [`skip_literal`] reads it, any other at a line end in a single-quoted
/// one that no backslash is before, and at the end of the text.
fn closed_literal(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    if is_fstring(bytes, start) {
        return skip_literal(bytes, start, quote);
    }
    let triple = bytes[start..].starts_with(&[quote; 3]);
    let width = if triple { 3 } else { 1 };
    let mut i = start + width;
    loop {
        match *bytes.get(i)? {
            b'\\' => i += 2,
            b'\n' if !triple => return None,
            byte if byte == quote && (!triple || bytes[i..].starts_with(&[quote; 3])) => {
                return Some(i + width);
            }
            _ => i += 1,
        }
    }
}

/// The first line whose indentation Python rejects. Nothing is judged when
/// the column of one is not known ([`LogicalLine::column`]).
fn wrong_indentation(lines: &[LogicalLine]) -> Option<Unloadable> {
    if lines.iter().any(|line| line.column.is_none()) {
        return None;
    }
    let no_body = |line| {
        let reason = "a block without an indented body";
        Some(Unloadable { line, reason })
    };
    // The columns of the blocks around the line, outermost first.
    let mut blocks = vec![0];
    let mut body_due = false;
    for line in lines {
        let column = line.column?;
        let deeper = blocks.last().is_none_or(|&block| column > block);
        if deeper && !body_due {
            let (line, reason) = (line.first, "an unexpected indent");
            return Some(Unloadable { line, reason });
        }
        if body_due && !deeper {
            return no_body(line.first);
        }
        if deeper {
            blocks.push(column);
        }
        blocks.retain(|&block| block <= column);
        if blocks.last() != Some(&column) {
            let (line, reason) = (line.first, "an unindent that matches no outer level");
            return Some(Unloadable { line, reason });
        }
        body_due = line.opens_block;
    }
    match lines.last() {
        Some(last) if body_due => no_body(last.last + 1),
        _ => None,
    }
}

/// The first `raise` that is a statement of a line at column 0, not the
/// body of a compound statement on one line: whatever runs before it, the
/// file does not load.
fn top_level_raise(content: &str) -> Option<Unloadable> {
    let raises = |stmt: &&str| {
        // A character past ASCII may continue a name (`raise` and U+0301).
        keyword_rest(stmt, "raise").is_some_and(|rest| !rest.starts_with(|c: char| !c.is_ascii()))
    };
    logical_statements(content)
        .into_iter()
        .find(|(_, raw)| {
            // A form feed starts the column again, but not past a
            // backslash in the indentation, which leaves a space here.
            !raw.trim_start_matches('\x0c').starts_with(BLANKS)
                && simple_statements(raw.trim()).iter().any(raises)
        })
        .map(|(line, _)| Unloadable {
            line,
            reason: "a raise statement at the top level",
        })
}

/// Split Python source into logical statements where CPython 3.12's
/// tokenizer ends them: physical lines joined while brackets are open, a
/// literal spans them, or a trailing backslash continues the line. A
/// literal ends where [`skip_literal`] ends it: an f-string past what its
/// replacement fields nest (PEP 701), a field's comments and line breaks
/// among them. A literal that scan cannot end is one Python rejects (its
/// nesting bound, [`MAX_FSTRING_NESTING`], lies past CPython's); it ends
/// as [`skip_string`] reads it, as this reader read every literal before
/// it knew f-strings, and [`simple_statements`] keeps its statement whole,
/// except past a comment the join stripped, where it may still split it
/// (texts Python rejects either way). Comments outside literals are
/// stripped. Yields `(1-based start line,
/// statement text)`; a line of simple statements joined by `;` is one text
/// ([`simple_statements`]).
fn logical_statements(content: &str) -> Vec<(usize, String)> {
    let bytes = content.as_bytes();
    let mut statements = Vec::new();

    let mut buf = String::new();
    let mut start_line = 1usize;
    let mut line = 1usize;
    let mut depth = 0i32;

    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                let end = skip_string(bytes, i, quote);
                let literal = &content[i..end];
                line += literal.bytes().filter(|&byte| byte == b'\n').count();
                buf.push_str(literal);
                i = end;
                continue;
            }
            b'#' => {
                // Comment: skip to (but not past) end of line.
                i += bytes[i..]
                    .iter()
                    .position(|&byte| byte == b'\n')
                    .unwrap_or(bytes.len() - i);
                continue;
            }
            bracket @ (b'(' | b'[' | b'{') => {
                depth += 1;
                buf.push(char::from(bracket));
            }
            bracket @ (b')' | b']' | b'}') => {
                depth -= 1;
                buf.push(char::from(bracket));
            }
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => {
                // Explicit line continuation: join without the backslash.
                buf.push(' ');
                line += 1;
                i += 1;
            }
            b'\n' => {
                line += 1;
                if depth > 0 {
                    buf.push('\n');
                } else {
                    if !buf.trim().is_empty() {
                        statements.push((start_line, std::mem::take(&mut buf)));
                    } else {
                        buf.clear();
                    }
                    start_line = line;
                }
            }
            _ => {
                // Any other character, whole: `i` is on a character
                // boundary, past ASCII bytes and whole literals only.
                let c = content[i..].chars().next().unwrap_or_default();
                buf.push(c);
                i += c.len_utf8();
                continue;
            }
        }
        i += 1;
    }

    if !buf.trim().is_empty() {
        statements.push((start_line, buf));
    }

    statements
}

/// The statements, trimmed, of `stmt`, a logical statement's trimmed text
/// ([`logical_statements`]): a line of simple statements joined by `;`
/// outside strings and brackets holds each of them, which Python runs one
/// after another (a trailing `;` adds none). Python reads a line so only
/// when none of its statements is empty, but a trailing one, and none is a
/// compound statement: none starts with a keyword no simple statement
/// starts with ([`NO_SIMPLE_STATEMENT`]) or opens a one-line body
/// ([`opens_one_line_body`]). Any other line is one statement, read as
/// before: a compound statement with a one-line body
/// (`if x: a = 1; b = 2`), or a line Python rejects (`x = 1;; y = 2`,
/// `x = 1; if y: z = 2`). Strings end where Python 3.12 ends them, an
/// f-string past what its replacement fields nest ([`skip_literal`]), as
/// they end in [`logical_statements`]. A line also stays one statement
/// when it holds a literal that scan cannot end, or a line break outside
/// strings and brackets. Both are texts Python rejects:
/// [`logical_statements`] ends a literal its scan cannot end as this
/// reader did before it knew f-strings, so past that literal, whose end
/// is unknown, the two scans may read the text apart, and a line break
/// is left outside strings and brackets only there (scratch
/// `t19b1b/out/fuzz-fallback-noguard.out`).
fn simple_statements(stmt: &str) -> Vec<&str> {
    let bytes = stmt.as_bytes();
    let mut semicolons = Vec::new();
    let (mut depth, mut i) = (0i32, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                match skip_literal(bytes, i, quote) {
                    Some(end) => i = end,
                    None => return vec![stmt],
                }
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth == 0 => semicolons.push(i),
            b'\n' if depth == 0 => return vec![stmt],
            _ => {}
        }
        i += 1;
    }
    if semicolons.is_empty() {
        return vec![stmt];
    }
    let mut start = 0;
    let mut parts = Vec::new();
    for end in semicolons.into_iter().chain([stmt.len()]) {
        parts.push(stmt[start..end].trim());
        start = end + 1;
    }
    if parts.last() == Some(&"") {
        parts.pop();
    }
    let simple = parts.iter().all(|part| {
        !part.is_empty()
            && !NO_SIMPLE_STATEMENT.contains(&leading_word(part).0)
            && !opens_one_line_body(part)
    });
    match simple {
        true => parts,
        false => vec![stmt],
    }
}

/// Python 3.12's keywords that start no simple statement: a compound
/// statement's (`if`, `def`, `async def`, ...) or an operator's (`and`,
/// `in`, ...). CPython 3.12.2 parses none of them after a `;` (scratch
/// `t19b1/fix4/out/keywords-after-semicolon.out`).
const NO_SIMPLE_STATEMENT: [&str; 17] = [
    "and", "as", "async", "class", "def", "elif", "else", "except", "finally", "for", "if", "in",
    "is", "or", "try", "while", "with",
];

/// Whether `text`, a statement's text, is a compound statement's header
/// and the start of its one-line body: its first colon outside strings
/// and brackets (no `:=`) ends neither one target, as an annotated
/// assignment's does ([`reads_as_one_target`]), nor a lambda's
/// parameters. That sees a `case` clause, whose keyword is a name's too
/// (`case 'a': x = 1; y = 2`). Strings end as [`simple_statements`] ends
/// them, and a literal that scan cannot end counts as a body.
fn opens_one_line_body(text: &str) -> bool {
    let bytes = text.as_bytes();
    let (mut depth, mut i) = (0i32, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                match skip_literal(bytes, i, quote) {
                    Some(end) => i = end,
                    None => return true,
                }
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b':' if depth == 0 && bytes.get(i + 1) != Some(&b'=') => {
                let before = &text[..i];
                return !reads_as_one_target(before) && !has_lambda(before);
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Split `identifier = <value>`, or the annotated assignment
/// `identifier: <annotation> = <value>`, which binds the identifier as the
/// plain one does ([`unannotated_target`]), at the first top-level `=`
/// that is a plain assignment (not `==`, `!=`, `<=`, `>=`, or an augmented
/// assignment). Returns `None` for anything that is not a simple
/// assignment to a bare name: a bare annotation (`identifier:
/// <annotation>`), which binds nothing, and a compound statement's one-line
/// body after a keyword (`else: x = 1`) among them.
fn split_assignment(stmt: &str) -> Option<(&str, &str)> {
    let bytes = stmt.as_bytes();
    let mut depth = 0i32;
    let mut string_quote: Option<u8> = None;

    for i in 0..bytes.len() {
        let b = bytes[i];
        if let Some(q) = string_quote {
            if b == q && (i == 0 || bytes[i - 1] != b'\\') {
                string_quote = None;
            }
            continue;
        }
        match b {
            b'\'' | b'"' => string_quote = Some(b),
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let next_eq = bytes.get(i + 1) == Some(&b'=');
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                if next_eq || matches!(prev, b'=' | b'!' | b'<' | b'>') {
                    return None; // comparison
                }
                if matches!(
                    prev,
                    b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' | b'@'
                ) {
                    return None; // augmented assignment
                }
                let name = bare_name(unannotated_target(&stmt[..i])?)?;
                return Some((name, stmt[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

/// `text`, trimmed, when it is a bare (ASCII) name.
fn bare_name(text: &str) -> Option<&str> {
    let name = text.trim();
    let is_identifier = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (is_identifier && !KEYWORDS.contains(&name)).then_some(name)
}

/// The names `stmt` assigns one value to, and the value: the one of a
/// simple assignment ([`split_assignment`]), or every target of a chained
/// one (`a = b = <value>`). `None` for any other statement, a chained
/// assignment with a target that is no bare name among them.
fn name_targets(stmt: &str) -> Option<(Vec<&str>, &str)> {
    let (name, value) = split_assignment(stmt)?;
    let Some((targets, value)) = chained_assignment(stmt) else {
        return Some((vec![name], value));
    };
    let names: Option<_> = targets.into_iter().map(bare_name).collect();
    Some((names?, value))
}

/// The targets, two or more, of a chained assignment and its value. `None`
/// for any other statement: one with a one-line body, whose assignment is
/// in the block or the scope its header opens, and a text Python rejects
/// that this reader keeps whole (`x = 1;; y = 2`,
/// [`simple_statements`]).
fn chained_assignment(stmt: &str) -> Option<(Vec<&str>, &str)> {
    let assignment = assignment(stmt);
    let several = |target: &str| target.trim().starts_with(['(', '[', '*']) || target.contains(',');
    let chained = assignment.targets.len() > 1
        && assignment.augmented.is_none()
        && compound_header(stmt).is_none()
        && (assignment.targets.iter()).all(|t| reads_as_one_target(t) || several(t));
    chained.then_some((assignment.targets, assignment.value))
}

/// Where the annotation of `target`, an assignment's target text, starts:
/// the index of its first `:` outside strings and brackets, when the text
/// before it reads as one target ([`reads_as_one_target`]), as an
/// annotated assignment (`name: <annotation> = <value>`) writes it. After
/// any other text, the colon ends a compound statement's header, whose
/// one-line body the rest of the text is: a keyword's (`else: x = 1`), or
/// a `case` clause's (`case 'a': rst_prolog = ...`), which
/// [`compound_header`] does not see. There is no annotation then: the
/// whole text is the target's, so [`target_bindings`] sees the body's
/// binding of a key (Sphinx 9.1.0 reads it, scratch
/// `t19b1-review/specs/case_oneline*`, `t19b1/fix1/specs/case_*`).
fn annotation_colon(target: &str) -> Option<usize> {
    let bytes = target.as_bytes();
    let (mut depth, mut i) = (0i32, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b':' if depth == 0 => return reads_as_one_target(&target[..i]).then_some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether `text` reads as one target an annotated assignment annotates
/// (Python 3.12's `single_target`): a name; an attribute or an item of a
/// name or of a bracketed expression, through any calls, attributes and
/// items (`x.y[0]`, `f(x).y`, `[x][0]`); or one of these in parentheses. A
/// keyword is no name, and two operands side by side (`case 'a'`) or an
/// operator make no target (scratch `t19b1/fix1/out/grammar.out`).
/// `case [x]` reads as none here either: outside a `match` block it is an
/// item of the name `case`, but in one a `case` clause with a sequence
/// pattern, and this reader, which does not tell the two apart
/// ([`COMPOUND_KEYWORDS`]), reads the clause, whose body may bind a key.
fn reads_as_one_target(text: &str) -> bool {
    /// Past the bracket that opens at `open` in `bytes`, if it closes.
    fn past_bracket(bytes: &[u8], open: usize) -> Option<usize> {
        let (mut depth, mut i) = (0i32, open);
        while i < bytes.len() {
            match bytes[i] {
                quote @ (b'\'' | b'"') => {
                    i = skip_string(bytes, i, quote);
                    continue;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + 1);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }
    let mut text = text.trim();
    // A target in parentheses, which no `case` clause is.
    let mut parenthesized = false;
    while text.starts_with('(') && past_bracket(text.as_bytes(), 0) == Some(text.len()) {
        text = text[1..text.len() - 1].trim();
        parenthesized = true;
    }
    let bytes = text.as_bytes();
    let past_name = |mut i: usize| {
        while bytes.get(i).is_some_and(|byte| is_identifier_byte(*byte)) {
            i += 1;
        }
        i
    };
    let past_spaces = |mut i: usize| {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        i
    };
    // The first operand, and whether the text so far is a target: a name
    // is, a bracketed expression is not.
    let (mut i, mut target) = match bytes.first() {
        Some(b'(' | b'[' | b'{') => match past_bracket(bytes, 0) {
            Some(past) => (past, false),
            None => return false,
        },
        Some(&byte) if is_identifier_byte(byte) && !byte.is_ascii_digit() => {
            let past = past_name(0);
            let name = &text[..past];
            if KEYWORDS.contains(&name) {
                return false;
            }
            (past, true)
        }
        _ => return false,
    };
    let operand = &text[..i];
    // What follows it: attributes and items, which are targets, and
    // calls, which are not.
    let mut trailers = Vec::new();
    loop {
        i = past_spaces(i);
        let Some(&byte) = bytes.get(i) else {
            break;
        };
        let past = match byte {
            b'.' => {
                let start = past_spaces(i + 1);
                Some(past_name(start)).filter(|past| *past > start)
            }
            b'[' | b'(' => past_bracket(bytes, i),
            _ => None,
        };
        let Some(past) = past else {
            return false;
        };
        trailers.push(byte);
        (i, target) = (past, byte != b'(');
    }
    // `case [x]`: the name `case` and one item.
    target && (parenthesized || !(operand == "case" && trailers == b"["))
}

/// What `target`, an assignment's target text, binds, trimmed: all of it,
/// or an annotated assignment's text before its annotation
/// ([`annotation_colon`]), which is read, not bound. `None` for an empty
/// annotation, which Python rejects.
fn unannotated_target(target: &str) -> Option<&str> {
    match annotation_colon(target) {
        Some(colon) if target[colon + 1..].trim().is_empty() => None,
        Some(colon) => Some(target[..colon].trim()),
        None => Some(target.trim()),
    }
}

/// A `def` or `class` statement whose body the statements after it, more
/// indented, are in: a scope of its own, where a statement binds a local
/// variable or a class attribute, not the module's name, unless a `global`
/// statement in it names that name.
struct Scope {
    /// The header's indentation ([`indentation`]).
    indent: usize,
    /// Whether it is a `def`'s: a function body runs when something calls
    /// the function, after every top-level statement (`setup(app)`, an
    /// event handler), where a class body runs where its `class` statement
    /// does, while `conf.py` runs.
    function: bool,
    /// The names the scope's `global` statements name.
    globals: Vec<String>,
}

impl Scope {
    /// Whether a `global` statement in the scope names `name`.
    fn declares_global(&self, name: &str) -> bool {
        self.globals.iter().any(|global| global == name)
    }
}

/// The words of `stmt`: its names, and those its strings hold.
fn words_of(stmt: &str) -> HashSet<&str> {
    stmt.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .collect()
}

/// Whether `stmt` reaches the module's namespace otherwise than by a name it
/// binds ([`NAMESPACE_REACHES`], a star import). What its string literals
/// say is data ([`code_of`]), unless the statement looks an attribute up by
/// such a name ([`ATTRIBUTE_LOOKUPS`]).
fn reaches_namespace(stmt: &str) -> bool {
    let code = code_of(stmt);
    let words = words_of(&code);
    let holds = |words: &HashSet<&str>, names: &[&str]| names.iter().any(|n| words.contains(n));
    imported_names(stmt).is_some() && code.contains('*')
        || holds(&words, &NAMESPACE_REACHES)
        || holds(&words, &ATTRIBUTE_LOOKUPS) && holds(&words_of(stmt), &NAMESPACE_REACHES)
}

/// The names that a statement which reaches the module's namespace, whose
/// code is `code` ([`code_of`]), may bind to what it reaches: those an
/// import binds from an item, or a module, that `holds_a_reach`; the names a
/// `for`, an `as`, a `:=`, a `def` and a `class` bind; and every name in an
/// assignment's targets when its value holds a reach or one of those names
/// (`for h in [globals]: g = h`), or when only a string of `code` names the
/// reach. `sys.modules['x'] = None` binds none. (A `def` or a `class` with a
/// reach on the lines of its body needs none: that leaves every value
/// uncertain for good.)
fn names_bound_to_a_reach(code: &str, holds_a_reach: impl Fn(&str) -> bool) -> Vec<&str> {
    if let Some((module, items)) = import_items(code) {
        let whole = holds_a_reach(module);
        return (items.split(','))
            .filter(|item| whole || holds_a_reach(item))
            .filter_map(|item| imported_name(item, !module.is_empty()))
            .collect();
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut bound: Vec<&str> = Vec::new();
    // The keyword whose names the scan is in, and whether they are in
    // brackets (`as (a, b)`).
    let mut binder: Option<(&str, bool)> = None;
    let mut rest = code;
    while let Some(start) = rest.find(is_word) {
        let (between, text) = rest.split_at(start);
        let (word, after) = text.split_at(text.find(|c| !is_word(c)).unwrap_or(text.len()));
        rest = after;
        if matches!(word, "for" | "as" | "def" | "class") {
            binder = Some((word, false));
            continue;
        }
        binder = match binder {
            Some(("for", _)) if word == "in" => None,
            Some(("as", true)) if between.contains(')') => None,
            Some((keyword, bracketed)) => {
                bound.push(word);
                let bracketed = bracketed || between.contains('(');
                (keyword == "for" || keyword == "as" && bracketed).then_some((keyword, bracketed))
            }
            None => None,
        };
        if after.trim_start().starts_with(":=") {
            bound.push(word);
        }
    }
    // The body of a header may hold what the header binds.
    let body = compound_header(code).map_or(code, |header| header.body);
    let by_a_string = !holds_a_reach(code);
    for stmt in simple_statements(body) {
        let Assignment { targets, value, .. } = assignment(stmt);
        let in_value =
            holds_a_reach(value) || bound.iter().any(|name| words_of(value).contains(name));
        if in_value || by_a_string {
            bound.extend(targets.into_iter().flat_map(words_of));
        }
    }
    bound
        .retain(|word| !word.starts_with(|c: char| c.is_ascii_digit()) && !KEYWORDS.contains(word));
    bound
}

/// `stmt` with a blank for each string literal, its prefix too, and for an
/// f-string the text of its replacement fields, each in parentheses and
/// whole, the strings they nest among it. The
/// whole of a statement that holds a literal [`skip_literal`] cannot end.
fn code_of(stmt: &str) -> Cow<'_, str> {
    let bytes = stmt.as_bytes();
    let mut code = String::new();
    // Where the code not yet copied starts.
    let (mut from, mut i) = (0, 0);
    while i < bytes.len() {
        let quote @ (b'\'' | b'"') = bytes[i] else {
            i += 1;
            continue;
        };
        let Some(end) = skip_literal(bytes, i, quote) else {
            return Cow::Borrowed(stmt);
        };
        let before = &stmt[from..i];
        let bare = before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
        let prefix = &before[bare.len()..];
        let prefixes = ["r", "u", "b", "f", "br", "rb", "fr", "rf"];
        let is_prefix = prefixes.iter().any(|p| prefix.eq_ignore_ascii_case(p));
        code.push_str(if is_prefix { bare } else { before });
        code.push(' ');
        if is_fstring(bytes, i) {
            let triple = bytes[i..].starts_with(&[quote; 3]);
            let fstring = FStringQuote { quote, triple };
            let mut at = i + fstring.width();
            while at < end {
                match bytes[at] {
                    b'\\' => at = skip_escape(bytes, at),
                    brace @ (b'{' | b'}') if bytes.get(at + 1) == Some(&brace) => at += 2,
                    b'{' => {
                        let Some(past) = skip_field(bytes, at + 1, fstring, 0) else {
                            return Cow::Borrowed(stmt);
                        };
                        code.push('(');
                        code.push_str(&stmt[at + 1..past - 1]);
                        code.push(')');
                        at = past;
                    }
                    _ => at += 1,
                }
            }
        }
        from = end;
        i = end;
    }
    code.push_str(&stmt[from..]);
    Cow::Owned(code)
}

/// Whether a binding of `name` in `scopes`, innermost last, binds the
/// module's name: at the top level, or where the innermost scope declares
/// it `global`. Anywhere else it binds a local variable or a class
/// attribute.
fn binds_module_name(scopes: &[Scope], name: &str) -> bool {
    scopes
        .last()
        .is_none_or(|scope| scope.declares_global(name))
}

/// The indentation of `raw`, a logical statement as [`logical_statements`]
/// yields it: its leading columns, as Python's tokenizer counts them (a tab
/// to the next multiple of 8; a form feed starts the count again).
fn indentation(raw: &str) -> usize {
    let mut column = 0;
    for c in raw.chars() {
        match c {
            ' ' => column += 1,
            '\t' => column = (column / 8 + 1) * 8,
            '\x0c' => column = 0,
            _ => break,
        }
    }
    column
}

/// What a statement's binding of a key of [`MUST_EVALUATE`] binds, in the
/// scope it runs in ([`PythonConfigParser::bind`]).
enum Binding<'s> {
    /// A local variable or a class attribute: nothing this reader reads.
    Local,
    /// `key = <value_src>`, the key the one target, at the top level.
    Assign(&'s str),
    /// `key op= <value_src>` at the top level; `plus` for `+=`.
    Augment { plus: bool, value_src: &'s str },
    /// `del key` at the top level.
    Delete,
    /// Any other binding: why this reader cannot evaluate it, whether it
    /// binds the module's name whenever `conf.py` runs, whether it runs
    /// after every top-level statement ([`Pending`]), and whether a `-D`
    /// override replaces it ([`Unevaluable::overridable`]).
    Opaque {
        reason: &'static str,
        definite: bool,
        deferred: bool,
        overridable: bool,
    },
}

/// A statement's binding of a key of [`MUST_EVALUATE`] as the statement
/// alone tells it, before the scope it runs in decides what it binds
/// ([`resolve`]).
enum Bound<'s> {
    Assign(&'s str),
    Augment {
        plus: bool,
        value_src: &'s str,
    },
    Delete,
    /// Another binding of the name: why this reader cannot evaluate it, and
    /// whether it binds the name whenever the statement runs.
    Other {
        reason: &'static str,
        definite: bool,
    },
    /// An item named like the key of `conf.py`'s namespace,
    /// `globals()['rst_prolog'] = ...`: a binding of the name, as [`Self::Other`]
    /// is at the top level. In a function or a class body, `globals()` is
    /// still the module's namespace (`everywhere`), but `vars()` and
    /// `locals()` are the body's own, where an item binds nothing (Sphinx
    /// 9.1.0, scratch `t17b-fix3/specs/globals_*`, `vars_*`, `locals_*`).
    Namespace {
        reason: &'static str,
        definite: bool,
        everywhere: bool,
    },
    /// A binding no `-D` override replaces ([`Unevaluable::overridable`]):
    /// an attribute or an item named like the key, or a `setattr` call
    /// naming it, of any object but `conf.py`'s namespace, and why. Sphinx
    /// 9.1.0 reads `app.config.rst_prolog = ...` in `setup(app)`, and
    /// `config.rst_epilog = ...` in a `config-inited` handler (scratch
    /// `t17b-fix1/specs/attr_*`), over any override
    /// (`t17b-fix2/specs/attr_*`), and `app.config['rst_prolog'] = ...`
    /// and `setattr(app.config, 'rst_prolog', ...)` alike
    /// (`t17b-fix3/specs/item_setup*`, `setattr_setup*`).
    Attribute {
        reason: &'static str,
    },
}

/// The keys of [`MUST_EVALUATE`] that `stmt`, a logical statement at
/// `indent`, binds, and what each binding binds in the scope it runs in:
/// `scopes`, which a `def` or `class` header opens one in and a `global`
/// statement declares names in; and whether the statement binds anything
/// else, which this reader drops ([`statement_bindings`]). A statement
/// that binds neither key returns no binding.
///
/// The bindings it sees are an assignment's targets (`=`, `op=`, an
/// annotated, a tuple, starred or chained target; a name, an attribute, or
/// an item whose subscript is a string literal, but not a subscript's key,
/// an annotation or a lambda's parameter), `del`'s, a `for`'s, a `with`'s
/// or an `except`'s target, an assignment expression, an import's names, a
/// `def`'s or a `class`'s name, and a `setattr` call whose name is a string
/// literal, bare or after a `.` ([`setattr_keys`]). Each target that binds
/// a key is a binding of its own: a statement can bind the module's name
/// and an attribute of that name both. A star import, `exec(...)`, and a
/// key that a subscript or a `setattr` call names otherwise than by a
/// literal bind names it cannot see.
fn bindings<'s>(
    stmt: &'s str,
    indent: usize,
    scopes: &mut Vec<Scope>,
) -> (Vec<(&'static str, Binding<'s>)>, bool) {
    let in_block = indent > 0;
    let Some(header) = compound_header(stmt) else {
        return simple_bindings(stmt, scopes, in_block);
    };
    // A header binds in the scope around it.
    let (bound, mut others) = header.bindings();
    let mut found: Vec<(&'static str, Binding<'s>)> = bound
        .into_iter()
        .map(|(key, bound)| (key, resolve(bound, key, scopes, in_block)))
        .collect();
    let opens_scope = matches!(header.keyword, "def" | "class");
    if opens_scope {
        scopes.push(Scope {
            indent,
            function: header.keyword == "def",
            globals: Vec::new(),
        });
    }
    if !header.body.is_empty() {
        // A one-line compound statement: its body is in the scope the
        // header opens, or in a block. Its bindings stand beside the
        // header's, of the same key too, as each target's does
        // ([`PythonConfigParser::opaque`] keeps a key's first of each
        // kind).
        let (body, body_others) = simple_bindings(header.body, scopes, true);
        found.extend(body);
        others |= body_others;
        if opens_scope {
            scopes.pop();
        }
    }
    (found, others)
}

/// [`bindings`] of a simple statement, in `scopes`, `in_block` when a
/// compound statement at the top level holds it: a `global` statement
/// declares its names in the innermost scope, and binds nothing.
fn simple_bindings<'s>(
    stmt: &'s str,
    scopes: &mut [Scope],
    in_block: bool,
) -> (Vec<(&'static str, Binding<'s>)>, bool) {
    if let Some(names) = keyword_rest(stmt, "global") {
        if let Some(scope) = scopes.last_mut() {
            for name in names.split(',').map(str::trim) {
                if !scope.declares_global(name) {
                    scope.globals.push(name.to_string());
                }
            }
        }
        return (Vec::new(), false);
    }
    let (bound, others) = statement_bindings(stmt);
    let found = bound
        .into_iter()
        .map(|(key, bound)| (key, resolve(bound, key, scopes, in_block)))
        .collect();
    (found, others)
}

/// What `bound`, a statement's binding of `key`, binds in the scope it
/// runs in. An attribute's or an item's of any object but `conf.py`'s
/// namespace runs after every top-level statement (in a function Sphinx
/// calls), and no `-D` override replaces it. A binding of the module's
/// name in a function or a class body, which a `global` statement or an
/// item of `globals()` makes, is one an override replaces: in a function
/// (a method, or a class in a function, included) it runs after every
/// top-level statement too, and in a class body where the `class`
/// statement runs, as a statement in a block may. In a function or a
/// class body otherwise, a name, or an item of `vars()` or `locals()`, is
/// the scope's own. At the top level, in a block, a statement may run
/// once, many times or not at all.
fn resolve<'s>(
    bound: Bound<'s>,
    key: &'static str,
    scopes: &[Scope],
    in_block: bool,
) -> Binding<'s> {
    let deferred = scopes.iter().any(|scope| scope.function);
    match bound {
        Bound::Attribute { reason } => {
            return Binding::Opaque {
                reason,
                definite: false,
                deferred: true,
                overridable: false,
            };
        }
        Bound::Namespace {
            reason, everywhere, ..
        } if !scopes.is_empty() => {
            return match everywhere {
                true => Binding::Opaque {
                    reason,
                    definite: false,
                    deferred,
                    overridable: true,
                },
                false => Binding::Local,
            };
        }
        _ => {}
    }
    match scopes.last() {
        Some(scope) if !scope.declares_global(key) => Binding::Local,
        Some(_) => Binding::Opaque {
            reason: "a binding in a function or class body that declares it global",
            definite: false,
            deferred,
            overridable: true,
        },
        None if in_block => Binding::Opaque {
            reason: match bound {
                Bound::Delete => "a del inside a block",
                Bound::Namespace { reason, .. } => reason,
                _ => "an assignment inside a block",
            },
            definite: false,
            deferred: false,
            overridable: true,
        },
        None => match bound {
            Bound::Assign(value_src) => Binding::Assign(value_src),
            Bound::Augment { plus, value_src } => Binding::Augment { plus, value_src },
            Bound::Delete => Binding::Delete,
            Bound::Other { reason, definite }
            | Bound::Namespace {
                reason, definite, ..
            } => Binding::Opaque {
                reason,
                definite,
                deferred: false,
                overridable: true,
            },
            Bound::Attribute { .. } => unreachable!("handled above"),
        },
    }
}

/// The bindings of the keys of [`MUST_EVALUATE`] that the simple statement
/// `stmt` makes, as the statement alone tells them: an import's names,
/// `del`'s targets, an assignment's targets, an assignment expression's, a
/// `setattr` call's. Also whether it binds anything else (another name,
/// an attribute of another name, an item a string literal naming a key
/// does not subscript), which this reader drops; an import's other names
/// aside, as this reader drops any import unwarned.
fn statement_bindings(stmt: &str) -> (Vec<(&'static str, Bound<'_>)>, bool) {
    let mut found: Vec<(&'static str, Bound<'_>)> = Vec::new();
    if let Some(names) = imported_names(stmt) {
        for key in MUST_EVALUATE {
            if names.contains(&key) {
                let (reason, definite) = ("an import", true);
                found.push((key, Bound::Other { reason, definite }));
            }
        }
        return (found, false);
    }
    if let Some(targets) = keyword_rest(stmt, "del") {
        let targets = target_bindings(targets);
        for key in MUST_EVALUATE {
            if targets.names.contains(&key) {
                found.push((key, Bound::Delete));
            }
            if targets.attributes.contains(&key) {
                let reason = "a del of an attribute of that name";
                found.push((key, Bound::Attribute { reason }));
            }
        }
        found.extend(targets.item_bindings(true, false));
        return (found, targets.binds_others());
    }
    let assignment = assignment(stmt);
    let targets: Vec<TargetBindings<'_>> = assignment
        .targets
        .iter()
        .map(|target| target_bindings(target))
        .collect();
    let walrus = walrus_targets(stmt);
    for key in MUST_EVALUATE {
        if targets.iter().any(|target| target.names.contains(&key)) {
            // An annotated assignment binds its one target as a plain one
            // does (scratch `t17b-rr3/specs/ann*`).
            let alone = matches!(
                assignment.targets[..],
                [target] if unannotated_target(target) == Some(key)
            );
            let value_src = assignment.value;
            let bound = match (alone, assignment.augmented) {
                (true, None) => Bound::Assign(value_src),
                (true, Some(operator)) => Bound::Augment {
                    plus: operator == "+",
                    value_src,
                },
                (false, None) => Bound::Other {
                    reason: "an assignment it cannot evaluate",
                    definite: true,
                },
                (false, Some(_)) => Bound::Other {
                    reason: "an augmented assignment",
                    definite: true,
                },
            };
            found.push((key, bound));
        } else if walrus.contains(&key) {
            let (reason, definite) = ("an assignment expression", false);
            found.push((key, Bound::Other { reason, definite }));
        }
        if targets
            .iter()
            .any(|target| target.attributes.contains(&key))
        {
            let reason = "an assignment to an attribute of that name";
            found.push((key, Bound::Attribute { reason }));
        }
    }
    for target in &targets {
        found.extend(target.item_bindings(false, true));
    }
    for key in setattr_keys(stmt) {
        let reason = "a setattr call with that name";
        found.push((key, Bound::Attribute { reason }));
    }
    let others = targets.iter().any(TargetBindings::binds_others) || binds_other_names(&walrus);
    (found, others)
}

/// Whether `names`, the names a statement binds with assignment
/// expressions ([`walrus_targets`]), hold one that is no key of
/// [`MUST_EVALUATE`].
fn binds_other_names(names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| !name.is_empty() && !MUST_EVALUATE.contains(name))
}

/// The key of [`MUST_EVALUATE`] that `text`, a `str` literal, names.
fn key_named(text: &str) -> Option<&'static str> {
    match parse_python_literal_typed(text) {
        Ok((serde_json::Value::String(name), "str")) => {
            MUST_EVALUATE.into_iter().find(|key| *key == name)
        }
        _ => None,
    }
}

/// Which of `globals()`, `vars()` and `locals()` the text `base` calls,
/// spaced or parenthesized as it may be: `conf.py`'s namespace, at its top
/// level.
fn namespace_call(base: &str) -> Option<&'static str> {
    let compact: String = base.chars().filter(|c| !c.is_whitespace()).collect();
    let mut call = compact.as_str();
    while let Some(inner) = call
        .strip_prefix('(')
        .and_then(|call| call.strip_suffix(')'))
    {
        call = inner;
    }
    ["globals", "vars", "locals"]
        .into_iter()
        .find(|name| call.strip_prefix(name) == Some("()"))
}

/// What `base[index]`, an item a target binds (or a `del` deletes),
/// binds of a key of [`MUST_EVALUATE`]: nothing unless `index` is a `str`
/// literal naming the key ([`key_named`]). An item of `globals()`,
/// `vars()` or `locals()` binds the module's name ([`Bound::Namespace`],
/// `definite` as the statement's target binds it); an item of any other
/// object is a binding no `-D` override replaces ([`Bound::Attribute`]):
/// `Config.__setitem__` sets Sphinx's configuration's attribute
/// (`config.py:481-482`), and this reader cannot tell another object from
/// that configuration.
fn item_binding<'s>(
    base: &str,
    index: &str,
    del: bool,
    definite: bool,
) -> Option<(&'static str, Bound<'s>)> {
    let key = key_named(index)?;
    let reason = match del {
        true => "a del of an item of that name",
        false => "an assignment to an item of that name",
    };
    let bound = match namespace_call(base) {
        Some(call) => Bound::Namespace {
            reason,
            definite,
            everywhere: call == "globals",
        },
        None => Bound::Attribute { reason },
    };
    Some((key, bound))
}

/// The keys of [`MUST_EVALUATE`] that the `setattr(<object>, <name>,
/// <value>)` calls in `text` name, with a `str` literal as the second
/// argument, outside strings. Sphinx reads `setattr(app.config,
/// 'rst_prolog', ...)` in `setup(app)` over any `-D` override (scratch
/// `t17b-fix3/specs/setattr_setup*`), and this reader cannot tell another
/// object from Sphinx's configuration.
///
/// A `setattr` after a `.` is read as the builtin too (ledger "Ruling
/// (T19b1 fix round 4, revert item 5)"): this reader cannot tell a method
/// of that name from the builtin reached through its module, to which an
/// import, an assignment or a parameter can give any name
/// (`t19b1/fix2/specs/builtins_*`, `t19b1/fix3/specs/`,
/// `t19b1-rereview-r3/specs/`). A method of an object of `conf.py`'s own
/// fails closed where Sphinx 9.1.0 reads the later literal
/// (`t17b-rr3/specs/dot_setattr*`). `getattr(builtins, 'setattr')` is not
/// seen.
fn setattr_keys(text: &str) -> Vec<&'static str> {
    let bytes = text.as_bytes();
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            byte if is_identifier_byte(byte) => {
                let start = i;
                while i < bytes.len() && is_identifier_byte(bytes[i]) {
                    i += 1;
                }
                if &text[start..i] != "setattr" {
                    continue;
                }
                let open = i + text[i..].len() - text[i..].trim_start().len();
                if bytes.get(open) == Some(&b'(') {
                    let arguments = call_arguments(text, open);
                    if let Some(key) = arguments.get(1).and_then(|name| key_named(name)) {
                        keys.push(key);
                    }
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    keys
}

/// The arguments, trimmed, of the call whose `(` is at `open` in `text`:
/// split at its commas outside strings and brackets.
fn call_arguments(text: &str, open: usize) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut arguments = Vec::new();
    let (mut depth, mut start, mut i) = (0i32, open + 1, open + 1);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth > 0 => depth -= 1,
            b')' | b']' | b'}' => break,
            b',' if depth == 0 => {
                arguments.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    arguments.push(text[start..i.min(bytes.len())].trim());
    arguments
}

/// The keys of [`MUST_EVALUATE`] whose value can be a list or a dict,
/// which a statement can change in place ([`in_place_changes`]).
const CHANGED_IN_PLACE: [&str; 1] = ["source_suffix"];

/// The methods of a list or a dict that change it in place.
const MUTATING_METHODS: [&str; 15] = [
    "append",
    "extend",
    "insert",
    "remove",
    "pop",
    "clear",
    "sort",
    "reverse",
    "update",
    "setdefault",
    "popitem",
    "__setitem__",
    "__delitem__",
    "__iadd__",
    "__ior__",
];

/// The bindings of the keys of [`CHANGED_IN_PLACE`] that `stmt`, a logical
/// statement at `indent` in `scopes`, makes by changing the value in
/// place: a call of one of [`MUTATING_METHODS`] on the name (`key.append(
/// ...)`, not after a `.`, outside strings), or an item of the name that
/// an assignment's target or a `del` binds (`key['.md'] = ...`). Each
/// is one this reader cannot evaluate, which a `-D` override of the key
/// replaces; in a function it runs after every top-level statement, and in
/// a block it may not run. (The binding scan of [`bindings`] reads the
/// name's bindings, which these are not.)
fn in_place_changes<'s>(
    stmt: &str,
    indent: usize,
    scopes: &[Scope],
) -> Vec<(&'static str, Binding<'s>)> {
    let header = compound_header(stmt);
    let deferred = scopes.iter().any(|scope| scope.function)
        || header
            .as_ref()
            .is_some_and(|header| header.keyword == "def" && !header.body.is_empty());
    let in_block = indent > 0 || header.is_some() || !scopes.is_empty();
    let opaque = |reason| Binding::Opaque {
        reason,
        definite: !in_block,
        deferred,
        overridable: true,
    };
    let mut found = Vec::new();
    for key in method_changes(stmt) {
        found.push((key, opaque("a call of a method that changes it")));
    }
    let body = header.as_ref().map_or(stmt, |header| header.body);
    let (targets, del) = match keyword_rest(body, "del") {
        Some(targets) => (vec![targets], true),
        None => (assignment(body).targets, false),
    };
    for target in targets {
        for (base, _) in target_bindings(target).items {
            if let Some(key) = CHANGED_IN_PLACE.into_iter().find(|key| *key == base) {
                let reason = match del {
                    true => "a del of an item of it",
                    false => "an assignment to an item of it",
                };
                found.push((key, opaque(reason)));
            }
        }
    }
    found
}

/// The keys of [`CHANGED_IN_PLACE`] on which `text` calls one of
/// [`MUTATING_METHODS`]: the name, not after a `.`, then `.`, the method
/// and `(`, outside strings, spaced as Python allows.
fn method_changes(text: &str) -> Vec<&'static str> {
    let bytes = text.as_bytes();
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            byte if is_identifier_byte(byte) => {
                let start = i;
                while i < bytes.len() && is_identifier_byte(bytes[i]) {
                    i += 1;
                }
                let after_dot = text[..start].trim_end().ends_with('.');
                let Some(key) = CHANGED_IN_PLACE
                    .into_iter()
                    .find(|key| *key == &text[start..i])
                    .filter(|_| !after_dot)
                else {
                    continue;
                };
                let called = text[i..]
                    .trim_start()
                    .strip_prefix('.')
                    .map(|rest| leading_word(rest.trim_start()))
                    .filter(|(method, _)| MUTATING_METHODS.contains(method))
                    .is_some_and(|(_, rest)| rest.trim_start().starts_with('('));
                if called && !keys.contains(&key) {
                    keys.push(key);
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    keys
}

/// A top-level function's block ([`function_body`]).
struct FunctionBody<'s> {
    /// The indentation of the block's own level.
    indent: usize,
    /// The block's statements, each `(line, indentation, statement)`.
    statements: Vec<(usize, usize, &'s str)>,
}

/// The block of the last top-level `def <name>(...)` among `statements`
/// (each `(line, indentation, statement)`) whose body is a block.
fn function_body<'s>(
    statements: &[(usize, usize, &'s str)],
    name: &str,
) -> Option<FunctionBody<'s>> {
    let start = statements.iter().rposition(|&(_, indent, stmt)| {
        indent == 0
            && compound_header(stmt).is_some_and(|header| {
                header.keyword == "def"
                    && header.body.is_empty()
                    && leading_word(header.text).0 == name
            })
    })?;
    let statements: Vec<(usize, usize, &str)> = statements[start + 1..]
        .iter()
        .take_while(|(_, indent, _)| *indent > 0)
        .copied()
        .collect();
    Some(FunctionBody {
        indent: statements.first()?.1,
        statements,
    })
}

/// Adds to `bound` each key of [`MUST_EVALUATE`] whose attribute or item,
/// of any object but `conf.py`'s namespace, `stmt` binds, or a `setattr`
/// call names ([`Bound::Attribute`]).
fn note_attribute_bindings(stmt: &str, bound: &mut Vec<&'static str>) {
    let mut found = Vec::new();
    match compound_header(stmt) {
        Some(header) => {
            found.extend(header.bindings().0);
            found.extend(statement_bindings(header.body).0);
        }
        None => found.extend(statement_bindings(stmt).0),
    }
    for (key, binding) in found {
        if matches!(binding, Bound::Attribute { .. }) && !bound.contains(&key) {
            bound.push(key);
        }
    }
}

/// The function `stmt` connects to `config-inited` at the default
/// priority: `<object>.connect('config-inited', <name>)`, with the two
/// arguments alone, the second a name.
fn config_inited_handler(stmt: &str) -> Option<&str> {
    let bytes = stmt.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'.' => {
                let after = keyword_rest(stmt[i + 1..].trim_start(), "connect")
                    .map(str::trim_start)
                    .filter(|after| after.starts_with('('));
                if let Some(after) = after {
                    if let [event, handler] = call_arguments(stmt, stmt.len() - after.len())[..] {
                        let connects = matches!(
                            parse_python_literal_typed(event),
                            Ok((serde_json::Value::String(event), "str")) if event == "config-inited"
                        );
                        let named = !handler.is_empty()
                            && leading_word(handler).0 == handler
                            && !handler.starts_with(|c: char| c.is_ascii_digit());
                        if connects && named {
                            return Some(handler);
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// A compound statement's header: its keyword (`async` dropped), the text
/// between the keyword and the colon, and the body after the colon on the
/// same line (empty when the body is a block).
struct Header<'s> {
    keyword: &'static str,
    text: &'s str,
    body: &'s str,
}

/// The compound statements whose header can bind a name or end in a
/// one-line body. (`match` and `case`, soft keywords, are not told apart
/// from names here: a `case` pattern's capture binds a name this reader
/// does not see.)
const COMPOUND_KEYWORDS: [&str; 11] = [
    "if", "elif", "else", "while", "for", "try", "except", "finally", "with", "def", "class",
];

/// `stmt`'s header, when it is a compound statement: its keyword, then a
/// colon outside strings and brackets that no `=` follows (`:=`).
fn compound_header(stmt: &str) -> Option<Header<'_>> {
    let (word, rest) = leading_word(stmt);
    let (word, rest) = match word {
        "async" => leading_word(rest.trim_start()),
        _ => (word, rest),
    };
    let keyword = COMPOUND_KEYWORDS
        .into_iter()
        .find(|keyword| *keyword == word)?;
    let bytes = rest.as_bytes();
    let (mut depth, mut i) = (0i32, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b':' if depth == 0 && bytes.get(i + 1) != Some(&b'=') => {
                return Some(Header {
                    keyword,
                    text: rest[..i].trim(),
                    body: rest[i + 1..].trim(),
                });
            }
            _ => {}
        }
        i += 1;
    }
    None
}

impl<'s> Header<'s> {
    /// The keys of [`MUST_EVALUATE`] the header binds: a `for`'s target, a
    /// `with`'s or an `except`'s `as` target (a name, an attribute or an
    /// item, as an assignment's, [`statement_bindings`]), a `def`'s or a
    /// `class`'s name, an assignment expression or a `setattr` call in its
    /// expressions; and whether it binds anything else, a `def`'s or a
    /// `class`'s name that is no key among them.
    fn bindings(&self) -> (Vec<(&'static str, Bound<'s>)>, bool) {
        let mut found: Vec<(&'static str, Bound<'s>)> = Vec::new();
        let mut others = false;
        let mut targets = |targets: TargetBindings<'_>, reason: &'static str, definite: bool| {
            for key in MUST_EVALUATE {
                if targets.names.contains(&key) {
                    found.push((key, Bound::Other { reason, definite }));
                }
                if targets.attributes.contains(&key) {
                    let reason = "an assignment to an attribute of that name";
                    found.push((key, Bound::Attribute { reason }));
                }
            }
            found.extend(targets.item_bindings(false, definite));
            others |= targets.binds_others();
        };
        match self.keyword {
            "for" => targets(
                target_bindings(for_target(self.text)),
                "a for target",
                false,
            ),
            "with" | "except" => {
                for target in as_targets(self.text) {
                    match self.keyword {
                        "with" => targets(target_bindings(target), "a with target", true),
                        _ => targets(target_bindings(target), "an except target", false),
                    }
                }
            }
            "def" | "class" => {
                let (name, _) = leading_word(self.text);
                let reason = match self.keyword {
                    "def" => "a def statement",
                    _ => "a class statement",
                };
                match MUST_EVALUATE.into_iter().find(|key| *key == name) {
                    Some(key) => found.push((
                        key,
                        Bound::Other {
                            reason,
                            definite: true,
                        },
                    )),
                    None => others = true,
                }
            }
            _ => {}
        }
        let walrus = walrus_targets(self.text);
        for key in MUST_EVALUATE {
            let named = found.iter().any(|(bound, binding)| {
                *bound == key && !matches!(binding, Bound::Attribute { .. })
            });
            if !named && walrus.contains(&key) {
                let (reason, definite) = ("an assignment expression", false);
                found.push((key, Bound::Other { reason, definite }));
            }
        }
        for key in setattr_keys(self.text) {
            let reason = "a setattr call with that name";
            found.push((key, Bound::Attribute { reason }));
        }
        (found, others || binds_other_names(&walrus))
    }
}

/// The identifier `text` starts with (empty when it starts with something
/// else), and what follows it.
fn leading_word(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    text.split_at(end)
}

/// `text` after `keyword`, when `text` starts with it as a whole word.
fn keyword_rest<'s>(text: &'s str, keyword: &str) -> Option<&'s str> {
    let rest = text.strip_prefix(keyword)?;
    match rest.chars().next() {
        Some(c) if c.is_alphanumeric() || c == '_' => None,
        _ => Some(rest),
    }
}

/// A `for` header's target: the text before the first `in` outside
/// strings and brackets.
fn for_target(text: &str) -> &str {
    let bytes = text.as_bytes();
    let (mut depth, mut i) = (0i32, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            byte if is_identifier_byte(byte) => {
                let start = i;
                while i < bytes.len() && is_identifier_byte(bytes[i]) {
                    i += 1;
                }
                if depth == 0 && &text[start..i] == "in" {
                    return &text[..start];
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    text
}

/// The targets of the `as` clauses in `text`, a `with` or an `except`
/// header's: after each `as` outside strings, a name, an attribute, or a
/// bracketed target, up to the `,` or the end of the clause.
fn as_targets(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut targets = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => i = skip_string(bytes, i, quote),
            byte if is_identifier_byte(byte) => {
                let start = i;
                while i < bytes.len() && is_identifier_byte(bytes[i]) {
                    i += 1;
                }
                if &text[start..i] != "as" {
                    continue;
                }
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let (target, mut depth) = (i, 0i32);
                while i < bytes.len() {
                    match bytes[i] {
                        quote @ (b'\'' | b'"') => {
                            i = skip_string(bytes, i, quote);
                            continue;
                        }
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' if depth > 0 => depth -= 1,
                        b')' | b']' | b'}' | b',' | b':' if depth == 0 => break,
                        byte if byte.is_ascii_whitespace() && depth == 0 => break,
                        _ => {}
                    }
                    i += 1;
                }
                targets.push(&text[target..i]);
            }
            _ => i += 1,
        }
    }
    targets
}

/// The names `stmt` binds with assignment expressions (`name := value`),
/// in brackets or not.
fn walrus_targets(stmt: &str) -> Vec<&str> {
    let bytes = stmt.as_bytes();
    let mut names = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b':' if bytes.get(i + 1) == Some(&b'=') => {
                let before = stmt[..i].trim_end();
                let start = before
                    .char_indices()
                    .rev()
                    .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
                    .map_or(0, |(at, c)| at + c.len_utf8());
                names.push(&before[start..]);
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    names
}

/// The one bare name `stmt` assigns items of, when it is a plain
/// assignment whose every target is an item of that name
/// (`name['key'] = value`, `name['a'] = name['b'] = value`) and that binds
/// nothing else: no assignment expression, no `setattr` call
/// ([`PythonConfigParser::plain_dict_item`]).
fn dict_item_base(stmt: &str) -> Option<&str> {
    if compound_header(stmt).is_some()
        || keyword_rest(stmt, "del").is_some()
        || imported_names(stmt).is_some()
        || !walrus_targets(stmt).is_empty()
        || !setattr_keys(stmt).is_empty()
    {
        return None;
    }
    let assignment = assignment(stmt);
    if assignment.augmented.is_some() {
        return None;
    }
    let mut base = None;
    for target in &assignment.targets {
        let bound = target_bindings(target);
        let [(name, _)] = bound.items[..] else {
            return None;
        };
        let bare = !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !bare || !bound.names.is_empty() || !bound.attributes.is_empty() {
            return None;
        }
        if base.is_some_and(|base| base != name) {
            return None;
        }
        base = Some(name);
    }
    base
}

/// Whether `byte` can be part of an identifier (any non-ASCII byte is taken
/// for one).
fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// What an assignment statement assigns to, as far as a key of
/// [`MUST_EVALUATE`] needs telling.
struct Assignment<'s> {
    /// The text before each top-level `=` (a chained assignment has
    /// several), or before the augmented operator; empty for a statement
    /// with neither.
    targets: Vec<&'s str>,
    /// An augmented assignment's operator (`+`, `//`, ...).
    augmented: Option<&'s str>,
    /// What is assigned: the text after the last target's `=`.
    value: &'s str,
}

/// The assignment `stmt` makes, from its top-level `=` signs: outside
/// strings and brackets, and none of `==`, `!=`, `<=`, `>=` or `:=`. An
/// `=` that a binary operator precedes (`+=`, `//=`, `>>=`, ...) makes it
/// an augmented assignment, whose one target stops before the operator.
/// The `=` of a lambda's default parameter is part of the value
/// (`f = lambda x='': x`). A `for` or `with` target, a `def`, an import
/// and a `del` are not assignments here.
fn assignment(stmt: &str) -> Assignment<'_> {
    let bytes = stmt.as_bytes();
    let mut targets = Vec::new();
    let (mut depth, mut start, mut i) = (0i32, 0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                if bytes.get(i + 1) == Some(&b'=') {
                    i += 2;
                    continue;
                }
                let prev = i.checked_sub(1).map(|j| bytes[j]);
                let doubled = prev.is_some() && i.checked_sub(2).map(|j| bytes[j]) == prev;
                let operator = match prev {
                    Some(b'<' | b'>') if doubled => 2,
                    Some(b'=' | b'!' | b'<' | b'>' | b':') => {
                        i += 1;
                        continue;
                    }
                    Some(b'*' | b'/') if doubled => 2,
                    Some(b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' | b'@') => 1,
                    _ => 0,
                };
                let target = &stmt[start..i - operator];
                if has_lambda(target) {
                    break;
                }
                targets.push(target);
                if operator > 0 {
                    return Assignment {
                        targets,
                        augmented: Some(&stmt[i - operator..i]),
                        value: stmt[i + 1..].trim(),
                    };
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    Assignment {
        value: if targets.is_empty() {
            ""
        } else {
            stmt[start..].trim()
        },
        targets,
        augmented: None,
    }
}

/// Whether `text` holds the keyword `lambda` outside strings and brackets.
fn has_lambda(text: &str) -> bool {
    let bytes = text.as_bytes();
    let (mut depth, mut i) = (0i32, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_string(bytes, i, quote);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            byte if is_identifier_byte(byte) => {
                let start = i;
                while i < bytes.len() && is_identifier_byte(bytes[i]) {
                    i += 1;
                }
                if depth == 0 && &text[start..i] == "lambda" {
                    return true;
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// The names the import statement `stmt` binds, or `None` when it is no
/// import: each name (or its `as` alias) of `from m import a, b as c`,
/// parenthesized or not (`import(a)` too), and the first component (or
/// the alias) of each module of `import a.b, d as e`. A star import binds
/// nothing this reader can name.
fn imported_names(stmt: &str) -> Option<Vec<&str>> {
    let (module, items) = import_items(stmt)?;
    let from = !module.is_empty();
    let names = items
        .split(',')
        .filter_map(|item| imported_name(item, from));
    Some(names.collect())
}

/// The module `m` of `from m import a, b` (empty for `import a, b`) and the
/// text of the items, without the parentheses around them; `None` when
/// `stmt` is no import.
fn import_items(stmt: &str) -> Option<(&str, &str)> {
    let (module, items) = match keyword_rest(stmt, "from") {
        Some(rest) => {
            // `from <module> import ...`: the module is a dotted name or dots.
            let rest = rest.trim_start();
            let module = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            let (module, items) = rest.split_at(module);
            (module, keyword_rest(items.trim_start(), "import")?)
        }
        None => ("", keyword_rest(stmt, "import")?),
    };
    let items = items.trim();
    let items = items
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(items);
    Some((module, items))
}

/// The name an item of an import binds, one of a `from` import or not.
fn imported_name(item: &str, from: bool) -> Option<&str> {
    let mut words = item.split_whitespace();
    let name = words.next()?;
    match (words.next(), words.next()) {
        (Some("as"), Some(alias)) => Some(alias),
        _ if from => Some(name),
        _ => name.split('.').next(),
    }
}

/// The index just past the Python string literal whose opening quote,
/// `quote`, is at `start`. An f-string ([`is_fstring`]) ends where
/// [`skip_literal`] ends it, past what its replacement fields nest (PEP
/// 701), so a statement's scan reads what follows it as Python does
/// (ledger "Ruling (T19b1b concern 4 ...)"). Any other literal, and an
/// f-string that scan cannot end (a text Python rejects), ends at the
/// first `quote` (three of them when three open it) that no backslash
/// escapes, as a backslash escapes the next byte even in a raw string's
/// termination: as this reader read every literal before it knew
/// f-strings.
fn skip_string(bytes: &[u8], start: usize, quote: u8) -> usize {
    if is_fstring(bytes, start) {
        if let Some(end) = skip_literal(bytes, start, quote) {
            return end;
        }
    }
    let triple = bytes.get(start + 1) == Some(&quote) && bytes.get(start + 2) == Some(&quote);
    let width = if triple { 3 } else { 1 };
    let mut i = start + width;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            byte if byte == quote
                && (!triple
                    || (bytes.get(i + 1) == Some(&quote) && bytes.get(i + 2) == Some(&quote))) =>
            {
                return i + width;
            }
            _ => i += 1,
        }
    }
    bytes.len()
}

/// The index just past the Python string literal whose opening quote,
/// `quote`, is at `start`, as CPython 3.12's tokenizer ends it (scratch
/// `t19b1/fix5/out/fstring-edges*.out`, `t19b1b/out/spec-edges.out`), or
/// `None` where the scan stops short. An f-string ([`is_fstring`]) ends at
/// its own closing quote, past its replacement fields and what they nest
/// ([`skip_field`]), `{{` and `}}` being literal braces there; any other
/// literal ends as [`skip_string`] reads it. The scan stops at what Python
/// rejects: no closing quote in `bytes`, a lone `}`, a line break in a
/// single-quoted f-string's text, a field's unmatched bracket or stray
/// backslash, the f-string's quote in a format spec, text but blanks,
/// comments and fields after a line break that ended a format spec, and
/// nesting past [`MAX_FSTRING_NESTING`].
fn skip_literal(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    skip_literal_in(bytes, start, quote, 0)
}

/// How deep [`skip_literal`] follows f-strings and format-spec fields into
/// one another before it gives up: past the 149 nested f-strings CPython
/// 3.12.2 compiles (scratch `t19b1/fix5/out/fstring-edges2.out`), and a
/// bound on the scan's recursion.
const MAX_FSTRING_NESTING: usize = 200;

/// The closing quote of an f-string being scanned, three of them when
/// `triple`.
#[derive(Clone, Copy)]
struct FStringQuote {
    quote: u8,
    triple: bool,
}

impl FStringQuote {
    /// The closing quote's width.
    fn width(self) -> usize {
        if self.triple {
            3
        } else {
            1
        }
    }

    /// Whether the closing quote starts at `i`.
    fn closes_at(self, bytes: &[u8], i: usize) -> bool {
        bytes[i] == self.quote
            && (!self.triple
                || (bytes.get(i + 1) == Some(&self.quote) && bytes.get(i + 2) == Some(&self.quote)))
    }
}

/// [`skip_literal`] for a literal nested in `level` f-strings and fields.
fn skip_literal_in(bytes: &[u8], start: usize, quote: u8, level: usize) -> Option<usize> {
    if !is_fstring(bytes, start) {
        return Some(skip_string(bytes, start, quote));
    }
    let triple = bytes.get(start + 1) == Some(&quote) && bytes.get(start + 2) == Some(&quote);
    let fstring = FStringQuote { quote, triple };
    let mut i = start + fstring.width();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = skip_escape(bytes, i),
            brace @ (b'{' | b'}') if bytes.get(i + 1) == Some(&brace) => i += 2,
            b'{' => i = skip_field(bytes, i + 1, fstring, level)?,
            b'}' => return None,
            _ if fstring.closes_at(bytes, i) => return Some(i + fstring.width()),
            b'\n' if !triple => return None,
            _ => i += 1,
        }
    }
    None
}

/// Whether the literal whose opening quote is at `quote_at` is an f-string:
/// the identifier right before the quote is its prefix when it is one, and
/// an f-string's is `f`, `fr` or `rf`, in any case. Another identifier
/// there is a word of its own, as `if` is in `x if"a"else y`.
fn is_fstring(bytes: &[u8], quote_at: usize) -> bool {
    let mut start = quote_at;
    while start > 0 && is_identifier_byte(bytes[start - 1]) {
        start -= 1;
    }
    let prefix = &bytes[start..quote_at];
    let prefixes: [&[u8]; 3] = [b"f", b"fr", b"rf"];
    prefixes.iter().any(|f| prefix.eq_ignore_ascii_case(f))
}

/// The index past the backslash at `i` in an f-string's literal text or
/// format spec, and past what it escapes: nothing before a brace, which
/// opens or closes a field all the same (`f"\{x}"`), raw or not; else the
/// byte after it, a quote among them. A named character's `\N{...}` thus
/// scans as a field, which ends where the escape does: a character's name
/// holds no quote, bracket, colon or `#`.
fn skip_escape(bytes: &[u8], i: usize) -> usize {
    match bytes.get(i + 1) {
        Some(b'{' | b'}') => i + 1,
        _ => i + 2,
    }
}

/// The index past the `}` that closes the replacement field of `fstring`
/// whose expression starts at `start`. Brackets nest in the expression,
/// and so do strings with any quote and f-strings (PEP 701); a comment
/// runs to the end of its line, and a backslash before a line break
/// continues the line. A `:` outside brackets starts the format spec
/// ([`skip_format_spec`]), and the field goes on where a line break ends
/// the spec, outside brackets with blanks, line breaks, comments and
/// fields only, as CPython 3.12's parser takes no other text there
/// (scratch `t19b1b/out/spec-tail.out`). `None` at an unmatched bracket, a
/// backslash before anything else, a comment no line break ends, or other
/// text after a line break that ended the spec.
fn skip_field(bytes: &[u8], start: usize, fstring: FStringQuote, level: usize) -> Option<usize> {
    if level >= MAX_FSTRING_NESTING {
        return None;
    }
    let mut brackets = Vec::new();
    // Whether a line break ended the format spec.
    let mut spec_broken = false;
    let mut i = start;
    while i < bytes.len() {
        if spec_broken
            && brackets.is_empty()
            && !matches!(
                bytes[i],
                b' ' | b'\t' | b'\x0c' | b'\n' | b'\\' | b'#' | b'{' | b'}'
            )
        {
            return None;
        }
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                i = skip_literal_in(bytes, i, quote, level + 1)?;
                continue;
            }
            b'#' => i += bytes[i..].iter().position(|&byte| byte == b'\n')?,
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => i += 1,
            b'\\' => return None,
            open @ (b'(' | b'[' | b'{') => brackets.push(open),
            close @ (b')' | b']' | b'}') => match (brackets.pop(), close) {
                (None, b'}') => return Some(i + 1),
                (Some(b'('), b')') | (Some(b'['), b']') | (Some(b'{'), b'}') => {}
                _ => return None,
            },
            b':' if brackets.is_empty() => {
                i = skip_format_spec(bytes, i + 1, fstring, level)?;
                spec_broken = bytes[i] == b'\n';
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The index of what ends the format spec of a replacement field of
/// `fstring`, the spec starting at `start`: the `}` that closes the field,
/// or a line break in a single-quoted f-string, after which CPython 3.12's
/// tokenizer reads the rest of the field as its expression ([`skip_field`]),
/// so blanks, comments (whose `}` closes nothing) and fields may come
/// before the `}` (scratch `t19b1/fix5/out/fstring-edges4.out`,
/// `t19b1b/out/spec-edges.out`). The spec is literal text, as the
/// f-string's own is, but for its braces: each `{` opens a field of its own
/// (`{{` too), and the first `}` ends the spec. `None` at the f-string's
/// closing quote.
fn skip_format_spec(
    bytes: &[u8],
    start: usize,
    fstring: FStringQuote,
    level: usize,
) -> Option<usize> {
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = skip_escape(bytes, i),
            b'{' => i = skip_field(bytes, i + 1, fstring, level + 1)?,
            b'}' => return Some(i),
            _ if fstring.closes_at(bytes, i) => return None,
            b'\n' if !fstring.triple => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// The names, attributes and items a target binds.
struct TargetBindings<'s> {
    /// The names it binds: the target itself, or a tuple's or list's items.
    names: Vec<&'s str>,
    /// The attributes it binds: `name` of `x.name`.
    attributes: Vec<&'s str>,
    /// The items it binds: `("x", "'key'")` of `x['key']`, the text of the
    /// object subscripted and of the subscript, trimmed.
    items: Vec<(&'s str, &'s str)>,
}

impl TargetBindings<'_> {
    /// The bindings of the keys of [`MUST_EVALUATE`] its items make
    /// ([`item_binding`]), each `definite` as the statement binds it, or
    /// unbound by a `del`.
    fn item_bindings<'b>(&self, del: bool, definite: bool) -> Vec<(&'static str, Bound<'b>)> {
        self.items
            .iter()
            .filter_map(|(base, index)| item_binding(base, index, del, definite))
            .collect()
    }

    /// Whether it binds anything but a key of [`MUST_EVALUATE`]: another
    /// name, an attribute of another name, or an item that a `str` literal
    /// naming a key does not subscript.
    fn binds_others(&self) -> bool {
        self.names
            .iter()
            .chain(&self.attributes)
            .any(|name| !MUST_EVALUATE.contains(name))
            || self
                .items
                .iter()
                .any(|(_, index)| key_named(index).is_none())
    }
}

/// What `target` binds: each name, attribute or item that ends a target,
/// outside strings and the brackets of a call or a subscript, whose content
/// is read, not bound (`x[rst_prolog]` binds an item of `x`, not the name),
/// as an annotated assignment's annotation is ([`annotation_colon`]). A
/// bracket that follows a name, a closing bracket or a string opens a call
/// or a subscript; any other opens a tuple or a list, whose items are
/// targets.
fn target_bindings(target: &str) -> TargetBindings<'_> {
    let target = &target[..annotation_colon(target).unwrap_or(target.len())];
    #[derive(Clone, Copy, PartialEq)]
    enum Prev {
        Start,
        Name,
        Close,
        Dot,
        Other,
    }
    /// What ends a target unless `.`, `(` or `[` follows it.
    enum Waiting<'s> {
        /// A name, and whether it is an attribute.
        Name(&'s str, bool),
        /// A subscript: the object's text and the subscript's.
        Item(&'s str, &'s str),
    }
    let bytes = target.as_bytes();
    let mut bound = TargetBindings {
        names: Vec::new(),
        attributes: Vec::new(),
        items: Vec::new(),
    };
    // For each open bracket, whether it is a tuple's or a list's, and where
    // it opens.
    let mut brackets: Vec<(bool, usize)> = Vec::new();
    let read = |brackets: &[(bool, usize)]| brackets.iter().any(|(display, _)| !display);
    let mut prev = Prev::Start;
    // Where the target the scan is in starts: after a tuple's or a list's
    // opening bracket, a `,` or a `*` outside calls and subscripts, or at a
    // tuple or a list once it closes.
    let mut element = 0;
    // The subscript open outside calls and subscripts, which may end a
    // target: where its `[` is, and how many brackets are open around it.
    let mut subscript: Option<(usize, usize)> = None;
    let mut waiting: Option<Waiting<'_>> = None;
    fn flush<'s>(
        waiting: &mut Option<Waiting<'s>>,
        next: Option<u8>,
        bound: &mut TargetBindings<'s>,
    ) {
        if let Some(found) = waiting.take() {
            if !matches!(next, Some(b'.' | b'(' | b'[')) {
                match found {
                    Waiting::Name(name, true) => bound.attributes.push(name),
                    Waiting::Name(name, false) => bound.names.push(name),
                    Waiting::Item(base, index) => bound.items.push((base, index)),
                }
            }
        }
    }
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        flush(&mut waiting, Some(byte), &mut bound);
        if byte == b'\'' || byte == b'"' {
            i = skip_string(bytes, i, byte);
            prev = Prev::Close;
            continue;
        }
        if is_identifier_byte(byte) {
            let start = i;
            while i < bytes.len() && is_identifier_byte(bytes[i]) {
                i += 1;
            }
            if !byte.is_ascii_digit() && !read(&brackets) {
                waiting = Some(Waiting::Name(&target[start..i], prev == Prev::Dot));
            }
            prev = Prev::Name;
            continue;
        }
        match byte {
            b'(' | b'[' | b'{' => {
                let display = !matches!(prev, Prev::Name | Prev::Close);
                if !read(&brackets) {
                    if display {
                        element = i + 1;
                    } else if byte == b'[' {
                        subscript = Some((i, brackets.len()));
                    }
                }
                brackets.push((display, i));
                prev = Prev::Other;
            }
            b')' | b']' | b'}' => {
                if let Some((display, open)) = brackets.pop() {
                    if display && !read(&brackets) {
                        element = open;
                    }
                }
                if let Some((open, depth)) = subscript {
                    if brackets.len() == depth {
                        subscript = None;
                        let (base, index) = (&target[element..open], &target[open + 1..i]);
                        waiting = Some(Waiting::Item(base.trim(), index.trim()));
                    }
                }
                prev = Prev::Close;
            }
            b',' | b'*' if !read(&brackets) => {
                element = i + 1;
                prev = Prev::Other;
            }
            b'.' => prev = Prev::Dot,
            _ => prev = Prev::Other,
        }
        i += 1;
    }
    flush(&mut waiting, None, &mut bound);
    bound
}

/// Python 3.12's decimal number literals, unsigned: `Decnumber` and
/// `Floatnumber` of `Lib/tokenize.py:74-80` (the language reference's
/// `decinteger`, `pointfloat` and `exponentfloat`). Digits that single
/// underscores may separate; an integer that starts with `0` is all zeros;
/// a float has a `.` with digits on at least one side, an exponent (`e` or
/// `E`, a sign or none, digits), or both. Any other run of these
/// characters is no number to Python: a `SyntaxError`, or an attribute of
/// a float (`5..e5`), which this reader does not model either.
static DECIMAL_LITERAL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    let digits = "[0-9](?:_?[0-9])*";
    let exponent = format!("[eE][-+]?{digits}");
    regex::Regex::new(&format!(
        "^(?:0(?:_?0)*|[1-9](?:_?[0-9])*\
         |(?:{digits}\\.(?:{digits})?|\\.{digits})(?:{exponent})?\
         |{digits}{exponent})$"
    ))
    .expect("the decimal literal pattern compiles")
});

/// [`parse_python_literal_typed`]'s value alone, for the tests that read
/// a `conf.py` literal through the reader's parser.
#[cfg(test)]
pub(crate) fn parse_python_literal(src: &str) -> std::result::Result<serde_json::Value, String> {
    parse_python_literal_typed(src).map(|(value, _)| value)
}

/// The Python literal `src` as a JSON value, with the value's Python type
/// (`type(value).__name__`): `str` or `bytes` for a string literal, `tuple`
/// or `list` for an array, and so on.
/// Supports: strings (CPython 3.12's escapes, implicit adjacent
/// concatenation, triple quotes; a `bytes` literal reads as the `str` its
/// bytes are the Latin-1 code points of), ints/floats, True/False/None,
/// lists, tuples (as arrays), dicts with string keys, arbitrary nesting,
/// trailing commas.
pub(crate) fn parse_python_literal_typed(
    src: &str,
) -> std::result::Result<(serde_json::Value, &'static str), String> {
    let mut p = PyLiteralParser::new(src);
    let literal = p.parse_literal()?;
    Ok((typed_json(&literal), p.type_name))
}

/// The Python literal `src` with the order of its dicts and its types: what
/// [`parse_python_literal_typed`] accepts, with the same error text, but
/// for three values. An int outside `i64`, a float there, is
/// [`PyLiteral::BigInt`]; a `bytes` anywhere is an error, as `PyLiteral`
/// has none; and a float literal no float holds has an error of its own.
pub(crate) fn parse_python_literal_ordered(src: &str) -> std::result::Result<PyLiteral, String> {
    let mut p = PyLiteralParser::new(src);
    match p.parse_literal() {
        Err(_) if p.non_finite => Err("a non-finite float".to_string()),
        Ok(_) if p.has_bytes => Err("a bytes literal".to_string()),
        parsed => parsed,
    }
}

/// The JSON value [`parse_python_literal_typed`] gives a literal: an int
/// outside `i64` is a float.
fn typed_json(literal: &PyLiteral) -> serde_json::Value {
    match literal {
        PyLiteral::BigInt(digits) => digits
            .parse::<f64>()
            .map_or(serde_json::Value::Null, serde_json::Value::from),
        PyLiteral::List(items) | PyLiteral::Tuple(items) => items.iter().map(typed_json).collect(),
        PyLiteral::Dict(items) => items
            .iter()
            .map(|(key, value)| (key.clone(), typed_json(value)))
            .collect(),
        _ => literal.to_json(),
    }
}

/// The keys of the dict literal `src`, in the order it writes them, each
/// once; `None` when `src` is no dict literal this reader evaluates.
fn python_dict_key_order(src: &str) -> Option<Vec<String>> {
    match PyLiteralParser::new(src).parse_literal() {
        Ok(PyLiteral::Dict(items)) => Some(items.into_iter().map(|(key, _)| key).collect()),
        _ => None,
    }
}

/// Python's truth value of a literal: false for `None`, `False`, a zero,
/// and an empty string, sequence or dict.
fn is_true(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(value) => *value,
        serde_json::Value::Number(number) => number.as_f64() != Some(0.0),
        serde_json::Value::String(text) => !text.is_empty(),
        serde_json::Value::Array(items) => !items.is_empty(),
        serde_json::Value::Object(map) => !map.is_empty(),
    }
}

struct PyLiteralParser {
    chars: Vec<char>,
    pos: usize,
    /// Whether the most recently closed sequence contained a comma — used to
    /// tell a parenthesized grouping `(x)` from a one-element tuple `(x,)`.
    saw_comma: bool,
    /// The Python type of the value parsed last: once the parse is done,
    /// the whole value's.
    type_name: &'static str,
    /// Whether the parse has read a `bytes` literal, which it gives as the
    /// `str` its bytes are the Latin-1 code points of.
    has_bytes: bool,
    /// Whether the parse failed on a float literal whose value is infinite.
    non_finite: bool,
    /// How many parentheses, brackets and braces the parse is inside of
    /// ([`MAX_LITERAL_NESTING`]).
    nesting: usize,
}

/// CPython's tokenizer reads no more than 200 nested parentheses, brackets
/// and braces (`MAXLEVEL`, `too many nested parentheses`): a deeper literal
/// is a value this reader cannot evaluate, never a recursion that
/// overflows the stack.
const MAX_LITERAL_NESTING: usize = 200;

/// What a string literal's prefix makes it.
#[derive(Clone, Copy)]
struct StringKind {
    /// `r`: a backslash escapes nothing.
    raw: bool,
    /// `b`: a `bytes` literal.
    bytes: bool,
}

/// CPython's message for a `bytes` literal holding a character that is not
/// ASCII.
const BYTES_ASCII: &str = "bytes can only contain ASCII literal characters";

impl PyLiteralParser {
    fn new(src: &str) -> Self {
        PyLiteralParser {
            chars: src.chars().collect(),
            pos: 0,
            saw_comma: false,
            type_name: "NoneType",
            has_bytes: false,
            non_finite: false,
            nesting: 0,
        }
    }

    /// Runs `parse` one bracket deeper, or fails past
    /// [`MAX_LITERAL_NESTING`].
    fn nested<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> std::result::Result<T, String>,
    ) -> std::result::Result<T, String> {
        if self.nesting >= MAX_LITERAL_NESTING {
            return Err("too many nested parentheses".to_string());
        }
        self.nesting += 1;
        let result = parse(self);
        self.nesting -= 1;
        result
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.pos += 1;
        }
    }

    /// The one value the whole source is.
    fn parse_literal(&mut self) -> std::result::Result<PyLiteral, String> {
        let value = self.parse_value()?;
        self.skip_ws();
        if self.pos < self.chars.len() {
            return Err("trailing expression".to_string());
        }
        Ok(value)
    }

    fn parse_value(&mut self) -> std::result::Result<PyLiteral, String> {
        self.skip_ws();
        if let Some(kind) = self.string_prefix() {
            let mut s = self.parse_string(kind)?;
            // Implicit adjacent string concatenation: 'a' 'b' == 'ab'
            while let Some(next) = {
                self.skip_ws();
                self.string_prefix()
            } {
                if next.bytes != kind.bytes {
                    return Err("cannot mix bytes and nonbytes literals".to_string());
                }
                s.push_str(&self.parse_string(next)?);
            }
            self.type_name = if kind.bytes { "bytes" } else { "str" };
            self.has_bytes |= kind.bytes;
            return Ok(PyLiteral::Str(s));
        }
        let value = match self.peek() {
            Some('[') => {
                let items = self.nested(|p| p.parse_sequence('[', ']'))?;
                self.type_name = "list";
                Ok(PyLiteral::List(items))
            }
            Some('(') => {
                // Python: `(x)` is grouping, `(x,)` / `(x, y)` is a tuple.
                // The type is the inner value's, or `tuple`.
                let mut items = self.nested(|p| p.parse_sequence('(', ')'))?;
                if items.len() == 1 && !self.saw_comma {
                    return Ok(items.remove(0));
                }
                self.type_name = "tuple";
                Ok(PyLiteral::Tuple(items))
            }
            Some('{') => {
                let value = self.nested(Self::parse_dict);
                self.type_name = "dict";
                value
            }
            Some(c) if c.is_ascii_digit() || c == '-' || c == '+' || c == '.' => {
                self.parse_number()
            }
            Some(_) => {
                if self.eat_keyword("True") {
                    Ok(PyLiteral::Bool(true))
                } else if self.eat_keyword("False") {
                    Ok(PyLiteral::Bool(false))
                } else if self.eat_keyword("None") {
                    Ok(PyLiteral::None)
                } else {
                    Err("unsupported expression".to_string())
                }
            }
            None => Err("empty value".to_string()),
        }?;
        if !matches!(
            value,
            PyLiteral::List(_) | PyLiteral::Tuple(_) | PyLiteral::Dict(_)
        ) {
            self.type_name = python_type_name(&typed_json(&value));
        }
        Ok(value)
    }

    fn eat_keyword(&mut self, kw: &str) -> bool {
        let end = self.pos + kw.len();
        if end <= self.chars.len() && self.chars[self.pos..end].iter().collect::<String>() == kw {
            let boundary = self
                .chars
                .get(end)
                .map(|c| !c.is_ascii_alphanumeric() && *c != '_')
                .unwrap_or(true);
            if boundary {
                self.pos = end;
                return true;
            }
        }
        false
    }

    /// A string literal starts here — with an optional Python prefix, which
    /// is consumed: what kind of literal it is. A raw literal's backslashes
    /// survive (`nitpick_ignore_regex` entries are conventionally written
    /// `r'...'`); a `b` prefix makes it a `bytes` literal. `f` prefixes are
    /// deliberately not accepted: an f-string's braces are an expression
    /// this parser cannot evaluate, so it stays an unsupported expression
    /// (skipped) rather than being taken literally.
    fn string_prefix(&mut self) -> Option<StringKind> {
        if matches!(self.peek(), Some('\'') | Some('"')) {
            return Some(StringKind {
                raw: false,
                bytes: false,
            });
        }
        for len in [2usize, 1] {
            let quote_at = self.pos + len;
            if !matches!(self.chars.get(quote_at), Some('\'') | Some('"')) {
                continue;
            }
            let prefix: String = self.chars[self.pos..quote_at]
                .iter()
                .collect::<String>()
                .to_lowercase();
            if matches!(prefix.as_str(), "r" | "u" | "b" | "rb" | "br") {
                self.pos = quote_at;
                return Some(StringKind {
                    raw: prefix.contains('r'),
                    bytes: prefix.contains('b'),
                });
            }
        }
        None
    }

    /// The string literal here, its prefix consumed ([`Self::string_prefix`]),
    /// as CPython 3.12 reads it, or why CPython rejects it or this reader
    /// cannot hold what it gives: a raw literal keeps every backslash; any
    /// other reads its escape sequences ([`Self::escape`]). A newline ends
    /// a single-quoted literal unless a backslash escapes it, and a `bytes`
    /// literal holds ASCII characters only.
    fn parse_string(&mut self, kind: StringKind) -> std::result::Result<String, String> {
        let quote = self.peek().ok_or("expected string")?;
        self.pos += 1;
        let triple = self.chars.get(self.pos) == Some(&quote)
            && self.chars.get(self.pos + 1) == Some(&quote);
        if triple {
            self.pos += 2;
        }

        let mut out = String::new();
        loop {
            let c = *self
                .chars
                .get(self.pos)
                .ok_or("unterminated string literal")?;
            if kind.bytes && !c.is_ascii() {
                return Err(BYTES_ASCII.to_string());
            }
            if c == '\\' {
                let next = *self
                    .chars
                    .get(self.pos + 1)
                    .ok_or("unterminated string literal")?;
                if kind.bytes && !next.is_ascii() {
                    return Err(BYTES_ASCII.to_string());
                }
                self.pos += 2;
                if kind.raw {
                    // A raw literal keeps both characters — but the escaped
                    // quote still does not end the string.
                    out.push('\\');
                    out.push(next);
                } else {
                    self.escape(next, kind.bytes, &mut out)?;
                }
                continue;
            }
            if c == quote {
                if triple {
                    if self.chars.get(self.pos + 1) == Some(&quote)
                        && self.chars.get(self.pos + 2) == Some(&quote)
                    {
                        self.pos += 3;
                        return Ok(out);
                    }
                } else {
                    self.pos += 1;
                    return Ok(out);
                }
            }
            if !triple && matches!(c, '\n' | '\r') {
                return Err("unterminated string literal".to_string());
            }
            out.push(c);
            self.pos += 1;
        }
    }

    /// The escape sequence a backslash and `next` start, the parser past
    /// `next`, as CPython 3.12 reads it in a `str` literal (`bytes`
    /// false) or a `bytes` one, onto `out` — a `bytes` value's bytes as
    /// the Latin-1 code points they are:
    /// - a backslash before a line break removes both;
    /// - `\\`, `\'`, `\"`, `\a`, `\b`, `\f`, `\n`, `\r`, `\t`, `\v`;
    /// - one to three octal digits: the code point they give, up to 0o777
    ///   in a `str` (CPython 3.12 warns above 0o377), that modulo 256 in a
    ///   `bytes`;
    /// - `\x` and exactly two hex digits;
    /// - in a `str`, `\u` and four, `\U` and eight hex digits; a lone
    ///   surrogate, which a Rust `String` cannot hold, and `\N{...}`, whose
    ///   names this crate has no table of, fail the literal;
    /// - any other keeps the backslash (CPython 3.12 warns).
    ///
    /// A short `\x`, `\u` or `\U`, and a `\U` past U+10FFFF, are CPython's
    /// `SyntaxError`s: they fail the literal with its message.
    fn escape(
        &mut self,
        next: char,
        bytes: bool,
        out: &mut String,
    ) -> std::result::Result<(), String> {
        let simple = match next {
            '\n' => return Ok(()),
            '\r' => {
                // CPython reads a source's `\r\n` as one line break.
                if self.peek() == Some('\n') {
                    self.pos += 1;
                }
                return Ok(());
            }
            '\\' | '\'' | '"' => Some(next),
            'a' => Some('\x07'),
            'b' => Some('\x08'),
            'f' => Some('\x0c'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            'v' => Some('\x0b'),
            _ => None,
        };
        if let Some(c) = simple {
            out.push(c);
            return Ok(());
        }
        let code = match next {
            '0'..='7' => {
                let mut value = next.to_digit(8).expect("an octal digit");
                for _ in 0..2 {
                    match self.peek().and_then(|c| c.to_digit(8)) {
                        Some(digit) => {
                            value = value * 8 + digit;
                            self.pos += 1;
                        }
                        None => break,
                    }
                }
                if bytes {
                    value % 256
                } else {
                    value
                }
            }
            'x' => self.hex_digits(2, "truncated \\xXX escape")?,
            'u' if !bytes => self.hex_digits(4, "truncated \\uXXXX escape")?,
            'U' if !bytes => {
                let value = self.hex_digits(8, "truncated \\UXXXXXXXX escape")?;
                if value > 0x10FFFF {
                    return Err("illegal Unicode character".to_string());
                }
                value
            }
            'N' if !bytes => return Err("a \\N{...} escape".to_string()),
            _ => {
                out.push('\\');
                out.push(next);
                return Ok(());
            }
        };
        out.push(char::from_u32(code).ok_or("a lone surrogate")?);
        Ok(())
    }

    /// The value of the `count` hex digits here, the parser past them, or
    /// `error` when fewer follow.
    fn hex_digits(&mut self, count: usize, error: &str) -> std::result::Result<u32, String> {
        let mut value = 0;
        for _ in 0..count {
            let digit = self
                .peek()
                .and_then(|c| c.to_digit(16))
                .ok_or_else(|| error.to_string())?;
            value = value * 16 + digit;
            self.pos += 1;
        }
        Ok(value)
    }

    /// A number: an optional sign, then the run of characters a decimal
    /// literal is made of (a sign among them only right after the
    /// exponent's `e` or `E`), which must be one Python 3.12 compiles
    /// ([`DECIMAL_LITERAL`]). The other bases and the imaginary literals end
    /// the run at their letter, and a sign spelled apart from the literal or
    /// twice ends it before the digits, so each of those stays an
    /// unsupported value.
    fn parse_number(&mut self) -> std::result::Result<PyLiteral, String> {
        let start = self.pos;
        if matches!(self.peek(), Some('-') | Some('+')) {
            self.pos += 1;
        }
        let literal = self.pos;
        while let Some(c) = self.peek() {
            let exponent_sign = matches!(c, '-' | '+')
                && self.pos > literal
                && matches!(self.chars[self.pos - 1], 'e' | 'E');
            if !(c.is_ascii_digit() || matches!(c, '.' | '_' | 'e' | 'E') || exponent_sign) {
                break;
            }
            self.pos += 1;
        }
        let run: String = self.chars[literal..self.pos].iter().collect();
        if !DECIMAL_LITERAL.is_match(&run) {
            let written: String = self.chars[start..self.pos].iter().collect();
            return Err(format!("invalid number '{written}'"));
        }
        let text: String = self.chars[start..self.pos]
            .iter()
            .filter(|c| **c != '_')
            .collect();
        if let Ok(i) = text.parse::<i64>() {
            return Ok(PyLiteral::Int(i));
        }
        let is_float = text.contains(['.', 'e', 'E']);
        if let Some(f) = text.parse::<f64>().ok().filter(|f| f.is_finite()) {
            return Ok(match is_float {
                true => PyLiteral::Float(f),
                false => PyLiteral::BigInt(text.trim_start_matches('+').to_string()),
            });
        }
        self.non_finite = is_float;
        Err(format!("invalid number '{text}'"))
    }

    fn parse_sequence(
        &mut self,
        open: char,
        close: char,
    ) -> std::result::Result<Vec<PyLiteral>, String> {
        debug_assert_eq!(self.peek(), Some(open));
        self.pos += 1;
        self.saw_comma = false;
        let mut items = Vec::new();
        let mut saw_comma = false;
        loop {
            self.skip_ws();
            if self.peek() == Some(close) {
                self.pos += 1;
                self.saw_comma = saw_comma;
                return Ok(items);
            }
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    saw_comma = true;
                    self.pos += 1;
                }
                Some(c) if c == close => {}
                _ => return Err(format!("expected ',' or '{close}'")),
            }
        }
    }

    fn parse_dict(&mut self) -> std::result::Result<PyLiteral, String> {
        debug_assert_eq!(self.peek(), Some('{'));
        self.pos += 1;
        // Python keeps a repeated key where it first stood, with the last
        // value; the places by key, so that one is found without a scan.
        let mut items: Vec<(String, PyLiteral)> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        loop {
            self.skip_ws();
            if self.peek() == Some('}') {
                self.pos += 1;
                return Ok(PyLiteral::Dict(items));
            }
            let key = match self.parse_value()? {
                PyLiteral::Str(s) => s,
                other => return Err(format!("non-string dict key {}", typed_json(&other))),
            };
            self.skip_ws();
            if self.peek() != Some(':') {
                return Err("expected ':' in dict".to_string());
            }
            self.pos += 1;
            let value = self.parse_value()?;
            match places.get(&key) {
                Some(&place) => items[place].1 = value,
                None => {
                    places.insert(key.clone(), items.len());
                    items.push((key, value));
                }
            }
            self.skip_ws();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some('}') => {}
                _ => return Err("expected ',' or '}'".to_string()),
            }
        }
    }
}

impl Default for ConfPyConfig {
    fn default() -> Self {
        Self {
            project: None,
            version: None,
            release: None,
            today: None,
            today_fmt: None,
            copyright: None,
            author: None,
            extensions: Vec::new(),
            templates_path: vec!["_templates".to_string()],
            exclude_patterns: Vec::new(),
            include_patterns: vec!["**".to_string()], // Sphinx default
            source_suffix: None,
            root_doc: Some("index".to_string()),
            language: None,
            locale_dirs: vec!["locales".to_string()],
            gettext_compact: Some(true),
            html_theme: Some("alabaster".to_string()),
            html_theme_options: HashMap::new(),
            html_title: None,
            html_short_title: None,
            html_logo: None,
            html_favicon: None,
            html_css_files: Vec::new(),
            html_js_files: Vec::new(),
            html_static_path: vec!["_static".to_string()],
            html_extra_path: Vec::new(),
            html_use_index: Some(true),
            html_split_index: Some(false),
            html_copy_source: Some(true),
            html_show_sourcelink: Some(true),
            html_sourcelink_suffix: Some(".txt".to_string()),
            html_use_opensearch: None,
            html_file_suffix: Some(".html".to_string()),
            html_link_suffix: Some(".html".to_string()),
            html_show_copyright: Some(true),
            html_show_sphinx: Some(true),
            html_context: HashMap::new(),
            html_output_encoding: Some("utf-8".to_string()),
            html_compact_lists: Some(true),
            html_secnumber_suffix: Some(". ".to_string()),
            html_search_language: None,
            html_search_options: HashMap::new(),
            html_search_scorer: None,
            html_scaled_image_link: Some(true),
            html_baseurl: None,
            html_codeblock_linenos_style: Some("table".to_string()),
            html_math_renderer: Some("mathjax".to_string()),
            html_math_renderer_options: HashMap::new(),
            latex_engine: Some("pdflatex".to_string()),
            latex_documents: Vec::new(),
            latex_logo: None,
            latex_appendices: Vec::new(),
            latex_domain_indices: Some(true),
            latex_show_pagerefs: Some(false),
            latex_show_urls: Some("no".to_string()),
            latex_use_latex_multicolumn: Some(false),
            latex_use_xindy: Some(false),
            latex_toplevel_sectioning: None,
            latex_docclass: HashMap::new(),
            latex_additional_files: Vec::new(),
            latex_elements: HashMap::new(),
            epub_title: None,
            epub_author: None,
            epub_language: None,
            epub_publisher: None,
            epub_copyright: None,
            epub_identifier: None,
            epub_scheme: None,
            epub_uid: None,
            epub_cover: None,
            epub_css_files: Vec::new(),
            epub_pre_files: Vec::new(),
            epub_post_files: Vec::new(),
            epub_exclude_files: Vec::new(),
            epub_tocdepth: Some(3),
            epub_tocdup: Some(true),
            epub_tocscope: Some("default".to_string()),
            epub_fix_images: Some(false),
            epub_max_image_width: Some(0),
            epub_show_urls: Some("inline".to_string()),
            epub_use_index: Some(true),
            epub_description: None,
            epub_contributor: None,
            epub_writing_mode: Some("horizontal".to_string()),
            extension_configs: HashMap::new(),
            needs_sphinx: None,
            needs_extensions: HashMap::new(),
            manpages_url: None,
            nitpicky: Some(false),
            nitpick_ignore: Vec::new(),
            nitpick_ignore_regex: Vec::new(),
            numfig: Some(false),
            numfig_format: HashMap::new(),
            numfig_secnum_depth: Some(1),
            math_number_all: Some(false),
            math_eqref_format: None,
            math_numfig: Some(true),
            tls_verify: Some(true),
            tls_cacerts: None,
            user_agent: None,
            suppress_warnings: Vec::new(),
            show_warning_types: None,
            keep_warnings: None,
            trim_doctest_flags: None,
            smartquotes: None,
            smartquotes_action: None,
            smartquotes_excludes: None,
            primary_domain: None,
            highlight_language: None,
            default_role: None,
            math_numsep: None,
            rst_prolog: None,
            rst_epilog: None,
            unevaluable: Vec::new(),
            config_crashes: Vec::new(),
            discovery_types: BTreeMap::new(),
            decoration_crashes: Vec::new(),
            // `None` = "conf.py said nothing", which leaves
            // `BuildConfig::default()`'s sphinx defaults untouched.
            maximum_signature_line_length: None,
            python_maximum_signature_line_length: None,
            python_trailing_comma_in_multi_line_signatures: None,
            python_display_short_literal_types: None,
            python_use_unqualified_type_names: None,
            toc_object_entries: None,
            toc_object_entries_show_parents: None,
            source_encoding: None,
            add_function_parentheses: None,
            add_module_names: None,
            strip_signature_backslash: None,
            modindex_common_prefix: Vec::new(),
            intersphinx_mapping: serde_json::Value::Null,
            intersphinx_disabled_reftypes: None,
            intersphinx_resolve_self: None,
            intersphinx_cache_limit: None,
            intersphinx_timeout: None,
            gettext_uuid: Some(false),
            gettext_location: Some(true),
            gettext_auto_build: Some(true),
            gettext_additional_targets: Vec::new(),
            custom_configs: HashMap::new(),
            raw_values: BTreeMap::new(),
            raw_literals: BTreeMap::new(),
            raw_types: BTreeMap::new(),
        }
    }
}

impl ConfPyConfig {
    /// Convert conf.py configuration to BuildConfig.
    ///
    /// Nothing fails here today: the one `ConfigError` Sphinx raises at
    /// `config-inited`, `intersphinx_mapping` validation
    /// (`ext/intersphinx/_load.py:131-136`), runs once the `-D` overrides
    /// are in ([`BuildConfig::init_intersphinx_mapping`]), and only with
    /// the extension loaded.
    pub fn to_build_config(&self) -> Result<BuildConfig> {
        let mut config = BuildConfig::default();

        // Map basic project information
        if let Some(project) = &self.project {
            config.project = project.clone();
        }
        if let Some(version) = &self.version {
            config.version = Some(version.clone());
        }
        if let Some(release) = &self.release {
            config.release = Some(release.clone());
        }
        if let Some(today) = &self.today {
            config.today = today.clone();
        }
        config.today_fmt = self.today_fmt.clone();
        if let Some(copyright) = &self.copyright {
            config.copyright = Some(copyright.clone());
        }
        if let Some(language) = &self.language {
            config.language = Some(language.clone());
        }
        if let Some(root_doc) = &self.root_doc {
            config.root_doc = Some(root_doc.clone());
        }

        // Map extensions
        config.extensions = self.extensions.clone();

        // Map template paths
        config.template_dirs = self.templates_path.iter().map(PathBuf::from).collect();

        // Map static paths
        config.static_dirs = self.html_static_path.iter().map(PathBuf::from).collect();
        config.html_static_path = self.html_static_path.iter().map(PathBuf::from).collect();
        config.html_extra_path = self.html_extra_path.iter().map(PathBuf::from).collect();

        // Map HTML configuration
        if let Some(html_theme) = &self.html_theme {
            config.output.html_theme = html_theme.clone();
            config.theme.name = html_theme.clone();
        }
        if let Some(html_title) = &self.html_title {
            config.html_title = Some(html_title.clone());
        }
        if let Some(html_short_title) = &self.html_short_title {
            config.html_short_title = Some(html_short_title.clone());
        }
        if let Some(html_logo) = &self.html_logo {
            config.html_logo = Some(html_logo.clone());
        }
        if let Some(html_favicon) = &self.html_favicon {
            config.html_favicon = Some(html_favicon.clone());
        }
        config.html_css_files = self.html_css_files.clone();
        config.html_js_files = self.html_js_files.clone();
        if let Some(html_show_copyright) = self.html_show_copyright {
            config.html_show_copyright = Some(html_show_copyright);
        }
        if let Some(html_show_sphinx) = self.html_show_sphinx {
            config.html_show_sphinx = Some(html_show_sphinx);
        }
        if let Some(html_copy_source) = self.html_copy_source {
            config.html_copy_source = Some(html_copy_source);
        }
        if let Some(html_show_sourcelink) = self.html_show_sourcelink {
            config.html_show_sourcelink = Some(html_show_sourcelink);
        }
        if let Some(html_sourcelink_suffix) = &self.html_sourcelink_suffix {
            config.html_sourcelink_suffix = Some(html_sourcelink_suffix.clone());
        }
        if let Some(html_use_index) = self.html_use_index {
            config.html_use_index = Some(html_use_index);
        }
        if let Some(html_use_opensearch) = &self.html_use_opensearch {
            config.html_use_opensearch = Some(!html_use_opensearch.is_empty());
        }
        if let Some(html_last_updated_fmt) = &self.html_context.get("last_updated") {
            if let Some(fmt_str) = html_last_updated_fmt.as_str() {
                config.html_last_updated_fmt = Some(fmt_str.to_string());
            }
        }

        // Map templates path
        config.templates_path = self.templates_path.iter().map(PathBuf::from).collect();

        // Map file patterns (Sphinx compatibility). `include_patterns`
        // defaults to `['**']` only when conf.py leaves it unset: a list it
        // assigns is taken as it is, and an empty one matches no file
        // (`get_matching_files`), so Sphinx discovers no document.
        config.include_patterns = match self.raw_values.get("include_patterns") {
            Some(serde_json::Value::Array(_)) => self.include_patterns.clone(),
            _ if self.include_patterns.is_empty() => vec!["**".to_string()],
            _ => self.include_patterns.clone(),
        };
        config.exclude_patterns = self.exclude_patterns.clone();

        config.nitpicky = self.nitpicky.unwrap_or(false);
        config.nitpick_ignore = self.nitpick_ignore.clone();
        config.nitpick_ignore_regex = self.nitpick_ignore_regex.clone();
        config.html_context = self
            .html_context
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();

        // Numbering (`numfig` family). `numfig_format` MERGES over the
        // defaults `BuildConfig::default()` seeded — sphinx applies the
        // user dict on top of its own at `config-inited` prio 800
        // (`config.py:682-693`), so a conf.py naming only `figure` keeps
        // `section`/`table`/`code-block`.
        config.numfig = self.numfig.unwrap_or(false);
        for (figtype, format) in &self.numfig_format {
            config.numfig_format.insert(figtype.clone(), format.clone());
        }
        if let Some(depth) = self.numfig_secnum_depth {
            config.numfig_secnum_depth = depth.max(0) as u32;
        }

        // Object-signature / py-domain family: every key that `conf.py`
        // actually named overrides the sphinx default, and nothing else does.
        // The two `Option<i64>` keys assign straight through, because for
        // them "unset" and "set to None" are the same thing in sphinx too.
        config.maximum_signature_line_length = self.maximum_signature_line_length;
        config.python_maximum_signature_line_length = self.python_maximum_signature_line_length;
        if let Some(source_encoding) = &self.source_encoding {
            config.source_encoding = source_encoding.clone();
        }
        match &self.source_suffix {
            Some(Ok(source_suffix)) => config.source_suffix = source_suffix.clone(),
            Some(Err(error)) => config.source_suffix_error = Some(error.clone()),
            None => {}
        }
        if let Some(trailing_comma) = self.python_trailing_comma_in_multi_line_signatures {
            config.python_trailing_comma_in_multi_line_signatures = trailing_comma;
        }
        if let Some(short_literals) = self.python_display_short_literal_types {
            config.python_display_short_literal_types = short_literals;
        }
        if let Some(unqualified) = self.python_use_unqualified_type_names {
            config.python_use_unqualified_type_names = unqualified;
        }
        if let Some(toc_object_entries) = self.toc_object_entries {
            config.toc_object_entries = toc_object_entries;
        }
        if let Some(show_parents) = &self.toc_object_entries_show_parents {
            // Carried through even when it is outside the ENUM: sphinx only
            // warns (`BuildConfig::validate`).
            config.toc_object_entries_show_parents = show_parents.clone();
        }
        if let Some(add_parens) = self.add_function_parentheses {
            config.add_function_parentheses = add_parens;
        }
        if let Some(add_module_names) = self.add_module_names {
            config.add_module_names = add_module_names;
        }
        if let Some(strip_backslash) = self.strip_signature_backslash {
            config.strip_signature_backslash = strip_backslash;
        }
        config.modindex_common_prefix = self.modindex_common_prefix.clone();

        // The intersphinx family + the shared HTTP configuration group.
        // `intersphinx_mapping` itself is the extension's to validate, at
        // `config-inited` ([`BuildConfig::init_intersphinx_mapping`]), from
        // the value `conf_values` keeps.
        if let Some(disabled) = &self.intersphinx_disabled_reftypes {
            config.intersphinx_disabled_reftypes = disabled.clone();
        }
        if let Some(resolve_self) = &self.intersphinx_resolve_self {
            config.intersphinx_resolve_self = resolve_self.clone();
        }
        if let Some(limit) = self.intersphinx_cache_limit {
            config.intersphinx_cache_limit = limit;
        }
        config.intersphinx_timeout = self.intersphinx_timeout;
        if let Some(tls_verify) = self.tls_verify {
            config.tls_verify = tls_verify;
        }
        config.tls_cacerts = self.tls_cacerts.clone();
        config.user_agent = self.user_agent.clone();

        config.suppress_warnings = self.suppress_warnings.clone();
        if let Some(show_warning_types) = self.show_warning_types {
            config.show_warning_types = show_warning_types;
        }
        if let Some(primary_domain) = &self.primary_domain {
            config.primary_domain = primary_domain.clone();
        }
        if let Some(highlight_language) = &self.highlight_language {
            config.highlight_language = highlight_language.clone();
        }
        if let Some(default_role) = &self.default_role {
            config.default_role = default_role.clone();
        }
        if self.manpages_url.is_some() {
            config.manpages_url = self.manpages_url.clone();
        }
        config.rst_prolog = self.rst_prolog.clone();
        config.rst_epilog = self.rst_epilog.clone();
        config.unevaluable = self.unevaluable.clone();
        config.config_crashes = self.config_crashes.clone();
        config.discovery_types = self.discovery_types.clone();
        config.decoration_crashes = self.decoration_crashes.clone();
        if let Some(math_number_all) = self.math_number_all {
            config.math_number_all = math_number_all;
        }
        if self.math_eqref_format.is_some() {
            config.math_eqref_format = self.math_eqref_format.clone();
        }
        if let Some(math_numfig) = self.math_numfig {
            config.math_numfig = math_numfig;
        }
        if let Some(math_numsep) = &self.math_numsep {
            config.math_numsep = math_numsep.clone();
        }
        if let Some(keep_warnings) = self.keep_warnings {
            config.keep_warnings = keep_warnings;
        }
        if let Some(trim_doctest_flags) = self.trim_doctest_flags {
            config.trim_doctest_flags = trim_doctest_flags;
        }
        if let Some(smartquotes) = self.smartquotes {
            config.smartquotes = smartquotes;
        }
        if let Some(action) = &self.smartquotes_action {
            config.smartquotes_action = action.clone();
        }
        if let Some(excludes) = &self.smartquotes_excludes {
            config.smartquotes_excludes = excludes.clone();
        }

        config.conf_types = self.raw_types.clone();
        config.conf_values = self.raw_values.clone();
        for (name, literal) in &self.raw_literals {
            if let Some(key) = config.literal_key(name) {
                config.conf_values.insert(name.clone(), literal.to_json());
                config
                    .conf_literals
                    .insert(key.to_string(), literal.clone());
            }
        }
        // The `.buildinfo` hash reads the typed field, which so holds an
        // int outside `i64` as `conf_values` does.
        if let Some(PyLiteral::Dict(items)) = config.conf_literals.get("html_context") {
            config.html_context = items
                .iter()
                .map(|(key, value)| (key.clone(), value.to_json()))
                .collect();
        }

        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        assert_in_step,
        test_literals::{big, d, i, l, s, t},
    };

    fn parse(content: &str) -> PythonConfigParser {
        let mut parser = PythonConfigParser::new().unwrap();
        parser.parse_statements(content).unwrap();
        parser
    }

    /// The name and the type of each record of the type check, after the
    /// handlers Sphinx runs before it.
    fn mistyped(config: &ConfPyConfig) -> Vec<(String, String)> {
        let mut config = config.to_build_config().unwrap();
        let dir = Path::new("no-such-directory");
        config.html_config_inited(dir, dir);
        let records = config.check_confval_types().records;
        let named = |record: &String| {
            let words: Vec<&str> = record.split(['`', '\'']).collect();
            (words[1].to_string(), words[3].to_string())
        };
        records.iter().map(named).collect()
    }

    /// Sphinx turns `language = None` into `'en'`, with a record: the null
    /// it was stays in `conf_values`.
    #[test]
    fn language_none_is_english() {
        let conf = parse("language = None\n").extract_configuration().unwrap();
        let config = conf.to_build_config().unwrap();
        assert_eq!(config.conf_values["language"], serde_json::Value::Null);
        assert_eq!(config.language.as_deref(), Some("en"));
    }

    #[test]
    fn multiline_list_parses() {
        let p = parse("extensions = [\n    'sphinx.ext.autodoc',\n    'sphinx.ext.viewcode',\n]\n");
        let v = p.conf_namespace.get("extensions").expect("extensions set");
        let items: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i.as_str().unwrap())
            .collect();
        assert_eq!(items, vec!["sphinx.ext.autodoc", "sphinx.ext.viewcode"]);
        assert!(p.warnings().is_empty(), "warnings: {:?}", p.warnings());
    }

    #[test]
    fn multiline_dict_parses() {
        let p = parse(
            "html_theme_options = {\n    'collapse_navigation': False,\n    'navigation_depth': 4,\n}\n",
        );
        let v = p
            .conf_namespace
            .get("html_theme_options")
            .expect("dict set");
        let obj = v.as_object().unwrap();
        assert_eq!(
            obj.get("collapse_navigation"),
            Some(&serde_json::Value::Bool(false))
        );
        assert_eq!(
            obj.get("navigation_depth").and_then(|n| n.as_i64()),
            Some(4)
        );
    }

    #[test]
    fn adjacent_string_concat_parses() {
        let p = parse("copyright = ('2024, ' 'Team')\n");
        assert_eq!(
            p.conf_namespace.get("copyright").and_then(|v| v.as_str()),
            Some("2024, Team")
        );
    }

    #[test]
    fn triple_quoted_string_parses() {
        let p = parse("project = \"\"\"Multi\nLine\"\"\"\n");
        assert_eq!(
            p.conf_namespace.get("project").and_then(|v| v.as_str()),
            Some("Multi\nLine")
        );
    }

    #[test]
    fn trailing_comment_stripped() {
        let p = parse("version = '1.0'  # the version\n");
        assert_eq!(
            p.conf_namespace.get("version").and_then(|v| v.as_str()),
            Some("1.0")
        );
    }

    /// The notices of a table that spells each dropped construct whole: as
    /// printed, one of several lines is its first line and ` …`.
    fn one_line_each(notices: &[(usize, &str)]) -> Vec<(usize, String)> {
        let one_line = |text: &str| match text.split_once('\n') {
            Some((first, _)) => format!("{} …", first.trim_end()),
            None => text.to_string(),
        };
        (notices.iter())
            .map(|(line, text)| (*line, one_line(text)))
            .collect()
    }

    /// A dropped construct is named by its first line, and a string on its
    /// own, which does nothing, not at all.
    #[test]
    fn a_dropped_construct_is_named_on_one_line() {
        let long = "x".repeat(70);
        let content = format!(
            "\"\"\"The docstring.\n\nMore of it.\n\"\"\"\n\
             r'raw' 'joined'\n\
             b'bytes'\n\
             latex_documents = [\n    (root_doc, 'a.tex'),\n]\n\
             app.connect(\n    'x',\n)\n\
             f({long}\n)\n\
             def f():\n    '''Its\n    docstring.'''\n\
             f'{{x}}'\n"
        );
        let p = parse(&content);
        let got: Vec<&str> = (p.warnings().iter())
            .map(|warning| warning.message.as_str())
            .collect();
        assert_eq!(
            got,
            [
                "unsupported value for 'latex_documents' dropped (unsupported expression): [ …",
                "unsupported statement dropped: app.connect( …",
                &format!("unsupported statement dropped: f({}…", &long[..58]),
                "unsupported statement dropped: def f():",
                "unsupported statement dropped: f'{x}'",
            ]
        );
    }

    #[test]
    fn unsupported_value_warns_and_drops() {
        let p = parse("project = os.environ['P']\n");
        assert!(!p.conf_namespace.contains_key("project"));
        assert_eq!(p.warnings().len(), 1);
        assert_eq!(p.warnings()[0].line, 1);
        assert!(
            p.warnings()[0].message.contains("project"),
            "warning names the variable: {}",
            p.warnings()[0].message
        );
    }

    #[test]
    fn unsupported_statement_warns_but_imports_do_not() {
        let p = parse("import os\nfrom pathlib import Path\nsys.path.insert(0, 'x')\n");
        assert_eq!(p.warnings().len(), 1, "warnings: {:?}", p.warnings());
        assert_eq!(p.warnings()[0].line, 3);
    }

    /// Each row's warnings: the line, the key, the text. Sphinx 9.1.0 reads
    /// what the import binds (`final/fix-config/p2_3.before.out`).
    #[test]
    fn an_import_of_an_html_value_is_warned_about_by_name() {
        const RELEASE: (usize, Option<&str>, &str) = (
            1,
            Some("release"),
            "unsupported value for 'release' dropped (an import): from pkg import __version__ as \
             release",
        );
        for (content, expected) in [
            ("from pkg import __version__ as release\n", &[RELEASE][..]),
            (
                "import version\n",
                &[(
                    1,
                    Some("version"),
                    "unsupported value for 'version' dropped (an import): import version",
                )],
            ),
            (
                "from x import html_title\n",
                &[(
                    1,
                    Some("html_title"),
                    "unsupported value for 'html_title' dropped (an import): from x import \
                     html_title",
                )],
            ),
            // The import binds the prolog too, which has an error of its own.
            (
                "from x import rst_prolog, html_title\n",
                &[(
                    1,
                    Some("html_title"),
                    "unsupported value for 'html_title' dropped (an import): from x import \
                     rst_prolog, html_title",
                )],
            ),
            (
                "def f():\n    global release\n    from x import release\n",
                &[
                    (1, None, "unsupported statement dropped: def f():"),
                    (2, None, "unsupported statement dropped: global release"),
                    (
                        3,
                        Some("release"),
                        "unsupported value for 'release' dropped (an import): from x import \
                         release",
                    ),
                ],
            ),
            // None binds the module's name of such a value.
            ("import os\nfrom version import release as r\n", &[]),
            ("from pkg import *\n", &[]),
            (
                "def f():\n    from x import release\n",
                &[(1, None, "unsupported statement dropped: def f():")],
            ),
        ] {
            let p = parse(content);
            let warnings: Vec<_> = p
                .warnings()
                .iter()
                .map(|w| (w.line, w.key.as_deref(), w.message.as_str()))
                .collect();
            assert_eq!(warnings, expected, "{content}");
            // What is warned about is not known to `watch` either.
            for (_, key, _) in warnings {
                if let Some(key) = key {
                    assert_eq!(p.setting(key), Setting::Unknown, "{content}");
                }
            }
        }
    }

    /// A chained assignment gives every target the value, as in Python.
    #[test]
    fn a_chained_assignment_binds_every_name() {
        use serde_json::json;
        for (content, names, value) in [
            (
                "release = version = '1.0'\n",
                &["release", "version"][..],
                json!("1.0"),
            ),
            (
                "release = version = project = 'a=b'\n",
                &["release", "version", "project"],
                json!("a=b"),
            ),
            (
                "a = html_context = {'b': 1, 'a': 2}\n",
                &["a", "html_context"],
                json!({"b": 1, "a": 2}),
            ),
            ("if x:\n    a = b = 1\n", &["a", "b"], json!(1)),
            ("def f():\n    global a\n    a = b = 1\n", &["a"], json!(1)),
        ] {
            let p = parse(content);
            assert_eq!(p.conf_namespace.len(), names.len(), "{content}");
            for name in names {
                assert_eq!(p.conf_namespace[*name], value, "{content}{name}");
            }
        }
        let p = parse("release = version = '1.0'\n");
        assert!(p.warnings().is_empty(), "{:?}", p.warnings());
        assert_eq!(p.setting("release"), Setting::Known);
        assert_eq!(p.setting("version"), Setting::Known);
        assert_eq!(
            p.ordered_literals.keys().collect::<Vec<_>>(),
            ["release", "version"]
        );
    }

    /// A chained assignment this reader cannot evaluate, for its value or
    /// for a target that is no name, is warned about once for each name, and
    /// once more, without a key, for the names in such a target: Sphinx gives
    /// `release = major, version = '12'` the version `2`.
    #[test]
    fn an_unevaluated_chained_assignment_is_warned_about_for_each_name() {
        for (content, keys) in [
            (
                "release = version = f()\n",
                &[Some("release"), Some("version")][..],
            ),
            ("a = b = c = f()\n", &[Some("a"), Some("b"), Some("c")]),
            ("x.y = release = '1'\n", &[None, Some("release")]),
            ("release = x.y = '1'\n", &[None, Some("release")]),
            (
                "release = major, version = '12'\n",
                &[None, Some("release")],
            ),
            (
                "release = [major, version] = '12'\n",
                &[None, Some("release")],
            ),
            ("release = (version) = '1'\n", &[None, Some("release")]),
            (
                "a, b = release = version = '12'\n",
                &[None, Some("release"), Some("version")],
            ),
            ("a, b = c, d = '12'\n", &[None]),
            // The prolog's own error; the statement's text names the other.
            ("rst_prolog = release = '1'\n", &[None]),
            ("if x: release = version = '1'\n", &[None]),
            ("def f(): release = version = '1'\n", &[None]),
            // One target.
            ("x = 1 == 1\n", &[Some("x")]),
            ("x = lambda a=1: a\n", &[Some("x")]),
        ] {
            let p = parse(content);
            let warned: Vec<_> = p.warnings().iter().map(|w| w.key.as_deref()).collect();
            assert_eq!(warned, keys, "{content}: {:?}", p.warnings());
            assert!(!p.conf_namespace.contains_key("release"), "{content}");
        }
        let content = "release = major, version = '12'\n";
        assert_eq!(
            parse(content).warnings()[0].message,
            "unsupported statement dropped: release = major, version = '12'"
        );
    }

    /// A local variable or a class attribute is no value of the module's: its
    /// warning has no key.
    #[test]
    fn an_unevaluated_local_variable_has_no_key() {
        for (content, key) in [
            ("def setup(app):\n    release = app.config.release\n", None),
            ("class A:\n    version = f()\n", None),
            ("def f():\n    a = release = f()\n", None),
            (
                "def f():\n    global release\n    release = f()\n",
                Some("release"),
            ),
            ("if x:\n    release = f()\n", Some("release")),
        ] {
            let p = parse(content);
            let last = p.warnings().last().unwrap();
            assert!(
                last.message.starts_with("unsupported value for '"),
                "{content}: {last:?}"
            );
            assert_eq!(last.key.as_deref(), key, "{content}");
        }
    }

    /// An `=` in a literal is no second target and no walrus's.
    #[test]
    fn a_literal_with_an_equals_sign_is_known() {
        for (content, key, setting) in [
            ("project = 'a=b'\n", "project", Setting::Known),
            (
                "epub_css_files = [('a=b.css',)]\n",
                "epub_css_files",
                Setting::Known,
            ),
            ("x = 'release=1'\n", "release", Setting::Unset),
            ("project = (release := 'a')\n", "project", Setting::Unknown),
            ("project = (release := 'a')\n", "release", Setting::Unknown),
            // Its items may change through the other name.
            (
                "x = epub_css_files = [1]\n",
                "epub_css_files",
                Setting::Unknown,
            ),
            (
                "x = epub_css_files = ()\n",
                "epub_css_files",
                Setting::Known,
            ),
        ] {
            assert_eq!(parse(content).setting(key), setting, "{content}");
        }
    }

    #[test]
    fn nested_structures_parse() {
        let p = parse(
            "intersphinx_mapping = {\n    'python': ('https://docs.python.org/3', None),\n}\n",
        );
        let v = p.conf_namespace.get("intersphinx_mapping").unwrap();
        let python = v
            .as_object()
            .unwrap()
            .get("python")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(python[0].as_str(), Some("https://docs.python.org/3"));
        assert!(python[1].is_null());
    }

    /// A number literal read as Python 3.12.2 compiles `x = <text>`: the
    /// type and `str()` of the value, with no warning, or `None` where
    /// Python raises `SyntaxError` (`invalid decimal literal`, `invalid
    /// syntax`, or `leading zeros in decimal integer literals are not
    /// permitted`) and this reader drops the value with a warning. Probed.
    #[test]
    fn number_literals_read_as_python_compiles_them() {
        let read = |text: &str| {
            let p = parse(&format!("x = {text}\n"));
            let value = p.conf_namespace.get("x").map(|value| match value {
                serde_json::Value::Number(number) => (
                    if number.is_f64() { "float" } else { "int" },
                    crate::pyformat::number_str(number),
                ),
                other => panic!("{text}: {other}"),
            });
            (value, p.warnings().len())
        };
        let python: &[(&str, Option<(&str, &str)>)] = &[
            // An exponent: `e` or `E`, a sign or none, then digits that
            // single underscores may separate.
            ("1e-05", Some(("float", "1e-05"))),
            ("-1e-07", Some(("float", "-1e-07"))),
            ("1e+16", Some(("float", "1e+16"))),
            ("+1e+16", Some(("float", "1e+16"))),
            ("1E-5", Some(("float", "1e-05"))),
            ("1e5", Some(("float", "100000.0"))),
            ("1E+5", Some(("float", "100000.0"))),
            ("1e-5_0", Some(("float", "1e-50"))),
            ("1e1_0", Some(("float", "10000000000.0"))),
            ("1e", None),
            ("1e+", None),
            ("1e-", None),
            ("1e_5", None),
            ("1e+_5", None),
            ("1e5_", None),
            ("1e5__0", None),
            ("1_e5", None),
            ("1e5e5", None),
            ("1e--5", None),
            ("1.5e", None),
            ("1e5x", None),
            // A leading or a trailing `.`.
            (".5", Some(("float", "0.5"))),
            ("-.5", Some(("float", "-0.5"))),
            ("+.5", Some(("float", "0.5"))),
            ("5.", Some(("float", "5.0"))),
            ("-5.", Some(("float", "-5.0"))),
            ("5.e3", Some(("float", "5000.0"))),
            (".5e-3", Some(("float", "0.0005"))),
            ("1.e-5", Some(("float", "1e-05"))),
            (".e5", None),
            (".", None),
            ("-.", None),
            ("-", None),
            ("5.5.5", None),
            ("1.2.3", None),
            ("1..5", None),
            // Underscores only between digits.
            ("1_000", Some(("int", "1000"))),
            ("1_000.5", Some(("float", "1000.5"))),
            ("1_000.000_1", Some(("float", "1000.0001"))),
            ("0_0", Some(("int", "0"))),
            ("1_0_0", Some(("int", "100"))),
            ("1__000", None),
            ("1_", None),
            ("1_.5", None),
            ("1._5", None),
            ("1.5_", None),
            ("5._", None),
            ("0__0", None),
            ("0_", None),
            ("1_e", None),
            // Leading zeros: only an integer of zeros, or a float.
            ("0", Some(("int", "0"))),
            ("00", Some(("int", "0"))),
            ("000", Some(("int", "0"))),
            ("007.5", Some(("float", "7.5"))),
            ("007e1", Some(("float", "70.0"))),
            ("00.5", Some(("float", "0.5"))),
            ("0e0", Some(("float", "0.0"))),
            ("09.5", Some(("float", "9.5"))),
            ("-0", Some(("int", "0"))),
            ("-0.0", Some(("float", "-0.0"))),
            ("+0", Some(("int", "0"))),
            ("007", None),
            ("0_7", None),
            ("-007", None),
            // The ends of an `i64` and of the float range.
            ("9223372036854775807", Some(("int", "9223372036854775807"))),
            (
                "-9223372036854775808",
                Some(("int", "-9223372036854775808")),
            ),
            ("1e308", Some(("float", "1e+308"))),
            ("2.5e-324", Some(("float", "5e-324"))),
            ("1e-400", Some(("float", "0.0"))),
        ];
        let mismatches: Vec<String> = python
            .iter()
            .filter_map(|&(text, expected)| {
                let (value, warnings) = read(text);
                let got = value
                    .as_ref()
                    .map(|(kind, number)| (*kind, number.as_str()));
                (got != expected || warnings != usize::from(expected.is_none())).then(|| {
                    format!("{text}: read {got:?} with {warnings} warnings, Python {expected:?}")
                })
            })
            .collect();
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));

        // Numbers Python reads that this reader does not model: the other
        // bases, imaginary literals, and a sign as a unary operator, spelled
        // apart from the literal or twice. Each is dropped with a warning,
        // never misread.
        for text in [
            "0x1F", "0X1f", "0o17", "0O17", "0b101", "0B101", "0x_1F", "1j", "1.5J", "1e5j", "- 5",
            "--5", "-+5", "+-5", "- 1e-5",
        ] {
            assert_eq!(read(text), (None, 1), "{text}");
        }
    }

    #[test]
    fn numfig_family_reaches_the_build_config() {
        let p = parse(
            "numfig = True\nnumfig_secnum_depth = 2\n\
             numfig_format = {'figure': 'Figure %s', 'table': 'Table {number}'}\n",
        );
        let config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();

        assert!(config.numfig);
        assert_eq!(config.numfig_secnum_depth, 2);
        // The user's two entries merge OVER the four defaults rather than
        // replacing them (`config.py:682-693`).
        assert_eq!(config.numfig_format["figure"], "Figure %s");
        assert_eq!(config.numfig_format["table"], "Table {number}");
        assert_eq!(config.numfig_format["section"], "Section %s");
        assert_eq!(config.numfig_format["code-block"], "Listing %s");
    }

    /// `source_suffix` reaches the build configuration as
    /// `convert_source_suffix` leaves it, a dict in the order `conf.py`
    /// writes its keys, which the dict's JSON form, sorted, would lose: the
    /// first suffix is data. A key written twice keeps its first place, as
    /// in Python, and the last assignment wins. A value Sphinx cannot read
    /// is its `ConfigError`, held until the `-D` overrides are in. Probed
    /// on Sphinx 9.1.0 (`scratchpad/t17c/p1_suffix.py`).
    #[test]
    fn source_suffix_keeps_the_order_conf_py_writes() {
        let config_of = |source: &str| {
            parse(source)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap()
        };
        for (source, suffixes) in [
            (
                "source_suffix = {'.txt': 'restructuredtext', '.rst': 'restructuredtext'}\n",
                vec![".txt", ".rst"],
            ),
            (
                "source_suffix = {'.rst': None, '.rest': None, '.rst': ''}\n",
                vec![".rst", ".rest"],
            ),
            ("source_suffix = ['.txt', '.rst']\n", vec![".txt", ".rst"]),
            ("source_suffix = ('.txt', '.rst')\n", vec![".txt", ".rst"]),
            ("source_suffix = '.txt'\n", vec![".txt"]),
            (
                "source_suffix = {'.txt': None, '.rst': None}\nsource_suffix = ['.rst']\n",
                vec![".rst"],
            ),
            ("project = 'p'\n", vec![".rst"]),
        ] {
            let config = config_of(source);
            assert_eq!(
                config.source_suffix.suffixes().collect::<Vec<_>>(),
                suffixes,
                "{source}"
            );
            assert!(config.check_source_suffix().is_ok(), "{source}");
        }

        let config = config_of("source_suffix = 5\n");
        assert_eq!(
            config.check_source_suffix().unwrap_err().to_string(),
            "The config value `source_suffix' expects a dictionary, a string, or a list of \
             strings. Got `5' instead (type <class 'int'>)."
        );
        assert_eq!(config.source_suffix, crate::config::SourceSuffix::default());
    }

    /// `include_patterns` is `['**']` only while conf.py leaves it unset: an
    /// empty list it assigns matches no file, so Sphinx discovers no
    /// document (`get_matching_files`).
    #[test]
    fn an_empty_include_patterns_list_is_kept() {
        let config_of = |source: &str| {
            parse(source)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap()
        };
        assert!(config_of("include_patterns = []\n")
            .include_patterns
            .is_empty());
        assert!(config_of("include_patterns = ()\n")
            .include_patterns
            .is_empty());
        assert_eq!(config_of("project = 'p'\n").include_patterns, ["**"]);
        assert_eq!(
            config_of("include_patterns = ['a.rst']\n").include_patterns,
            ["a.rst"]
        );
    }

    /// `master_doc` and `root_doc` are one setting, which Sphinx reads as
    /// `master_doc` first (`Config.__setattr__`, `check_confval_types`,
    /// `SP/sphinx/config.py:239-240`, `:434-439`): conf.py's `master_doc`
    /// is the root in either order of the two assignments.
    #[test]
    fn master_doc_names_the_root_before_root_doc() {
        let root_of = |source: &str| {
            parse(source)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap()
                .root_doc
        };
        for (source, root) in [
            ("master_doc = 'a'\nroot_doc = 'b'\n", "a"),
            ("root_doc = 'b'\nmaster_doc = 'a'\n", "a"),
            ("root_doc = 'b'\n", "b"),
            ("master_doc = 'a'\n", "a"),
            ("project = 'p'\n", "index"),
        ] {
            assert_eq!(root_of(source).as_deref(), Some(root), "{source}");
        }
    }

    /// `suppress_warnings` is a list or a tuple of patterns and
    /// `show_warning_types` a bool (`config.py:262-263`); a conf.py that
    /// names neither keeps Sphinx's defaults, `[]` and `True`.
    #[test]
    fn warning_stream_keys_reach_the_build_config() {
        let config_of = |source: &str| {
            parse(source)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap()
        };

        let listed = config_of(
            "suppress_warnings = ['toc.not_included', 'ref.*']\nshow_warning_types = False\n",
        );
        assert_eq!(listed.suppress_warnings, ["toc.not_included", "ref.*"]);
        assert!(!listed.show_warning_types);

        let tupled = config_of("suppress_warnings = ('docutils',)\n");
        assert_eq!(tupled.suppress_warnings, ["docutils"]);
        assert!(tupled.show_warning_types);

        let unset = config_of("project = 'p'\n");
        assert!(unset.suppress_warnings.is_empty());
        assert!(unset.show_warning_types);
    }

    #[test]
    fn nitpick_ignore_lists_reach_the_build_config() {
        let p = parse(
            "nitpicky = True\n\
             nitpick_ignore = [('py:func', 'nope'), ('doc', 'missing')]\n\
             nitpick_ignore_regex = [(r'std:.*', r'legacy-.*')]\n",
        );
        let config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();

        assert!(config.nitpicky);
        assert_eq!(
            config.nitpick_ignore,
            vec![
                ("py:func".to_string(), "nope".to_string()),
                ("doc".to_string(), "missing".to_string()),
            ]
        );
        assert_eq!(
            config.nitpick_ignore_regex,
            vec![("std:.*".to_string(), "legacy-.*".to_string())]
        );
    }

    /// The eleven object-signature / py-domain keys must reach `BuildConfig`
    /// from `conf.py`, with the defaults surviving for anything the file
    /// does not mention.
    #[test]
    fn the_object_signature_family_reaches_the_build_config() {
        let p = parse(
            "maximum_signature_line_length = 88\n\
             python_maximum_signature_line_length = 0\n\
             python_trailing_comma_in_multi_line_signatures = False\n\
             python_display_short_literal_types = True\n\
             python_use_unqualified_type_names = True\n\
             toc_object_entries = False\n\
             toc_object_entries_show_parents = 'all'\n\
             add_function_parentheses = False\n\
             add_module_names = False\n\
             strip_signature_backslash = True\n\
             modindex_common_prefix = ['mypkg.', 'other.']\n",
        );
        let config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();

        assert_eq!(config.maximum_signature_line_length, Some(88));
        assert_eq!(
            config.python_maximum_signature_line_length,
            Some(0),
            "an explicit 0 is NOT the same as unset — max_len()'s truthiness \
             fall-through depends on carrying it through unchanged"
        );
        assert!(!config.python_trailing_comma_in_multi_line_signatures);
        assert!(config.python_display_short_literal_types);
        assert!(config.python_use_unqualified_type_names);
        assert!(!config.toc_object_entries);
        assert_eq!(config.toc_object_entries_show_parents, "all");
        assert!(!config.add_function_parentheses);
        assert!(!config.add_module_names);
        assert!(config.strip_signature_backslash);
        assert_eq!(
            config.modindex_common_prefix,
            vec!["mypkg.".to_string(), "other.".to_string()]
        );

        // A conf.py that mentions none of them keeps sphinx's defaults.
        let untouched = parse("project = 'x'\n")
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert_eq!(untouched.maximum_signature_line_length, None);
        assert!(untouched.add_function_parentheses);
        assert!(untouched.toc_object_entries);
        assert_eq!(untouched.toc_object_entries_show_parents, "domain");
    }

    /// A key this crate maps is a *standard* key: it must not also be
    /// dumped into `custom_configs`, which is the catch-all for settings
    /// only an extension understands.
    #[test]
    fn the_object_signature_family_is_not_treated_as_custom_config() {
        let p = parse(
            "maximum_signature_line_length = 88\n\
             python_maximum_signature_line_length = 40\n\
             python_trailing_comma_in_multi_line_signatures = False\n\
             python_display_short_literal_types = True\n\
             python_use_unqualified_type_names = True\n\
             toc_object_entries = False\n\
             toc_object_entries_show_parents = 'all'\n\
             add_function_parentheses = False\n\
             add_module_names = False\n\
             strip_signature_backslash = True\n\
             modindex_common_prefix = ['mypkg.']\n\
             nitpick_ignore = [('py:func', 'nope')]\n\
             nitpick_ignore_regex = [('py:.*', 'nope.*')]\n\
             my_extension_knob = 3\n",
        );
        let config = p.extract_configuration().unwrap();

        assert_eq!(
            config.custom_configs.keys().collect::<Vec<_>>(),
            vec!["my_extension_knob"],
            "only the genuinely unknown key is custom: {:?}",
            config.custom_configs
        );
    }

    #[test]
    fn raw_and_prefixed_string_literals_parse() {
        // A raw Rust literal: what follows is byte-for-byte what conf.py holds.
        let p = parse(
            r"a = r'back\slash'
b = R'\d+'
c = u'plain'
d = rb'bytes'
e = 'esc\n'
",
        );
        let ns = |key: &str| p.conf_namespace[key].as_str().unwrap().to_string();
        assert_eq!(
            ns("a"),
            r"back\slash",
            "a raw literal keeps its backslashes"
        );
        assert_eq!(ns("b"), r"\d+");
        assert_eq!(ns("c"), "plain");
        assert_eq!(ns("d"), "bytes");
        assert_eq!(ns("e"), "esc\n", "a plain literal still translates escapes");
    }

    #[test]
    fn the_intersphinx_family_reaches_the_build_config() {
        let p = parse(
            "extensions = ['sphinx.ext.intersphinx']\n\
             intersphinx_mapping = {\n\
             'python': ('https://docs.python.org/3', None),\n\
             'other': ('https://example.org/', 'local.inv'),\n\
             }\n\
             intersphinx_disabled_reftypes = ['std:doc', 'std:label']\n\
             intersphinx_resolve_self = 'mine'\n\
             intersphinx_cache_limit = 0\n\
             intersphinx_timeout = 2.5\n\
             tls_verify = False\n\
             tls_cacerts = '/etc/ca.pem'\n\
             user_agent = 'mine/1'\n",
        );
        let mut config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        config
            .init_intersphinx_mapping()
            .expect("a valid mapping must not fail configuration");

        assert_eq!(
            config.intersphinx_mapping["python"],
            ("https://docs.python.org/3".to_string(), vec![None])
        );
        assert_eq!(
            config.intersphinx_mapping["other"],
            (
                "https://example.org/".to_string(),
                vec![Some("local.inv".to_string())]
            )
        );
        assert_eq!(
            config.intersphinx_disabled_reftypes,
            vec!["std:doc".to_string(), "std:label".to_string()]
        );
        assert_eq!(config.intersphinx_resolve_self, "mine");
        assert_eq!(config.intersphinx_cache_limit, 0);
        assert_eq!(config.intersphinx_timeout, Some(2.5));
        assert!(!config.tls_verify);
        assert_eq!(
            config.tls_cacerts,
            Some(crate::intersphinx::TlsCacerts::Bundle(
                "/etc/ca.pem".to_string()
            ))
        );
        assert_eq!(config.user_agent, Some("mine/1".to_string()));
    }

    #[test]
    fn tls_cacerts_accepts_the_per_host_mapping_form() {
        let p = parse("tls_cacerts = {'docs.example.org': '/etc/example.pem'}\n");
        let config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert_eq!(
            config.tls_cacerts,
            Some(crate::intersphinx::TlsCacerts::PerHost(
                std::collections::BTreeMap::from([(
                    "docs.example.org".to_string(),
                    "/etc/example.pem".to_string()
                )])
            ))
        );
    }

    /// `validate_intersphinx_mapping` is a `config-inited` handler of the
    /// extension (`ext/intersphinx/_load.py:38-136`): a malformed entry
    /// aborts the configuration only with `sphinx.ext.intersphinx` loaded,
    /// after the per-entry errors Sphinx logs; without it the mapping is an
    /// ordinary variable and nothing loads. Loading the `conf.py` never
    /// fails on it, so the `-D` overrides apply first.
    #[test]
    fn an_invalid_intersphinx_mapping_stops_the_configuration_with_the_extension() {
        let p = parse(
            "extensions = ['sphinx.ext.intersphinx']\nintersphinx_mapping = {'p': 'https://x/'}\n",
        );
        let mut config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .expect("loading does not validate the mapping");
        let err = config
            .init_intersphinx_mapping()
            .expect_err("a malformed entry must abort");
        assert_eq!(
            err.to_string(),
            "Invalid `intersphinx_mapping` configuration (1 error)."
        );
        assert_eq!(
            err.errors,
            ["Invalid value `'https://x/'` in intersphinx_mapping['p']. \
              Expected a two-element tuple or list."]
        );

        let p = parse("intersphinx_mapping = {'p': 'https://x/'}\n");
        let mut config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        config
            .init_intersphinx_mapping()
            .expect("without the extension the mapping is not validated");
        assert!(config.intersphinx_mapping.is_empty());
    }

    /// `primary_domain` (`config.py:268`, `None` allowed) and
    /// `highlight_language` (`config.py:257`) are standard keys read into
    /// the build configuration: an explicit `None` unsets the primary
    /// domain, and unset, each keeps Sphinx's default.
    #[test]
    fn read_side_keys_reach_the_build_config() {
        let p = parse("primary_domain = None\nhighlight_language = 'python3'\n");
        let config = p.extract_configuration().unwrap();
        assert!(!config.custom_configs.contains_key("primary_domain"));
        assert!(!config.custom_configs.contains_key("highlight_language"));
        let config = config.to_build_config().unwrap();
        assert_eq!(config.primary_domain, None);
        assert_eq!(config.highlight_language, "python3");

        let p = parse("primary_domain = 'js'\n");
        let config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert_eq!(config.primary_domain.as_deref(), Some("js"));

        let p = parse("project = 'x'\n");
        let config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert_eq!(config.primary_domain.as_deref(), Some("py"));
        assert_eq!(config.highlight_language, "default");
    }

    /// The read-side keys of wave 5a T17a — `default_role` (`config.py:247`,
    /// `None` allowed), `manpages_url` (`:271`) and the math domain's
    /// `math_number_all`, `math_eqref_format`, `math_numfig` and
    /// `math_numsep` (`:282-285`) — are standard keys read into the build
    /// configuration; unset, each keeps Sphinx's default.
    #[test]
    fn role_and_math_keys_reach_the_build_config() {
        let p = parse(
            "default_role = 'any'\nmanpages_url = 'https://man/{page}'\n\
             math_number_all = True\nmath_eqref_format = 'Eq. {number}'\n\
             math_numfig = False\nmath_numsep = '-'\n",
        );
        let config = p.extract_configuration().unwrap();
        for key in [
            "default_role",
            "manpages_url",
            "math_number_all",
            "math_eqref_format",
            "math_numfig",
            "math_numsep",
        ] {
            assert!(!config.custom_configs.contains_key(key), "{key}");
        }
        let config = config.to_build_config().unwrap();
        assert_eq!(config.default_role.as_deref(), Some("any"));
        assert_eq!(config.manpages_url.as_deref(), Some("https://man/{page}"));
        assert!(config.math_number_all);
        assert_eq!(config.math_eqref_format.as_deref(), Some("Eq. {number}"));
        assert!(!config.math_numfig);
        assert_eq!(config.math_numsep, "-");

        let config = parse("default_role = None\n")
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert_eq!(config.default_role, None);

        let config = parse("project = 'x'\n")
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert_eq!(
            (
                config.default_role,
                config.manpages_url,
                config.math_number_all,
                config.math_eqref_format,
                config.math_numfig,
                config.math_numsep.as_str()
            ),
            (None, None, false, None, true, ".")
        );
    }

    /// `rst_prolog` and `rst_epilog` (`config.py:265-266`) are standard keys
    /// read into the build configuration, `None` unset or set to `None`.
    #[test]
    fn prolog_and_epilog_reach_the_build_config() {
        let p = parse(
            "rst_prolog = '.. |a| replace:: A\\n'\n\
             rst_epilog = \"\"\"\n.. |b| replace:: B\n\"\"\"\n",
        );
        let config = p.extract_configuration().unwrap();
        for key in ["rst_prolog", "rst_epilog"] {
            assert!(!config.custom_configs.contains_key(key), "{key}");
        }
        let config = config.to_build_config().unwrap();
        assert_eq!(config.rst_prolog.as_deref(), Some(".. |a| replace:: A\n"));
        assert_eq!(config.rst_epilog.as_deref(), Some("\n.. |b| replace:: B\n"));

        for content in ["rst_prolog = None\nrst_epilog = None\n", "project = 'x'\n"] {
            let config = parse(content)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap();
            assert_eq!((config.rst_prolog, config.rst_epilog), (None, None));
        }
    }

    /// `check_confval_types` warns about a prolog or epilog that is no
    /// `str`, `rst_epilog` first (`config.py:265-266`); Sphinx's reader
    /// then adds nothing for a false value (Sphinx 9.1.0, scratch
    /// `t17b/specs/prolog_false.json`).
    #[test]
    fn a_mistyped_prolog_or_epilog_is_recorded_not_read() {
        let config = parse("rst_prolog = False\nrst_epilog = 0\n")
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert_eq!((&config.rst_prolog, &config.rst_epilog), (&None, &None));
        assert_eq!(
            config.validate(),
            [
                "The config value `rst_epilog' has type `int'; expected `str'.",
                "The config value `rst_prolog' has type `bool'; expected `str'.",
            ]
        );
    }

    /// `rst_prolog` and `rst_epilog` are read before every document, so a
    /// value this reader cannot evaluate fails the configuration, naming
    /// the key, instead of being dropped (wave 5a T17b): an expression it
    /// cannot evaluate, an augmented assignment other than a top-level
    /// `+=` of a string literal to a string it holds, an assignment inside
    /// a block (a `case` clause's one-line body among them), one it cannot
    /// split, an import of the name, a `for`'s, a `with`'s or an
    /// `except`'s target, an assignment expression, a `def` or a `class`
    /// of the name, a binding in a function that declares it global, and
    /// an assignment to an attribute of that name, which Sphinx 9.1.0
    /// reads in `setup(app)` (scratch
    /// `t17b-fix1/specs/attr_*`, `def_*`, `del_prolog`), alone or beside
    /// the name in one statement (`t17b-fix3/specs/chain_local_attr*`;
    /// items and `setattr` calls are in
    /// [`items_and_setattr_calls_bind_as_sphinx_reads_them`]). A later
    /// top-level assignment it can evaluate is the value Python's last
    /// binding leaves, unless the earlier binding runs later, in a
    /// function; `del` of a bound name leaves Sphinx's `None`. Reading the
    /// keys binds nothing, nor does a subscript's key, an annotation, a
    /// lambda's parameter, a call's keyword argument, or an assignment in a
    /// function or a class body, which binds a local variable or a class
    /// attribute.
    ///
    /// The configuration error replaces the drop warning of a statement
    /// that binds the keys only. One that binds anything else as well gets
    /// it, as the reader drops those other bindings: a `-D` override of the
    /// key lifts the error, never the drop (`t17b-fix3/specs/chain_title*`,
    /// `tuple_title*`).
    ///
    /// Python 3.12 runs each row's text, as Sphinx runs `conf.py`, and
    /// Sphinx reads each `Ok` row's value (scratch `t19b1/rows/`,
    /// `t19b1/fix1/rows/`), but where the run's failure is what the row
    /// pins (`+=` to an unset name, to `None`, of a number or a `bytes`;
    /// `del` of an unbound name; a short `\x` escape; `bytes` mixed with
    /// `str`), and in the row with a character that is no ASCII right
    /// before a name, which Python reads nowhere outside a string. A row
    /// imports a standard-library module or one its text puts in
    /// `sys.modules` (`shared`), so no row reads a file.
    #[test]
    fn unevaluable_prolog_or_epilog_fails_the_parse() {
        /// The pending binding, or what `rst_prolog` holds (`None`: unset
        /// or `None`).
        type Expected = Result<Option<&'static str>, (&'static str, usize, &'static str)>;
        // The rows whose statement binds a name, attribute or item besides
        // the keys, which the drop warning names.
        const OTHERS: [&str; 11] = [
            "a parenthesized tuple target",
            "a starred target",
            "a chained assignment",
            "a chained assignment with the HTML title",
            "a tuple target with the HTML title",
            "a for target in a tuple",
            "a parenthesized with target",
            "an assignment expression after a character that is no ASCII",
            // The reader reads `case` as a name, and `case [y]` as an
            // item of it.
            "in a one-line case body",
            "in a one-line case body after a sequence pattern",
            "+= in a one-line case body",
        ];
        let rows: [(&str, &str, Expected); 77] = [
            (
                "f-string",
                "version = '1'\nrst_prolog = f\"x {version}\"\n",
                Err(("rst_prolog", 2, "unsupported expression")),
            ),
            (
                "str.format",
                "version = '1'\nrst_epilog = \"\"\"a{v}\"\"\".format(v=version)\n",
                Err(("rst_epilog", 2, "trailing expression")),
            ),
            (
                "a name",
                "PROLOG = 'a'\nrst_prolog = PROLOG\n",
                Err(("rst_prolog", 2, "unsupported expression")),
            ),
            (
                "+= of an f-string",
                "rst_epilog = 'a'\nrst_epilog += f'b'\n",
                Err(("rst_epilog", 2, "an augmented assignment")),
            ),
            (
                "+= to an unset name",
                "rst_epilog += 'b'\n",
                Err(("rst_epilog", 1, "an augmented assignment")),
            ),
            (
                "+= to None",
                "rst_prolog = None\nrst_prolog += 'b'\n",
                Err(("rst_prolog", 2, "an augmented assignment")),
            ),
            (
                "+= of a number",
                "rst_prolog = 'a'\nrst_prolog += 1\n",
                Err(("rst_prolog", 2, "an augmented assignment")),
            ),
            (
                "+= of a bytes",
                "rst_prolog = 'a'\nrst_prolog += b'b'\n",
                Err(("rst_prolog", 2, "an augmented assignment")),
            ),
            (
                "*=",
                "rst_prolog = 'a'\nrst_prolog *= 2\n",
                Err(("rst_prolog", 2, "an augmented assignment")),
            ),
            (
                "in an if block",
                "x = 1\nif x:\n    rst_prolog = 'a'\n",
                Err(("rst_prolog", 3, "an assignment inside a block")),
            ),
            (
                "in a one-line if",
                "x = 1\nif x: rst_prolog = 'a'\n",
                Err(("rst_prolog", 2, "an assignment inside a block")),
            ),
            (
                "in a try block",
                "try:\n    rst_prolog = 'a'\nexcept ImportError:\n    pass\n",
                Err(("rst_prolog", 2, "an assignment inside a block")),
            ),
            (
                "in a for block",
                "y = [1]\nfor x in y:\n    rst_prolog = 'a'\n",
                Err(("rst_prolog", 3, "an assignment inside a block")),
            ),
            (
                "+= in a with block",
                "import io\nrst_epilog = ''\nwith io.StringIO('defs') as f:\n    \
                 rst_epilog += f.read()\n",
                Err(("rst_epilog", 4, "an assignment inside a block")),
            ),
            // The colon after a `case` clause's pattern is no annotation's:
            // the clause's one-line body binds the key, which Sphinx 9.1.0
            // reads (scratch `t19b1-review/specs/case_oneline*`;
            // `t19b1/fix1/specs/case_seq_oneline.json`,
            // `case_seq_nospace_oneline.json`, `case_aug_oneline.json`).
            (
                "in a one-line case body",
                "x = 'a'\nmatch x:\n    case 'a': rst_prolog = 'b'\n",
                Err(("rst_prolog", 3, "an assignment inside a block")),
            ),
            (
                "in a one-line case body after a sequence pattern",
                "x = ['a']\nmatch x:\n    case [y]: rst_prolog = 'b'\n",
                Err(("rst_prolog", 3, "an assignment inside a block")),
            ),
            (
                "+= in a one-line case body",
                "rst_epilog = 'a'\nx = 'a'\nmatch x:\n    case 'a': rst_epilog += 'b'\n",
                Err(("rst_epilog", 4, "an assignment inside a block")),
            ),
            (
                "CPython's conf.py",
                "v = '3'\nlc = True\n\
                 rst_epilog = f\"\"\"\n|{v}|\n\"\"\"\nif lc:\n    rst_epilog += f\"\"\"\\\n.. _T: x\n\"\"\"\n\
                 else:\n    rst_epilog += \"\"\"\\\n.. _T: y\n\"\"\"\n",
                Err(("rst_epilog", 3, "unsupported expression")),
            ),
            (
                "a tuple target",
                "make = lambda: ('a', 'b')\nrst_prolog, rst_epilog = make()\n",
                Err(("rst_prolog", 2, "an assignment it cannot evaluate")),
            ),
            (
                "a parenthesized tuple target",
                "make = lambda: ('x', ['e'])\n(x, [rst_epilog]) = make()\n",
                Err(("rst_epilog", 2, "an assignment it cannot evaluate")),
            ),
            (
                "a starred target",
                "make = lambda: ('a', 'b')\n*rst_epilog, x = make()\n",
                Err(("rst_epilog", 2, "an assignment it cannot evaluate")),
            ),
            (
                "a chained assignment",
                "a = rst_epilog = 'x'\n",
                Err(("rst_epilog", 1, "an assignment it cannot evaluate")),
            ),
            (
                "a chained assignment with the HTML title",
                "project = 'P'\nhtml_title = rst_epilog = f'{project} docs'\n",
                Err(("rst_epilog", 2, "an assignment it cannot evaluate")),
            ),
            (
                "a tuple target with the HTML title",
                "project = 'P'\nrst_epilog, html_title = 'x', f'{project} docs'\n",
                Err(("rst_epilog", 2, "an assignment it cannot evaluate")),
            ),
            (
                "the name and an attribute of it in setup",
                "def setup(app):\n    rst_prolog = app.config.rst_prolog = 'b'\n",
                Err(("rst_prolog", 2, "an assignment to an attribute of that name")),
            ),
            (
                "a one-line for body after its target",
                "def setup(app):\n    for rst_prolog in ['b']: app.config.rst_prolog = rst_prolog\n",
                Err(("rst_prolog", 2, "an assignment to an attribute of that name")),
            ),
            (
                "an unevaluable binding after the last evaluated one",
                "y = 1\nrst_prolog = f'x'\nrst_prolog = 'a'\nif y:\n    rst_prolog += 'b'\n",
                Err(("rst_prolog", 5, "an assignment inside a block")),
            ),
            (
                "a later literal",
                "rst_prolog = f'x'\nrst_prolog = 'plain'\n",
                Ok(Some("plain")),
            ),
            (
                "+= of string literals",
                "rst_prolog = 'a'\nrst_prolog += 'b' 'c'\nrst_prolog += \"\"\"\nd\"\"\"\n",
                Ok(Some("abc\nd")),
            ),
            (
                "reads bind nothing",
                "rst_prolog = 'a'\nx = rst_prolog + 'b'\nhtml_context = {'p': rst_prolog}\n",
                Ok(Some("a")),
            ),
            (
                "an unrelated block",
                "x = 1\nrst_prolog = 'a'\nif x:\n    y = rst_prolog\n",
                Ok(Some("a")),
            ),
            (
                "a subscript's key",
                "import types\nrst_prolog = 'a'\nx = {}\nx[rst_prolog] = 1\n\
                 x = types.SimpleNamespace(y=x)\nx.y[rst_prolog] += 1\n",
                Ok(Some("a")),
            ),
            (
                "a lambda's parameter",
                "rst_prolog = 'a'\nf = lambda rst_prolog='': rst_prolog\n",
                Ok(Some("a")),
            ),
            (
                "a call's keyword argument",
                "rst_prolog = 'a'\nconfigure = dict\nconfigure(rst_prolog='x')\n\
                 html_context = dict(\n    rst_prolog='x',\n)\n",
                Ok(Some("a")),
            ),
            // `t19b1/fix1/specs/ann_item_key.json`.
            (
                "an item's annotation",
                "x = {}\nx['k']: rst_prolog = 'a'\n",
                Ok(None),
            ),
            (
                "a def body",
                "rst_prolog = 'a'\ndef setup(app):\n    rst_prolog = 'x'\n    if app:\n        \
                 rst_prolog += 'y'\n",
                Ok(Some("a")),
            ),
            (
                "a one-line def",
                "rst_prolog = 'a'\ndef f(): rst_prolog = 'x'\n",
                Ok(Some("a")),
            ),
            (
                "a class body",
                "rst_prolog = 'a'\nclass C:\n    rst_prolog = 'y'\n    def m(self):\n        \
                 rst_prolog = 'z'\n",
                Ok(Some("a")),
            ),
            // A class body runs where its `class` statement does: its
            // `global` binding is the module's name's then, which a later
            // literal binds again (`t19b1/specs/class_global_then_literal*`).
            (
                "a class body's global binding before a literal",
                "class C:\n    global rst_prolog\n    rst_prolog = 'x'\nrst_prolog = 'a'\n",
                Ok(Some("a")),
            ),
            (
                "a global in another function",
                "def f():\n    global rst_prolog\ndef g():\n    rst_prolog = 'x'\nrst_prolog = 'a'\n",
                Ok(Some("a")),
            ),
            (
                "a function nested in one with the global",
                "def f():\n    global rst_prolog\n    def g():\n        rst_prolog = 'x'\n\
                 rst_prolog = 'a'\n",
                Ok(Some("a")),
            ),
            (
                "a global binding in a function",
                "rst_prolog = 'a'\ndef setup(app):\n    global rst_prolog\n    rst_prolog = 'b'\n",
                Err((
                    "rst_prolog",
                    4,
                    "a binding in a function or class body that declares it global",
                )),
            ),
            (
                "a function's global binding runs after a later literal",
                "def setup(app):\n    global rst_epilog\n    if app:\n        rst_epilog += 'b'\n\
                 rst_epilog = 'a'\n",
                Err((
                    "rst_epilog",
                    4,
                    "a binding in a function or class body that declares it global",
                )),
            ),
            (
                "an attribute in setup",
                "rst_prolog = 'a'\ndef setup(app):\n    app.config.rst_prolog = 'b'\n",
                Err(("rst_prolog", 3, "an assignment to an attribute of that name")),
            ),
            (
                "an attribute in an event handler",
                "def inited(app, config):\n    config.rst_epilog += 'b'\n",
                Err(("rst_epilog", 2, "an assignment to an attribute of that name")),
            ),
            (
                "del",
                "rst_prolog = 'a'\ndel rst_prolog\n",
                Ok(None),
            ),
            (
                "del after a binding it cannot evaluate",
                "x = 1\nrst_prolog = f\"x\"\ndel x, (rst_prolog)\n",
                Ok(None),
            ),
            (
                "a literal after del",
                "rst_prolog = 'a'\ndel rst_prolog\nrst_prolog = 'b'\n",
                Ok(Some("b")),
            ),
            (
                "del of an unbound name",
                "del rst_prolog\n",
                Err(("rst_prolog", 1, "a del of a name that may not be bound")),
            ),
            (
                "del of a name a block may have bound",
                "x = 1\nif x:\n    rst_prolog = 'a'\ndel rst_prolog\n",
                Err(("rst_prolog", 3, "an assignment inside a block")),
            ),
            (
                "del in a block",
                "x = 1\nrst_prolog = 'a'\nif x:\n    del rst_prolog\n",
                Err(("rst_prolog", 4, "a del inside a block")),
            ),
            (
                "del of a subscript",
                "rst_prolog = 'a'\nx = {'a': 1}\ndel x[rst_prolog]\n",
                Ok(Some("a")),
            ),
            (
                "a for target",
                "for rst_prolog in ['a']:\n    pass\n",
                Err(("rst_prolog", 1, "a for target")),
            ),
            (
                "a for target in a tuple",
                "pairs = [('a', 'b')]\nfor x, rst_epilog in pairs: pass\n",
                Err(("rst_epilog", 2, "a for target")),
            ),
            (
                "a with target",
                "import io\nwith io.StringIO('p') as rst_prolog:\n    pass\n",
                Err(("rst_prolog", 2, "a with target")),
            ),
            (
                "a parenthesized with target",
                "import io\nwith (io.StringIO('p') as f, io.StringIO('e') as rst_epilog):\n    \
                 pass\n",
                Err(("rst_epilog", 2, "a with target")),
            ),
            (
                "an except target",
                "try:\n    pass\nexcept OSError as rst_prolog:\n    pass\n",
                Err(("rst_prolog", 3, "an except target")),
            ),
            (
                "an assignment expression",
                "print(rst_epilog := 'x')\n",
                Err(("rst_epilog", 1, "an assignment expression")),
            ),
            (
                "an assignment expression after a character that is no ASCII",
                "x = (\u{ab}rst_epilog := 'x')\n",
                Err(("rst_epilog", 1, "an assignment expression")),
            ),
            (
                "a parenthesized assignment expression in a header",
                "if (rst_prolog := 'a'):\n    pass\n",
                Err(("rst_prolog", 1, "an assignment expression")),
            ),
            (
                "a def of the name",
                "def rst_prolog():\n    pass\n",
                Err(("rst_prolog", 1, "a def statement")),
            ),
            (
                "a class of the name",
                "class rst_epilog:\n    pass\n",
                Err(("rst_epilog", 1, "a class statement")),
            ),
            (
                "an import",
                "import sys, types\nsys.modules['shared'] = types.SimpleNamespace(rst_prolog='x')\n\
                 rst_prolog = 'a'\nfrom shared import rst_prolog\n",
                Err(("rst_prolog", 4, "an import")),
            ),
            (
                "an import's alias, parenthesized",
                "from string import (\n    ascii_letters as rst_epilog,\n    digits,\n)\n",
                Err(("rst_epilog", 1, "an import")),
            ),
            (
                "a parenthesized import with no space",
                "import sys, types\nsys.modules['shared'] = types.SimpleNamespace(rst_prolog='x')\n\
                 from shared import(rst_prolog)\n",
                Err(("rst_prolog", 3, "an import")),
            ),
            (
                "an import in a function",
                "import sys, types\nsys.modules['shared'] = types.SimpleNamespace(rst_prolog='x')\n\
                 rst_prolog = 'a'\ndef setup(app):\n    from shared import rst_prolog\n",
                Ok(Some("a")),
            ),
            (
                "an import before a literal",
                "import sys, types\nsys.modules['shared'] = types.SimpleNamespace(rst_prolog='x')\n\
                 from shared import rst_prolog\nrst_prolog = 'plain'\n",
                Ok(Some("plain")),
            ),
            (
                "importing other names",
                "import sys, types\nsys.modules['rst_prolog_tools'] = types.SimpleNamespace()\n\
                 sys.modules['shared'] = types.SimpleNamespace(rst_prologue='x')\n\
                 import rst_prolog_tools as tools\nfrom shared import rst_prologue\n\
                 rst_prolog = 'a'\n",
                Ok(Some("a")),
            ),
            (
                "an escaped line break",
                "rst_prolog = \"\"\"\\\n.. |a| replace:: A\n\"\"\"\n",
                Ok(Some(".. |a| replace:: A\n")),
            ),
            (
                "a \\N escape",
                "rst_prolog = '\\N{BULLET}'\n",
                Err(("rst_prolog", 1, "a \\N{...} escape")),
            ),
            (
                "a short \\x escape",
                "rst_epilog = '\\x4'\n",
                Err(("rst_epilog", 1, "truncated \\xXX escape")),
            ),
            (
                "a lone surrogate",
                "rst_prolog = '\\ud800'\n",
                Err(("rst_prolog", 1, "a lone surrogate")),
            ),
            (
                "a true bytes",
                "rst_prolog = b'.. |a| replace:: A\\n'\n",
                Err(("rst_prolog", 1, "a bytes literal")),
            ),
            (
                "bytes mixed with str",
                "rst_prolog = b'a' 'b'\n",
                Err(("rst_prolog", 1, "cannot mix bytes and nonbytes literals")),
            ),
            (
                "an empty bytes",
                "rst_prolog = b''\n",
                Ok(None),
            ),
            (
                "None",
                "rst_prolog = 'a'\nrst_prolog = None\n",
                Ok(None),
            ),
            (
                "a mistyped value",
                "rst_prolog = ('x',)\n",
                Ok(None),
            ),
        ];
        for (name, content, expected) in rows {
            let p = parse(content);
            let unevaluable = p
                .unevaluable()
                .map(|binding| (binding.key, binding.line, binding.reason.as_str()));
            match expected {
                Err(binding) => {
                    assert_eq!(unevaluable, Some(binding), "{name}");
                    // The configuration error replaces the drop warning of
                    // a statement that binds the keys only; one that binds
                    // anything else gets it.
                    let dropped: Vec<&str> = p
                        .warnings()
                        .iter()
                        .filter(|warning| warning.line == binding.1)
                        .map(|warning| warning.message.as_str())
                        .collect();
                    match OTHERS.contains(&name) {
                        true => assert!(
                            matches!(&dropped[..], [message]
                                if message.starts_with("unsupported statement dropped: ")),
                            "{name}: {dropped:?}"
                        ),
                        false => assert!(dropped.is_empty(), "{name}: {dropped:?}"),
                    }
                }
                Ok(value) => {
                    assert_eq!(unevaluable, None, "{name}");
                    let held = p.conf_namespace.get("rst_prolog");
                    match value {
                        Some(value) => assert_eq!(
                            held,
                            Some(&serde_json::Value::String(value.to_string())),
                            "{name}"
                        ),
                        None if name == "a mistyped value" => {
                            assert!(held.is_some_and(serde_json::Value::is_array), "{name}");
                        }
                        None => assert!(
                            held.is_none_or(serde_json::Value::is_null),
                            "{name}: {held:?}"
                        ),
                    }
                }
            }
        }
    }

    /// A true `rst_prolog` or `rst_epilog` that is no `str` crashes
    /// Sphinx 9.1.0's reader on its `splitlines` (decision 13): its Python
    /// type is recorded for the type warning and the crash, a tuple's as
    /// `tuple`. A false one, an empty `bytes` included, warns only
    /// (scratch `t17b-fix1/specs/crash_*`, `bytes_empty`).
    #[test]
    fn a_true_mistyped_prolog_or_epilog_is_a_crash() {
        for (content, mismatches, crashes) in [
            (
                "rst_prolog = 1\n",
                vec![("rst_prolog", "int")],
                vec![("rst_prolog", "int")],
            ),
            (
                "rst_epilog = ('x',)\n",
                vec![("rst_epilog", "tuple")],
                vec![("rst_epilog", "tuple")],
            ),
            (
                "rst_prolog = ['p']\nrst_epilog = {'a': 1}\n",
                vec![("rst_epilog", "dict"), ("rst_prolog", "list")],
                vec![("rst_prolog", "list"), ("rst_epilog", "dict")],
            ),
            (
                "rst_prolog = (['p'])\n",
                vec![("rst_prolog", "list")],
                vec![("rst_prolog", "list")],
            ),
            (
                "rst_prolog = 0.0\nrst_epilog = ()\n",
                vec![("rst_epilog", "tuple"), ("rst_prolog", "float")],
                vec![],
            ),
            ("rst_prolog = b''\n", vec![("rst_prolog", "bytes")], vec![]),
            (
                "rst_prolog = True\n",
                vec![("rst_prolog", "bool")],
                vec![("rst_prolog", "bool")],
            ),
        ] {
            let config = parse(content).extract_configuration().unwrap();
            let pairs = |pairs: &[(String, String)]| {
                pairs
                    .iter()
                    .map(|(key, type_name)| (key.clone(), type_name.clone()))
                    .collect::<Vec<_>>()
            };
            let owned = |pairs: Vec<(&str, &str)>| {
                pairs
                    .into_iter()
                    .map(|(key, type_name)| (key.to_string(), type_name.to_string()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(mistyped(&config), owned(mismatches), "{content}");
            assert_eq!(
                pairs(&config.decoration_crashes),
                owned(crashes),
                "{content}"
            );
            assert_eq!(
                (&config.rst_prolog, &config.rst_epilog),
                (&None, &None),
                "{content}"
            );
        }
    }

    /// A dict literal keeps a repeated key where it first stood, with the
    /// last value: CPython 3.12 reads `{'b': 1, 'a': 2, 'b': 3}` as keys
    /// `['b', 'a']` and `b` 3 (scratch tfinal/fix1/item13/repeated_key.out).
    #[test]
    fn a_repeated_dict_key_keeps_its_first_place() {
        let src = "{'b': 1, 'a': 2, 'b': 3}";
        assert_eq!(
            python_dict_key_order(src),
            Some(vec!["b".to_string(), "a".to_string()])
        );
        assert_eq!(
            parse_python_literal(src),
            Ok(serde_json::json!({"a": 2, "b": 3}))
        );
    }

    /// CPython reads no more than 200 nested parentheses, brackets and
    /// braces (Sphinx 9.1.0 stops with `too many nested parentheses` at
    /// 201, scratch tfinal/fix1/item4/deep_201.out): 200 levels read, 201
    /// and 4,000 are a value the reader cannot evaluate, never a stack
    /// overflow.
    #[test]
    fn literal_nesting_stops_past_two_hundred_levels() {
        for (open, close, inner) in [("(", ",)", "1"), ("[", "]", "1"), ("{'k': ", "}", "1")] {
            let nest =
                |depth: usize| format!("{}{inner}{}", open.repeat(depth), close.repeat(depth));
            assert!(parse_python_literal(&nest(200)).is_ok(), "{open} 200");
            assert_eq!(
                parse_python_literal(&nest(201)),
                Err("too many nested parentheses".to_string()),
                "{open} 201"
            );
            assert_eq!(
                parse_python_literal(&nest(4000)),
                Err("too many nested parentheses".to_string()),
                "{open} 4000"
            );
        }
    }

    /// Python's tokenizer drops one UTF-8 byte order mark at the start of
    /// conf.py, so the first statement binds its key: Sphinx 9.1.0 builds
    /// both projects with an empty stream (scratch
    /// tfinal/fix1/item3/bom_prolog.out, bom_suffix.out).
    #[test]
    fn a_byte_order_mark_does_not_hide_the_first_statement() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("conf.py");
        let parse = |text: &str| {
            std::fs::write(&path, text).unwrap();
            PythonConfigParser::new()
                .unwrap()
                .parse_conf_py(&path)
                .unwrap()
        };
        let config = parse("\u{feff}rst_prolog = \".. |a| replace:: A\\n\"\r\n");
        assert_eq!(config.rst_prolog.as_deref(), Some(".. |a| replace:: A\n"));
        assert!(config.unevaluable.is_empty());
        let config = parse("\u{feff}source_suffix = \".txt\"\n");
        assert_eq!(
            config.source_suffix,
            Some(crate::config::SourceSuffix::from_conf_value(
                &serde_json::json!(".txt")
            ))
        );
        assert!(config.unevaluable.is_empty());
    }

    /// The bindings it cannot evaluate reach the build configuration, the
    /// first by line first, named with the configuration file
    /// ([`PythonConfigParser::parse_conf_py`]), and fail it only there,
    /// once the `-D` overrides are in
    /// ([`crate::config::BuildConfig::check_evaluated`]).
    #[test]
    fn unevaluable_bindings_reach_the_build_config() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("conf.py");
        std::fs::write(
            &path,
            "rst_epilog = f'{x}'\r\nrst_prolog = PROLOG\r\nrst_epilog += 'b'\r\n",
        )
        .unwrap();
        let config = PythonConfigParser::new()
            .unwrap()
            .parse_conf_py(&path)
            .unwrap()
            .to_build_config()
            .unwrap();
        let bindings: Vec<(&str, usize, &str, &str)> = config
            .unevaluable
            .iter()
            .map(|binding| {
                let (key, line) = (binding.key, binding.line);
                (key, line, binding.reason.as_str(), binding.file.as_str())
            })
            .collect();
        assert_eq!(
            bindings,
            [
                ("rst_epilog", 1, "unsupported expression", "conf.py"),
                ("rst_prolog", 2, "unsupported expression", "conf.py"),
            ]
        );
        assert_eq!(
            config.check_evaluated(false).unwrap_err().to_string(),
            "cannot evaluate rst_epilog (conf.py, line 1: unsupported expression): sphinx-ultra \
             reads conf.py without running it, so rst_prolog and rst_epilog must be string \
             literals; set it with -D rst_epilog=... to build without editing conf.py"
        );
        // The native subcommand takes no `-D`: it names the sphinx-build
        // form of the command.
        assert_eq!(
            config.check_evaluated(true).unwrap_err().to_string(),
            "cannot evaluate rst_epilog (conf.py, line 1: unsupported expression): sphinx-ultra \
             reads conf.py without running it, so rst_prolog and rst_epilog must be string \
             literals; run `sphinx-ultra SOURCEDIR OUTPUTDIR -D rst_epilog=...` (`sphinx-ultra \
             build` takes no -D) to build without editing conf.py"
        );
    }

    /// An assignment to an attribute of that name is a binding no `-D`
    /// override replaces ([`Unevaluable::overridable`]): Sphinx 9.1.0
    /// reads it over the override, whether the key's other binding comes
    /// before or after it, at the top level or in a function that declares
    /// the name global (scratch `t17b-fix2/specs/mixed_top_attr_D.json`,
    /// `global_then_attr_D.json`, `attr_then_global_D.json`). So it stands
    /// beside the key's first binding an override replaces, never merged
    /// into it, and a key keeps its first binding of each kind: in one
    /// statement too, which binds the name and the attribute in a chained
    /// assignment, a `for` target, or a one-line body after a header that
    /// binds the name, where Sphinx reads the attribute with and without
    /// the override (`t17b-fix3/specs/chain_local_attr*`,
    /// `chain_global_attr*`, `for_body_attr*`, `for_tuple_attr*`). Its
    /// message offers no `-D`.
    #[test]
    fn an_attribute_binding_stands_beside_the_keys_other_bindings() {
        /// A `conf.py` text, and the bindings left as `(key, line,
        /// overridable)`.
        type Row = (&'static str, &'static [(&'static str, usize, bool)]);
        let rows: [Row; 8] = [
            (
                "x = 'a'\nrst_prolog = f'{x}'\ndef setup(app):\n    app.config.rst_prolog = 'b'\n",
                &[("rst_prolog", 2, true), ("rst_prolog", 4, false)],
            ),
            (
                "def setup(app):\n    global rst_prolog\n    rst_prolog = 'c'\n    \
                 app.config.rst_prolog = 'b'\n",
                &[("rst_prolog", 3, true), ("rst_prolog", 4, false)],
            ),
            (
                "def setup(app):\n    app.config.rst_prolog = 'b'\n    global rst_prolog\n    \
                 rst_prolog = 'c'\n",
                &[("rst_prolog", 2, false), ("rst_prolog", 4, true)],
            ),
            (
                "x = 'a'\ndef inited(app, config):\n    config.rst_epilog = 'a'\n    \
                 config.rst_epilog += 'b'\nrst_epilog = f'{x}'\nrst_epilog += 'c'\n",
                &[("rst_epilog", 3, false), ("rst_epilog", 5, true)],
            ),
            (
                "extensions = []\ndef setup(app):\n    \
                 rst_prolog = app.config.rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", 3, false)],
            ),
            (
                "extensions = []\ndef setup(app):\n    global rst_prolog\n    \
                 rst_prolog = app.config.rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", 4, true), ("rst_prolog", 4, false)],
            ),
            (
                "extensions = []\ndef setup(app):\n    for rst_prolog in ['.. |a| replace:: A\\n']: \
                 app.config.rst_prolog = rst_prolog\n",
                &[("rst_prolog", 3, false)],
            ),
            (
                "extensions = []\ndef setup(app):\n    \
                 for rst_prolog, app.config.rst_prolog in [('x', '.. |a| replace:: A\\n')]: pass\n",
                &[("rst_prolog", 3, false)],
            ),
        ];
        for (content, expected) in rows {
            let p = parse(content);
            let bindings: Vec<(&str, usize, bool)> = p
                .unevaluable_bindings()
                .into_iter()
                .map(|binding| (binding.key, binding.line, binding.overridable))
                .collect();
            assert_eq!(bindings, expected, "{content}");
        }
        let p = parse("def setup(app):\n    app.config.rst_prolog = 'b'\n");
        assert_eq!(
            p.unevaluable().unwrap().to_string(),
            "cannot evaluate rst_prolog (conf.py, line 2: an assignment to an attribute of that \
             name): sphinx-ultra reads conf.py without running it, so rst_prolog and rst_epilog \
             must be string literals; conf.py changes an attribute or item of that name, which \
             a -D rst_prolog=... override does not replace, so edit conf.py"
        );
    }

    /// An item named like the key, its subscript a `str` literal, and a
    /// `setattr` call naming it, bind the key as Sphinx 9.1.0 reads them
    /// (scratch `t17b-fix3/specs/`, each without and with `-D`). Of
    /// Sphinx's configuration, `app.config['rst_prolog']` (which
    /// `Config.__setitem__` sets as an attribute, `config.py:481-482`) and
    /// `setattr(app.config, 'rst_prolog', ...)` are read over any `-D`
    /// override, as an attribute is, and their `del` crashes Sphinx; an
    /// item or a `setattr` of any other object this reader cannot tell
    /// from that configuration, so none of them takes an override
    /// ([`Unevaluable::overridable`]). An item of `globals()` binds the
    /// module's name wherever it runs, and one of `vars()` or `locals()`
    /// at the top level: an override replaces it, and a later literal
    /// does. In a function or a class body, `vars()` and `locals()` are the
    /// body's own namespace, where an item binds nothing. An item whose
    /// subscript names the key otherwise, or names another key, binds
    /// nothing of it. A `del` of an attribute has a reason of its own.
    ///
    /// A class body runs where its `class` statement does, so its item of
    /// `globals()` binds the module's name then, and a later top-level
    /// literal is the value Sphinx reads
    /// (`t17b-rr3/specs/class_globals_then_literal*`); a function's, a
    /// method's included, runs when something calls it, after every
    /// top-level statement.
    ///
    /// Every `setattr(...)` call naming a key, bare or after any `.`, is a
    /// call of the builtin here ([`setattr_keys`]; ledger "Ruling (T19b1
    /// fix round 4, revert item 5)"): the builtin reached through its
    /// module, under any name an import, an assignment or a parameter gives
    /// the module, is read over any override, and with a `bytes` value
    /// crashes Sphinx (`t19b1-review/specs/builtins_setattr*.json`,
    /// `t19b1/fix2/specs/builtins_*`, `t19b1/fix3/specs/sys_modules_*`,
    /// `import_too_*`, `assign_module_*`; `t19b1-rereview-r3/specs/`). A
    /// method named `setattr` of an object of `conf.py`'s own fails closed
    /// with it, a documented divergence: Sphinx 9.1.0 calls the method and
    /// reads the later literal (the rows marked below).
    #[test]
    fn items_and_setattr_calls_bind_as_sphinx_reads_them() {
        /// The bindings left as `(key, line, reason, overridable)`, or what
        /// `rst_prolog` holds when there is none.
        type Expected =
            Result<Option<&'static str>, &'static [(&'static str, usize, &'static str, bool)]>;
        const ITEM: &str = "an assignment to an item of that name";
        const SETATTR: &str = "a setattr call with that name";
        let rows: [(&str, &str, Expected); 36] = [
            (
                "item_setup",
                "def setup(app):\n    app.config['rst_prolog'] = 'b'\n",
                Err(&[("rst_prolog", 2, ITEM, false)]),
            ),
            (
                "item_module",
                "import types\napp = types.SimpleNamespace(config={})\n\
                 app.config['rst_prolog'] = 'b'\n",
                Err(&[("rst_prolog", 3, ITEM, false)]),
            ),
            (
                "an item with an attribute or a subscript after it",
                "import types\nrst_prolog = 'a'\nx = {'rst_prolog': types.SimpleNamespace()}\n\
                 y = {'rst_prolog': [0]}\nx['rst_prolog'].y = 1\ny['rst_prolog'][0] = 1\n",
                Ok(Some("a")),
            ),
            (
                "globals_module",
                "globals()['rst_prolog'] = 'b'\n",
                Err(&[("rst_prolog", 1, ITEM, true)]),
            ),
            (
                "globals_then_literal",
                "globals()['rst_prolog'] = 'x'\nrst_prolog = 'a'\n",
                Ok(Some("a")),
            ),
            (
                "globals_setup",
                "def setup(app):\n    globals()['rst_prolog'] = 'b'\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 2, ITEM, true)]),
            ),
            (
                "globals_class",
                "class C:\n    globals ( ) [\"rst_prolog\"] = 'b'\n",
                Err(&[("rst_prolog", 2, ITEM, true)]),
            ),
            (
                "class_globals_then_literal",
                "class C:\n    globals()['rst_prolog'] = 'x'\nrst_prolog = 'a'\n",
                Ok(Some("a")),
            ),
            (
                "a method's globals() item before a literal",
                "class C:\n    def m(self):\n        globals()['rst_prolog'] = 'x'\n\
                 rst_prolog = 'a'\n",
                Err(&[("rst_prolog", 3, ITEM, true)]),
            ),
            (
                "vars_module",
                "vars()['rst_epilog'] = 'b'\n",
                Err(&[("rst_epilog", 1, ITEM, true)]),
            ),
            (
                "locals_module, parenthesized",
                "(locals())['rst_prolog'] = 'b'\n",
                Err(&[("rst_prolog", 1, ITEM, true)]),
            ),
            (
                "vars_setup",
                "rst_prolog = 'a'\ndef setup(app):\n    vars()['rst_prolog'] = 'b'\n",
                Ok(Some("a")),
            ),
            (
                "vars_class",
                "rst_prolog = 'a'\nclass C:\n    vars()['rst_prolog'] = 'b'\n",
                Ok(Some("a")),
            ),
            (
                "locals_setup",
                "rst_prolog = 'a'\ndef setup(app):\n    locals()['rst_prolog'] = 'b'\n",
                Ok(Some("a")),
            ),
            (
                "setattr_setup",
                "def setup(app):\n    setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 2, SETATTR, false)]),
            ),
            (
                "setattr_module",
                "import types\nns = types.SimpleNamespace()\nsetattr(ns, \"rst_\" 'epilog', 'b')\n",
                Err(&[("rst_epilog", 3, SETATTR, false)]),
            ),
            (
                "a setattr call in a handler",
                "def setup(app):\n    app.connect('config-inited', lambda app, config: \
                 setattr(config, 'rst_epilog', 'b'))\n",
                Err(&[("rst_epilog", 2, SETATTR, false)]),
            ),
            // T17b-41's input fails closed with BASE's configuration error
            // (ledger "Ruling (T19b1 fix round 4, revert item 5)"), a
            // documented divergence: Sphinx 9.1.0 calls the method and reads
            // the later literal, exit 0, or the `-D rst_prolog=...` override
            // (scratch `t17b-rr3/specs/dot_setattr.json`,
            // `dot_setattr_D.json`; `t19b1/specs/dot_setattr_spaced.json`).
            (
                "dot_setattr",
                "class K:\n    def setattr(self, *a): pass\nk = K()\n\
                 k.setattr(k, 'rst_prolog', 1)\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 4, SETATTR, false)]),
            ),
            (
                "a method named setattr, spaced",
                "class K:\n    def setattr(self, *a): pass\nk = K()\n\
                 k . setattr(k, 'rst_prolog', 1)\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 4, SETATTR, false)]),
            ),
            (
                "builtins_setattr",
                "import builtins\ndef setup(app):\n    \
                 builtins.setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 3, SETATTR, false)]),
            ),
            (
                "builtins_setattr, spaced",
                "import builtins\ndef setup(app):\n    \
                 builtins . setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 3, SETATTR, false)]),
            ),
            // The same divergence: Sphinx reads the later literal, exit 0
            // (`t19b1/fix2/specs/builtins_attr_setattr.json`).
            (
                "a method of an attribute named builtins, or of a longer name",
                "class K:\n    def setattr(self, *a): pass\nk = K()\nk.builtins = k\n\
                 mybuiltins = k\nk.builtins.setattr(k, 'rst_prolog', 1)\n\
                 mybuiltins.setattr(k, 'rst_prolog', 1)\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 6, SETATTR, false)]),
            ),
            (
                "builtins_alias_setattr",
                "import builtins as b\ndef setup(app):\n    \
                 b.setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 3, SETATTR, false)]),
            ),
            (
                "builtins_paren_setattr",
                "import builtins\ndef setup(app):\n    \
                 (builtins).setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 3, SETATTR, false)]),
            ),
            (
                "setattr of an item of a name an import binds",
                "import sys\ndef setup(app):\n    \
                 sys.modules['builtins'].setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 3, SETATTR, false)]),
            ),
            (
                "setattr of a name conf.py never binds",
                "def setup(app):\n    foo.setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 2, SETATTR, false)]),
            ),
            (
                "setattr of a name an assignment and an import bind",
                "class K:\n    def setattr(self, *a): pass\nk = K()\nimport builtins as k\n\
                 def setup(app):\n    k.setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 6, SETATTR, false)]),
            ),
            (
                "setattr of a parameter of a def that does not enclose it",
                "def f(k): pass\ndef setup(app):\n    k.setattr(app.config, 'rst_prolog', 'b')\n",
                Err(&[("rst_prolog", 3, SETATTR, false)]),
            ),
            // The same divergence for a name an assignment binds after the
            // call, a chain from such a name, and a parameter of an
            // enclosing `def`: Sphinx reads the later literal, exit 0
            // (`t19b1/fix3/specs/later_assign_setattr.json`,
            // `chain_setattr.json`, `param_setattr.json`,
            // `param_block_setattr.json`).
            (
                "a method of a name an assignment binds after the call",
                "class K:\n    def setattr(self, *a): pass\ndef setup(app):\n    \
                 k.setattr(app.config, 'rst_prolog', 'b')\nk = K()\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 4, SETATTR, false)]),
            ),
            (
                "a method at the end of a chain from a name an assignment binds",
                "class K:\n    def setattr(self, *a): pass\n    def get(self): return self\n\
                 k = K()\nk.items = [k]\nk.items[0].get().setattr(k, 'rst_prolog', 1)\n\
                 (k.items[0]).setattr(k, 'rst_prolog', 1)\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 6, SETATTR, false)]),
            ),
            (
                "a method of a parameter of an enclosing def",
                "def f(self): self.setattr(self, 'rst_prolog', 1)\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 1, SETATTR, false)]),
            ),
            (
                "a method of a parameter of an enclosing def, in a block",
                "class K:\n    def setattr(self, *a): pass\n    def m(self):\n        \
                 self.setattr(self, 'rst_prolog', 1)\nK().m()\nrst_prolog = 'a'\n",
                Err(&[("rst_prolog", 4, SETATTR, false)]),
            ),
            (
                "item_other_key, and setattr of another key or by a name",
                "import types\nrst_prolog = 'a'\nd = {}\nd['html_title'] = 'x'\n\
                 d[b'rst_prolog'] = 1\nns = types.SimpleNamespace()\nname = 'rst_prolog'\n\
                 setattr(ns, 'html_title', 'x')\nsetattr(ns, name, 'x')\n",
                Ok(Some("a")),
            ),
            (
                "del_item_setup",
                "def setup(app):\n    del app.config['rst_prolog']\n",
                Err(&[("rst_prolog", 2, "a del of an item of that name", false)]),
            ),
            (
                "del_globals_module",
                "rst_prolog = 'a'\ndel globals()['rst_prolog']\n",
                Err(&[("rst_prolog", 2, "a del of an item of that name", true)]),
            ),
            (
                "del_attr_setup",
                "def setup(app):\n    del app.config.rst_prolog\n",
                Err(&[("rst_prolog", 2, "a del of an attribute of that name", false)]),
            ),
        ];
        for (name, content, expected) in rows {
            let p = parse(content);
            let bindings: Vec<(&str, usize, &str, bool)> = p
                .unevaluable_bindings()
                .into_iter()
                .map(|binding| {
                    let (key, line) = (binding.key, binding.line);
                    (key, line, binding.reason.as_str(), binding.overridable)
                })
                .collect();
            match expected {
                Err(expected) => assert_eq!(bindings, expected, "{name}"),
                Ok(value) => {
                    assert!(bindings.is_empty(), "{name}: {bindings:?}");
                    assert_eq!(
                        p.conf_namespace.get("rst_prolog"),
                        value
                            .map(|value| serde_json::Value::String(value.to_string()))
                            .as_ref(),
                        "{name}"
                    );
                }
            }
        }
    }

    /// An item named like a key of a plain dict binds no key: at the
    /// module's top level, a plain assignment whose targets are items of
    /// one bare name whose latest binding is a dict literal this reader
    /// evaluated, which no statement since has named (Sphinx 9.1.0 builds
    /// `html_context['source_suffix'] = source_suffix` with exit 0, scratch
    /// tfinal/fix1/item5/ctx_item_suffix.out). Every other shape stays a
    /// binding no override replaces (ruling R10): fail closed.
    #[test]
    fn an_item_of_a_plain_dict_binds_no_key() {
        const ITEM: &str = "an assignment to an item of that name";
        let exempt = [
            "source_suffix = '.rst'\nhtml_context = {'a': 1}\n\
             html_context['source_suffix'] = source_suffix\n",
            "d = {}\nd['a'] = 1\nd['rst_prolog'] = d['rst_epilog'] = 'x'\n",
        ];
        for content in exempt {
            let p = parse(content);
            assert!(p.unevaluable_bindings().is_empty(), "{content}");
        }
        // An attribute and a `setattr` call keep their own reasons.
        let attribute = parse("d = {}\nd.rst_prolog = 'x'\nsetattr(d, 'rst_epilog', 'x')\n");
        let reasons: Vec<(&str, &str)> = attribute
            .unevaluable_bindings()
            .into_iter()
            .map(|binding| (binding.key, binding.reason.as_str()))
            .collect();
        assert_eq!(
            reasons,
            [
                ("rst_prolog", "an assignment to an attribute of that name"),
                ("rst_epilog", "a setattr call with that name"),
            ]
        );
        let fatal: [(&str, &str, usize); 14] = [
            (
                "a name a statement since names otherwise",
                "d = {}\nd.update({'b': 2})\nd['rst_prolog'] = 'x'\n",
                3,
            ),
            ("a call as the base", "d = {}\nf()['rst_prolog'] = 'x'\n", 2),
            (
                "an attribute as the base",
                "d = {}\nd.x['rst_prolog'] = 'x'\n",
                2,
            ),
            ("a name never bound", "d['rst_prolog'] = 'x'\n", 1),
            (
                "a name bound to a list",
                "d = [1]\nd['rst_prolog'] = 'x'\n",
                2,
            ),
            (
                "a name rebound to a call",
                "d = {}\nd = f()\nd['rst_prolog'] = 'x'\n",
                3,
            ),
            (
                "a name rebound by a for",
                "d = {}\nfor d in x: pass\nd['rst_prolog'] = 'x'\n",
                3,
            ),
            (
                "a name rebound by an import",
                "d = {}\nimport m as d\nd['rst_prolog'] = 'x'\n",
                3,
            ),
            (
                "a dict in a block",
                "if x:\n    d = {}\nd['rst_prolog'] = 'x'\n",
                3,
            ),
            (
                "an item in a block",
                "d = {}\nif x:\n    d['rst_prolog'] = 'x'\n",
                3,
            ),
            (
                "an item in a function",
                "d = {}\ndef f():\n    d['rst_prolog'] = 'x'\n",
                3,
            ),
            (
                "a name a function may rebind",
                "def f():\n    global d\n    d = g()\nd = {}\nf()\nd['rst_prolog'] = 'x'\n",
                6,
            ),
            (
                "a reach into the namespace",
                "d = {}\nglobals()['d'] = g\nd['rst_prolog'] = 'x'\n",
                3,
            ),
            (
                "a star import",
                "d = {}\nfrom m import *\nd['rst_prolog'] = 'x'\n",
                3,
            ),
        ];
        for (name, content, line) in fatal {
            let p = parse(content);
            let bindings: Vec<(&str, usize, &str, bool)> = p
                .unevaluable_bindings()
                .into_iter()
                .map(|binding| {
                    let (key, line) = (binding.key, binding.line);
                    (key, line, binding.reason.as_str(), binding.overridable)
                })
                .collect();
            assert_eq!(bindings, [("rst_prolog", line, ITEM, false)], "{name}");
        }
    }

    /// A statement in a `def` or a `class` body binds a local variable or a
    /// class attribute, not the module's name, for every key, unless the
    /// innermost `def` or `class` declares the name `global`: Sphinx 9.1.0
    /// reads no `html_logo` that only a function or a class body assigns,
    /// in a block of its body too, and keeps the module's value over a
    /// later local one (scratch `t17b-rr1/specs/generic_local.json`;
    /// `t19b1/specs/generic_class.json`, `generic_def_block.json`,
    /// `generic_global_other_def.json`, `generic_local_after_top.json`),
    /// but reads the one a `global` declaration binds
    /// (`generic_global.json`, `generic_class_global.json`). A local dict
    /// leaves the module's and the order of its keys, which Sphinx reads
    /// `source_suffix` in (`generic_local_dict.json`). The reader's notices
    /// stay as they were: a statement it cannot read is noticed wherever it
    /// is, a local one too.
    #[test]
    fn a_def_or_class_body_binds_a_key_only_where_it_declares_it_global() {
        let rows: [(&str, &str, Option<&str>); 7] = [
            (
                "generic_local",
                "extensions = []\ndef setup(app):\n    html_logo = 'missing.png'\n",
                None,
            ),
            (
                "generic_global",
                "extensions = []\ndef setup(app):\n    global html_logo\n    \
                 html_logo = 'missing.png'\n",
                Some("missing.png"),
            ),
            (
                "generic_class",
                "extensions = []\nclass C:\n    html_logo = 'missing.png'\n",
                None,
            ),
            (
                "generic_class_global",
                "extensions = []\nclass C:\n    global html_logo\n    html_logo = 'missing.png'\n",
                Some("missing.png"),
            ),
            (
                "generic_def_block",
                "extensions = []\ndef setup(app):\n    if app:\n        html_logo = 'missing.png'\n",
                None,
            ),
            (
                "generic_global_other_def",
                "extensions = []\ndef f():\n    global html_logo\ndef setup(app):\n    \
                 html_logo = 'missing.png'\n",
                None,
            ),
            (
                "generic_local_after_top",
                "extensions = []\nhtml_logo = 'missing.png'\ndef setup(app):\n    \
                 html_logo = 'other.png'\n",
                Some("missing.png"),
            ),
        ];
        for (name, content, expected) in rows {
            let p = parse(content);
            assert_eq!(
                p.conf_namespace
                    .get("html_logo")
                    .and_then(serde_json::Value::as_str),
                expected,
                "{name}"
            );
        }

        let p = parse(
            "extensions = []\n\
             source_suffix = {'.txt': 'restructuredtext', '.rst': 'restructuredtext'}\n\
             def setup(app):\n    source_suffix = {'.rst': 'restructuredtext'}\n",
        );
        let suffixes = p.conf_namespace.get("source_suffix").unwrap();
        assert_eq!(suffixes.as_object().map(serde_json::Map::len), Some(2));
        assert_eq!(p.dict_key_orders["source_suffix"], [".txt", ".rst"]);

        let p = parse(
            "project = 'P'\ndef setup(app):\n    html_logo = 'a.png'\n    \
             html_title = f'{project}'\nclass C:\n    global html_short_title\n",
        );
        let notices: Vec<(usize, &str)> = p
            .warnings()
            .iter()
            .map(|warning| (warning.line, warning.message.as_str()))
            .collect();
        assert_eq!(
            notices,
            [
                (2, "unsupported statement dropped: def setup(app):"),
                (
                    4,
                    "unsupported value for 'html_title' dropped (unsupported expression): \
                     f'{project}'"
                ),
                (5, "unsupported statement dropped: class C:"),
                (6, "unsupported statement dropped: global html_short_title"),
            ]
        );
        assert_eq!(
            Vec::from_iter(p.conf_namespace.keys()),
            ["project"],
            "{:?}",
            p.conf_namespace
        );
    }

    /// An annotated assignment, `name: <annotation> = <value>`, binds
    /// `name` as `name = <value>` does, for every key: Sphinx 9.1.0 reads
    /// `rst_prolog: str = <literal>` and `rst_epilog: 'str' = <literal>`
    /// (scratch `t17b-rr3/specs/ann.json`; `t19b1/specs/ann_epilog.json`),
    /// and warns about the logo `html_logo: <annotation> = <literal>`
    /// names, however its annotation is spelled (`generic_ann.json`,
    /// `generic_ann_complex.json`), but not in a function
    /// (`generic_ann_local.json`). The annotation binds nothing, so the
    /// statement binds the key alone and gets no notice of a dropped
    /// binding (`ann_D.json`), and Sphinx never evaluates it: it compiles
    /// `conf.py` under its own `from __future__ import annotations`
    /// (`SP/sphinx/config.py:3`, `:595`), so a name the annotation reads
    /// need not be bound (`ann_unbound_prolog.json`,
    /// `ann_unbound_generic.json`). A bare annotation binds nothing
    /// (`generic_ann_bare.json`, `ann_bare_prolog.json`) and keeps its
    /// notice, as a one-line compound statement whose keyword reads like a
    /// name before a colon does: a keyword is no name Python binds, but a
    /// soft keyword (`case`) is.
    #[test]
    fn an_annotated_assignment_binds_as_a_plain_one_does() {
        /// A `conf.py` text, the key, what the namespace holds for it, and
        /// the reader's notices as `(line, message)`.
        type Row = (
            &'static str,
            &'static str,
            Option<&'static str>,
            &'static [(usize, &'static str)],
        );
        let rows: [Row; 12] = [
            (
                "extensions = []\nrst_prolog: str = '.. |a| replace:: A\\n'\n",
                "rst_prolog",
                Some(".. |a| replace:: A\n"),
                &[],
            ),
            (
                "extensions = []\nrst_prolog: Undefined = '.. |a| replace:: A\\n'\n",
                "rst_prolog",
                Some(".. |a| replace:: A\n"),
                &[],
            ),
            (
                "extensions = []\nhtml_logo: Undefined = 'missing.png'\n",
                "html_logo",
                Some("missing.png"),
                &[],
            ),
            (
                "extensions = []\nrst_epilog: 'str' = '.. |a| replace:: A\\n'\n",
                "rst_epilog",
                Some(".. |a| replace:: A\n"),
                &[],
            ),
            (
                "extensions = []\nrst_prolog: str\n",
                "rst_prolog",
                None,
                &[(2, "unsupported statement dropped: rst_prolog: str")],
            ),
            (
                "extensions = []\nhtml_logo: str = 'missing.png'\n",
                "html_logo",
                Some("missing.png"),
                &[],
            ),
            (
                "extensions = []\nhtml_static_path: list[str] = []\n\
                 html_logo: \"dict[str, 'a=b:c']\" = 'missing.png'\n",
                "html_logo",
                Some("missing.png"),
                &[],
            ),
            (
                "extensions = []\nhtml_logo: str\n",
                "html_logo",
                None,
                &[(2, "unsupported statement dropped: html_logo: str")],
            ),
            (
                "extensions = []\ndef setup(app):\n    html_logo: str = 'missing.png'\n",
                "html_logo",
                None,
                &[(2, "unsupported statement dropped: def setup(app):")],
            ),
            // Neither branch runs (`t19b1/specs/kw_else.json`,
            // `kw_except.json`), and neither keyword is a name.
            (
                "x = 1\nif x:\n    pass\nelse: html_logo = 'missing.png'\n",
                "else",
                None,
                &[
                    (2, "unsupported statement dropped: if x:"),
                    (3, "unsupported statement dropped: pass"),
                    (
                        4,
                        "unsupported statement dropped: else: html_logo = 'missing.png'",
                    ),
                ],
            ),
            (
                "try:\n    pass\nexcept: html_logo = 'missing.png'\n",
                "except",
                None,
                &[
                    (1, "unsupported statement dropped: try:"),
                    (2, "unsupported statement dropped: pass"),
                    (
                        3,
                        "unsupported statement dropped: except: html_logo = 'missing.png'",
                    ),
                ],
            ),
            // A soft keyword is a name before an annotation: `case` starts
            // a clause only in a `match` block (`t19b1/fix1/out/grammar.out`).
            ("extensions = []\ncase: str = 'x'\n", "case", Some("x"), &[]),
        ];
        for (content, key, value, notices) in rows {
            let p = parse(content);
            assert_eq!(p.unevaluable(), None, "{content}");
            assert_eq!(
                p.conf_namespace
                    .get(key)
                    .and_then(serde_json::Value::as_str),
                value,
                "{content}"
            );
            let got: Vec<(usize, &str)> = p
                .warnings()
                .iter()
                .map(|warning| (warning.line, warning.message.as_str()))
                .collect();
            assert_eq!(got, notices, "{content}");
        }
        let p = parse("extensions = []\nhtml_static_path: list[str] = []\n");
        assert_eq!(
            p.conf_namespace.get("html_static_path"),
            Some(&serde_json::json!([]))
        );
    }

    /// The reader keeps the Python type of the literal the namespace holds
    /// for every key ([`PythonConfigParser::literal_type`]), which its JSON
    /// form cannot always tell: a tuple `exclude_patterns` is an array, as
    /// a list is, and a `bytes` `project` reads as the `str` of its bytes.
    /// Sphinx 9.1.0 keeps the tuple and the `bytes`: it warns about the
    /// tuple's type, then cannot join it to the `templates_path` list
    /// (`find_files`, `SP/sphinx/environment/__init__.py:490-494`), and its
    /// type check warns about the `bytes`, then fails on it (scratch
    /// `t19b1/specs/types_*`). The type follows the namespace: a later
    /// assignment replaces it, and an assignment the reader drops or a
    /// function's local one leaves both as they were.
    #[test]
    fn every_key_keeps_its_literal_python_type() {
        let rows: [(&str, &str, Option<&str>); 9] = [
            (
                "exclude_patterns = ('_build',)\n",
                "exclude_patterns",
                Some("tuple"),
            ),
            (
                "exclude_patterns = ['_build']\n",
                "exclude_patterns",
                Some("list"),
            ),
            ("project = b'Docs'\n", "project", Some("bytes")),
            (
                "exclude_patterns = ('_build',)\nexclude_patterns = ['_build']\n",
                "exclude_patterns",
                Some("list"),
            ),
            (
                "exclude_patterns = ('_build',)\ndef setup(app):\n    \
                 exclude_patterns = ['_build']\n",
                "exclude_patterns",
                Some("tuple"),
            ),
            (
                "version = '1'\nexclude_patterns = ('_build',)\n\
                 exclude_patterns = [f'_build{version}']\n",
                "exclude_patterns",
                Some("tuple"),
            ),
            ("html_logo: str = 'logo.png'\n", "html_logo", Some("str")),
            ("rst_prolog = b''\n", "rst_prolog", Some("bytes")),
            ("rst_prolog = b''\ndel rst_prolog\n", "rst_prolog", None),
        ];
        for (content, key, expected) in rows {
            let p = parse(content);
            assert_eq!(p.literal_type(key), expected, "{content}");
        }
        let p = parse(
            "numfig = True\nnumfig_secnum_depth = 2\nintersphinx_timeout = 1.5\n\
             math_numsep = None\nhtml_context = {'a': 1}\nrst_epilog = ('x',)\n",
        );
        let types: Vec<Option<&str>> = [
            "numfig",
            "numfig_secnum_depth",
            "intersphinx_timeout",
            "math_numsep",
            "html_context",
            "rst_epilog",
            "unset",
        ]
        .into_iter()
        .map(|key| p.literal_type(key))
        .collect();
        assert_eq!(
            types,
            [
                Some("bool"),
                Some("int"),
                Some("float"),
                Some("NoneType"),
                Some("dict"),
                Some("tuple"),
                None
            ]
        );
        // The value the namespace holds is as before: the tuple is an
        // array, the `bytes` the `str` of its bytes.
        let p = parse("exclude_patterns = ('_build',)\nproject = b'Docs'\n");
        assert_eq!(
            p.conf_namespace.get("exclude_patterns"),
            Some(&serde_json::json!(["_build"]))
        );
        assert_eq!(
            p.conf_namespace.get("project"),
            Some(&serde_json::json!("Docs"))
        );
    }

    /// A `def` or a `class` binds its own name, which this reader drops: a
    /// one-line one whose body binds a key of [`MUST_EVALUATE`] gets the
    /// notice a multi-line one gets, with or without the `-D` override
    /// that lifts the configuration error (Sphinx 9.1.0 builds either way,
    /// scratch `t17b-rr3/specs/def_oneline_globals*`). A `def` named like
    /// the key binds nothing else, and gets none.
    #[test]
    fn a_one_line_def_or_class_is_noticed_for_its_own_name() {
        for (content, notice) in [
            (
                "extensions = []\ndef setup(app): globals()['rst_prolog'] = \
                 '.. |a| replace:: A\\n'\n",
                Some(
                    "unsupported statement dropped: def setup(app): \
                     globals()['rst_prolog'] = '.. |a| replace:: …",
                ),
            ),
            (
                "class C: globals()['rst_epilog'] = 'x'\n",
                Some("unsupported statement dropped: class C: globals()['rst_epilog'] = 'x'"),
            ),
            ("def rst_prolog(): pass\n", None),
        ] {
            let p = parse(content);
            assert!(p.unevaluable().is_some(), "{content}");
            let line = p.unevaluable().unwrap().line;
            let notices: Vec<&str> = p
                .warnings()
                .iter()
                .filter(|warning| warning.line == line)
                .map(|warning| warning.message.as_str())
                .collect();
            assert_eq!(notices, Vec::from_iter(notice), "{content}");
        }
    }

    /// A line of simple statements joined by `;` holds as many statements,
    /// each read on its own at the line's number (ledger "Ruling (T19b1
    /// fix round 4, `;`-joined statements)"): an import is skipped, an
    /// assignment binds its name or gets its notice, a `global` statement
    /// declares its names for the statements after it, and a trailing `;`
    /// adds nothing. Sphinx 9.1.0 reads the key after an import or an
    /// assignment, and before an import (scratch
    /// `t19b1c/semi_import_prolog.json`, `semi_generic.json`,
    /// `semi_assign_prolog.json`, `semi_prolog_then_import.json`;
    /// `t19b1/fix4/specs/semi_*`). A `;` in a string splits nothing, nor
    /// does one in an f-string's replacement field, whatever the field
    /// nests, and a compound statement's one-line body, a `case` clause's
    /// among them, stays one statement, read as before.
    #[test]
    fn semicolon_joined_statements_are_read_one_by_one() {
        /// A label, a `conf.py` text, what the namespace holds for some
        /// names (as JSON), the binding of a key the reader cannot evaluate
        /// as `(key, line, reason)`, and the reader's notices as
        /// `(line, message)`.
        type Row = (
            &'static str,
            &'static str,
            &'static [(&'static str, Option<&'static str>)],
            Option<(&'static str, usize, &'static str)>,
            &'static [(usize, &'static str)],
        );
        const PROLOG: Option<&str> = Some("\".. |a| replace:: A\\n\"");
        const BLOCK: &str = "an assignment inside a block";
        let rows: [Row; 31] = [
            (
                "semi_import_prolog",
                "extensions = []\nimport os; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", PROLOG)],
                None,
                &[],
            ),
            (
                "semi_generic",
                "extensions = []\nimport os; html_logo = 'missing.png'\n",
                &[("html_logo", Some("\"missing.png\""))],
                None,
                &[],
            ),
            (
                "semi_assign_prolog",
                "extensions = []\nx = 1; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", Some("1")), ("rst_prolog", PROLOG)],
                None,
                &[],
            ),
            (
                "semi_prolog_then_import",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; import os\n",
                &[("rst_prolog", PROLOG)],
                None,
                &[],
            ),
            (
                "a `;` in a string",
                "rst_prolog = 'a; b'\n",
                &[("rst_prolog", Some("\"a; b\""))],
                None,
                &[],
            ),
            (
                "a trailing `;`",
                "rst_prolog = 'a';\n",
                &[("rst_prolog", Some("\"a\""))],
                None,
                &[],
            ),
            // A colon before the `;` that opens no one-line body: a dict's,
            // an annotation's, a lambda's.
            (
                "a dict before a `;`",
                "html_context = {'a': 1}; html_logo = 'missing.png'\n",
                &[
                    ("html_context", Some("{\"a\":1}")),
                    ("html_logo", Some("\"missing.png\"")),
                ],
                None,
                &[],
            ),
            (
                "an annotated assignment before a `;`",
                "html_logo: str = 'missing.png'; x = 1\n",
                &[("html_logo", Some("\"missing.png\"")), ("x", Some("1"))],
                None,
                &[],
            ),
            (
                "a lambda before a `;`",
                "f = lambda: 1; html_logo = 'missing.png'\n",
                &[("f", None), ("html_logo", Some("\"missing.png\""))],
                None,
                &[(
                    1,
                    "unsupported value for 'f' dropped (unsupported expression): lambda: 1",
                )],
            ),
            (
                "every statement of the line is read or noticed",
                "x = 1; print(x); html_title = f'{x}'\n",
                &[("x", Some("1")), ("html_title", None)],
                None,
                &[
                    (1, "unsupported statement dropped: print(x)"),
                    (
                        1,
                        "unsupported value for 'html_title' dropped (unsupported expression): \
                         f'{x}'",
                    ),
                ],
            ),
            (
                "a global statement before an assignment",
                "def setup(app):\n    global html_logo; html_logo = 'missing.png'\n",
                &[("html_logo", Some("\"missing.png\""))],
                None,
                &[
                    (1, "unsupported statement dropped: def setup(app):"),
                    (2, "unsupported statement dropped: global html_logo"),
                ],
            ),
            // A compound statement's one-line body stays one statement, read
            // as before: a key it binds fails closed, its other bindings are
            // dropped with the notice. Sphinx runs the body (scratch
            // `t19b1/fix4/specs/semi_if_oneline.json`, `semi_def_oneline.json`,
            // `semi_class_oneline.json`, `semi_case_oneline.json`).
            (
                "a one-line if body",
                "x = 1\nif x: rst_prolog = 'a'; y = 2\n",
                &[("x", Some("1")), ("y", None)],
                Some(("rst_prolog", 2, BLOCK)),
                &[(
                    2,
                    "unsupported statement dropped: if x: rst_prolog = 'a'; y = 2",
                )],
            ),
            (
                "a one-line def body",
                "rst_prolog = 'a'\ndef f(): rst_prolog = 'x'; y = 1\n",
                &[("rst_prolog", Some("\"a\"")), ("y", None)],
                None,
                &[(
                    2,
                    "unsupported statement dropped: def f(): rst_prolog = 'x'; y = 1",
                )],
            ),
            (
                "a one-line class body",
                "class C: x = 1; html_logo = 'missing.png'\n",
                &[("x", None), ("html_logo", None)],
                None,
                &[(
                    1,
                    "unsupported statement dropped: class C: x = 1; html_logo = 'missing.png'",
                )],
            ),
            (
                "a one-line case body",
                "x = 'a'\nmatch x:\n    case 'a': rst_prolog = 'b'; y = 1\n",
                &[("y", None)],
                Some(("rst_prolog", 3, BLOCK)),
                &[
                    (2, "unsupported statement dropped: match x:"),
                    (
                        3,
                        "unsupported statement dropped: case 'a': rst_prolog = 'b'; y = 1",
                    ),
                ],
            ),
            // A line Python rejects (no row Python runs: a `SyntaxError`,
            // which Sphinx stops on, exit 2) stays one statement, read as
            // before, so its key fails closed as it did (scratch
            // `t19b1/fix4/specs/semi_empty.json`, `semi_compound_after.json`,
            // `semi_keyword_after.json`): an empty statement, a compound
            // statement after a `;`, a keyword no statement starts with.
            (
                "an empty statement between `;`s",
                "x = 1;; rst_prolog = 'a'\n",
                &[("x", None)],
                Some(("rst_prolog", 1, "an assignment it cannot evaluate")),
                &[(1, "unsupported statement dropped: x = 1;; rst_prolog = 'a'")],
            ),
            (
                "a compound statement after a `;`",
                "rst_prolog = 'a'; if rst_prolog: y = 1\n",
                &[("rst_prolog", None), ("y", None)],
                Some(("rst_prolog", 1, "an assignment it cannot evaluate")),
                &[(
                    1,
                    "unsupported statement dropped: rst_prolog = 'a'; if rst_prolog: y = 1",
                )],
            ),
            (
                "a keyword no statement starts with, after a `;`",
                "rst_prolog = 'a'; if x\n",
                &[("rst_prolog", None)],
                Some(("rst_prolog", 1, "trailing expression")),
                &[],
            ),
            // A `;` in an f-string's replacement field, in a string or an
            // f-string the field nests (PEP 701) or in its format spec,
            // splits nothing: the line stays one statement (ledger "Ruling
            // (T19b1 round-4 minor 2, ...)"), whose scans end the f-string
            // where Python does, so a key that only the nested string's
            // text names binds nothing (ledger "Ruling (T19b1b concern 4
            // ...)"). A `;` after the f-string splits the line: `{{` and `}}`
            // are literal braces, a format spec's quote is literal text, and
            // a field's comment and line continuation are skipped. Sphinx
            // 9.1.0 binds each key a row binds, and none that only a string's
            // text names (scratch `t19b1-rereview-r4/specs/r4_fstring_*`,
            // `t19b1/fix5/specs/fstring_*`; `t19b1b/fix2/specs/r4_*`, outputs
            // in `t19b1b/fix2/out/probes-*.out`).
            (
                "r4_fstring_nested_prolog",
                "extensions = []\nx = f\"{\"a; rst_prolog = '.. |a| replace:: A\\n'\"}\"\n",
                &[("x", None), ("rst_prolog", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{\"a; rst_prolog = '.. |a| replace:: A\\n'\"}\"",
                )],
            ),
            (
                "r4_fstring_nested_generic",
                "extensions = []\nx = f\"{\"a; html_logo = 'missing.png'\"}\"\n",
                &[("x", None), ("html_logo", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{\"a; html_logo = 'missing.png'\"}\"",
                )],
            ),
            (
                "a `;` in an f-string a replacement field nests",
                "x = f\"{f\"{1}; rst_prolog = '.. |a| replace:: A\\n'\"}\"\n",
                &[("x", None), ("rst_prolog", None)],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{f\"{1}; rst_prolog = '.. |a| replace:: A\\n'\"}\"",
                )],
            ),
            (
                "a `;` in a string a format spec's field nests",
                "x = f\"{1:{\";\"}>3}\"; html_logo = 'missing.png'\n",
                &[("x", None), ("html_logo", Some("\"missing.png\""))],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{1:{\";\"}>3}\"",
                )],
            ),
            (
                "a triple-quoted f-string nesting its own quotes, then a `;`",
                "x = f\"\"\"a\"{\"\"\"b; html_logo = 'missing.png'\"\"\"}\"\"\"; y = 1\n",
                &[("x", None), ("html_logo", None), ("y", Some("1"))],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"\"\"a\"{\"\"\"b; html_logo = 'missing.png'\"\"\"}\"\"\"",
                )],
            ),
            (
                "an f-string's literal braces, then a `;`",
                "x = f\"{{a; b}}\"; html_logo = 'missing.png'\n",
                &[("x", None), ("html_logo", Some("\"missing.png\""))],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{{a; b}}\"",
                )],
            ),
            (
                "a brace pair split across two f-strings",
                "x = f\"{{\"; html_logo = 'missing.png'; y = f\"}}\"\n",
                &[
                    ("x", None),
                    ("html_logo", Some("\"missing.png\"")),
                    ("y", None),
                ],
                None,
                &[
                    (
                        1,
                        "unsupported value for 'x' dropped (unsupported expression): f\"{{\"",
                    ),
                    (
                        1,
                        "unsupported value for 'y' dropped (unsupported expression): f\"}}\"",
                    ),
                ],
            ),
            (
                "a colon in a replacement field's string, then a `;`",
                "x = f\"{\"a: b\"}\"; html_logo = 'missing.png'\n",
                &[("x", None), ("html_logo", Some("\"missing.png\""))],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{\"a: b\"}\"",
                )],
            ),
            (
                "a quote in a format spec, then a `;`",
                "x = f\"{1:'>3}\"; html_logo = 'missing.png'\n",
                &[("x", None), ("html_logo", Some("\"missing.png\""))],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{1:'>3}\"",
                )],
            ),
            (
                "a comment and a continued line in a replacement field, then a `;`",
                "x = f\"\"\"{1 + \\\n 2 # a \"; html_logo = 'missing.png'\n}\"\"\"; y = 1\n",
                &[("x", None), ("html_logo", None), ("y", Some("1"))],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"\"\"{1 + \\\n 2 # a \"; html_logo = 'missing.png'\n}\"\"\"",
                )],
            ),
            (
                "a backslash before a replacement field's brace, in a raw f-string",
                "x = Rf\"\\{\"a; html_logo = 'missing.png'\"}\"\n",
                &[("x", None), ("html_logo", None)],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     Rf\"\\{\"a; html_logo = 'missing.png'\"}\"",
                )],
            ),
            (
                "a keyword right before a string's quote is no prefix",
                "x = 1 if\"{\"else 2; html_logo = 'missing.png'\n",
                &[("x", None), ("html_logo", Some("\"missing.png\""))],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (trailing expression): 1 if\"{\"else 2",
                )],
            ),
            // A quote a field nests, then a `;`, and a string on the next
            // line: `logical_statements` ends the line where Python does, so
            // the next line's string is a statement of its own, and the
            // prolog is the first line's literal alone, as Sphinx 9.1.0 reads
            // it (scratch `t19b1/fix5/specs/fstring_misjoined_concat_prolog.json`:
            // `|a|` defined, `|b|` not; ledger "Ruling (T19b1 round-5 concern
            // 2 ...)").
            (
                "a quote a field nests, then a `;` and a string on the next line",
                "x = f\"{\"'\"}\"; rst_prolog = '.. |a| replace:: A\\n'\n'.. |b| replace:: B\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    1,
                    "unsupported value for 'x' dropped (unsupported expression): \
                         f\"{\"'\"}\"",
                )],
            ),
        ];
        for (label, content, names, unevaluable, notices) in rows {
            let p = parse(content);
            for (name, value) in names {
                let held = p.conf_namespace.get(*name).map(ToString::to_string);
                assert_eq!(held.as_deref(), *value, "{label}: {name}");
            }
            let binding = p
                .unevaluable()
                .map(|binding| (binding.key, binding.line, binding.reason.as_str()));
            assert_eq!(binding, unevaluable, "{label}");
            let got: Vec<(usize, String)> = p
                .warnings()
                .iter()
                .map(|warning| (warning.line, warning.message.clone()))
                .collect();
            assert_eq!(got, one_line_each(notices), "{label}");
        }
    }

    /// The split's string scan follows f-strings nested in replacement
    /// fields as deep as CPython 3.12.2 compiles them, 149 (scratch
    /// `t19b1/fix5/out/fstring-edges2.out`), and gives up past
    /// [`MAX_FSTRING_NESTING`] levels, so a line nesting deeper stays one
    /// statement instead of exhausting the stack. Not a `conf.py` row:
    /// Python rejects the deeper line (too many nested f-strings).
    #[test]
    fn the_split_follows_nested_fstrings_to_a_bound() {
        let nested = |depth: usize| {
            format!(
                "y = 1; x = {}1{}",
                "f\"{".repeat(depth),
                "}\"".repeat(depth)
            )
        };
        let deep = nested(149);
        assert_eq!(simple_statements(&deep), ["y = 1", &deep[7..]]);
        let deeper = nested(100_000);
        assert_eq!(simple_statements(&deeper), [deeper.as_str()]);
    }

    /// [`logical_statements`] ends strings, comments and logical lines
    /// where CPython 3.12.2's tokenizer ends them, through PEP 701
    /// f-strings: a `#` in a string a replacement field nests starts no
    /// comment, a quote nested there pairs with no quote outside the
    /// f-string, and a field spans physical lines and holds comments, in a
    /// single-quoted f-string too, past a line break that ends its format
    /// spec. Each row's lines are CPython's logical lines (scratch
    /// `t19b1b/out/cpython-ls-rows.out`, by `t19b1b/py/ls_rows_check.py`),
    /// and each statement's text is its source, with the comments outside
    /// literals stripped.
    #[test]
    fn logical_lines_end_where_cpython_ends_them_through_fstrings() {
        /// A label, a `conf.py` text, and its logical statements as
        /// `(first line, text)`.
        type Row = (&'static str, &'static str, &'static [(usize, &'static str)]);
        const EXTENSIONS: (usize, &str) = (1, "extensions = []");
        let rows: [Row; 10] = [
            (
                "fstring_hash_prolog",
                "extensions = []\nx = f\"{\"#\"}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[
                    EXTENSIONS,
                    (2, "x = f\"{\"#\"}\"; rst_prolog = '.. |a| replace:: A\\n'"),
                ],
            ),
            (
                "fstring_misjoined_prolog",
                "extensions = []\nx = f\"{\"'\"}\"; y = 1\nrst_prolog = '.. |a| replace:: A\\n'\n\
                 z = 'q'\n",
                &[
                    EXTENSIONS,
                    (2, "x = f\"{\"'\"}\"; y = 1"),
                    (3, "rst_prolog = '.. |a| replace:: A\\n'"),
                    (4, "z = 'q'"),
                ],
            ),
            (
                "fstring_misjoined_concat_prolog",
                "extensions = []\nx = f\"{\"'\"}\"; rst_prolog = '.. |a| replace:: A\\n'\n\
                 '.. |b| replace:: B\\n'\n",
                &[
                    EXTENSIONS,
                    (2, "x = f\"{\"'\"}\"; rst_prolog = '.. |a| replace:: A\\n'"),
                    (3, "'.. |b| replace:: B\\n'"),
                ],
            ),
            (
                "r5_guard_import_semi_prolog",
                "extensions = []\nimport os; rst_prolog = '.. |a| replace:: A\\n'; \
                 x = f\"{\"'\"}\"\ny = 1\n",
                &[
                    EXTENSIONS,
                    (
                        2,
                        "import os; rst_prolog = '.. |a| replace:: A\\n'; x = f\"{\"'\"}\"",
                    ),
                    (3, "y = 1"),
                ],
            ),
            // A call spread over lines in a field, a comment on each line
            // holding the f-string's quote or a brace.
            (
                "call_lines_semi_prolog",
                "extensions = []\nx = f\"{max(1,  # one \"\n        2,  # two }\n        \
                 3)  # three {\n}\"; rst_prolog = '.. |a| replace:: A\\n'\ny = 'q'\n",
                &[
                    EXTENSIONS,
                    (
                        2,
                        "x = f\"{max(1,  # one \"\n        2,  # two }\n        \
                         3)  # three {\n}\"; rst_prolog = '.. |a| replace:: A\\n'",
                    ),
                    (6, "y = 'q'"),
                ],
            ),
            (
                "call_lines_next_prolog",
                "extensions = []\ntitle = f\"v{'.'.join(map(str, (  # \"parts\n    \
                 1,  # major }\n    2,  # minor '\n)))}\"\nrst_prolog = '.. |a| replace:: A\\n'\n",
                &[
                    EXTENSIONS,
                    (
                        2,
                        "title = f\"v{'.'.join(map(str, (  # \"parts\n    \
                         1,  # major }\n    2,  # minor '\n)))}\"",
                    ),
                    (6, "rst_prolog = '.. |a| replace:: A\\n'"),
                ],
            ),
            (
                "r5_field_comment_quote_prolog",
                "extensions = []\nx = f\"{1 # \"\n}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[
                    EXTENSIONS,
                    (
                        2,
                        "x = f\"{1 # \"\n}\"; rst_prolog = '.. |a| replace:: A\\n'",
                    ),
                ],
            ),
            // A line break ends a single-quoted f-string's format spec; the
            // field goes on, a comment's `}` closing nothing.
            (
                "spec_nl_comment_brace_prolog",
                "extensions = []\nx = f\"{1:\n# c }\n}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[
                    EXTENSIONS,
                    (
                        2,
                        "x = f\"{1:\n# c }\n}\"; rst_prolog = '.. |a| replace:: A\\n'",
                    ),
                ],
            ),
            (
                "spec_nl_next_line_prolog",
                "extensions = []\nx = f\"{1:\n}\"\nrst_prolog = '.. |a| replace:: A\\n'\n",
                &[
                    EXTENSIONS,
                    (2, "x = f\"{1:\n}\""),
                    (4, "rst_prolog = '.. |a| replace:: A\\n'"),
                ],
            ),
            // Text that is no ASCII, outside literals too.
            (
                "a name that is no ASCII",
                "é = f\"{\"#\"}\"; ü = 1  # ß\n",
                &[(1, "é = f\"{\"#\"}\"; ü = 1  ")],
            ),
        ];
        for (label, content, expected) in rows {
            let statements = logical_statements(content);
            let got: Vec<(usize, &str)> = statements
                .iter()
                .map(|(line, text)| (*line, text.as_str()))
                .collect();
            assert_eq!(got, expected, "{label}");
        }
    }

    /// The statements after a PEP 701 f-string read as Sphinx 9.1.0 reads
    /// them (ledger "Ruling (T19b1 round-5 concern 2 ...)", "(T19b1
    /// round-5 minor ...)", "(T19b1 round-5 concern 1 ...)"): on the same
    /// line after a `;` and on the lines after it, whatever a `#` or a
    /// quote in a string a replacement field nests, a field that spans
    /// lines and holds comments, or a line break that ends a single-quoted
    /// f-string's format spec. Sphinx binds each value a row pins, the
    /// prolog's included (scratch `t19b1/fix5/specs/fstring_hash_prolog`,
    /// `fstring_misjoined_*`, `fstring_spec_line_break*`;
    /// `t19b1-rereview-r5/specs/r5_field_comment_quote_prolog`,
    /// `r5_guard_*`; `t19b1b/specs/call_lines_*`, `spec_*`; outputs in
    /// `t19b1b/out/probes-*.out`).
    ///
    /// In the last twelve rows a scan of the statement that holds the
    /// f-string must read past it as Python does ([`skip_string`]; ledger
    /// "Ruling (T19b1b concern 4 ...)"), one row for each scan: an
    /// assignment expression, an assignment's `=` and a target's names, an
    /// annotation's colon and the one target before it
    /// ([`reads_as_one_target`]), a `setattr` call and a call's arguments,
    /// a header's colon, a `for` header's `in`, a `with` header's `as` and
    /// its target, a lambda ([`has_lambda`]), and a `case` guard before a
    /// one-line body. Sphinx 9.1.0 builds each of the twelve with the
    /// prolog. This reader reads the prolog in three of them (a `;` line
    /// it now splits, twice, and a prolog an earlier line binds). In the
    /// other nine it finds a binding it cannot evaluate (an assignment
    /// expression, a chained or tuple assignment, a block, a `for` or a
    /// `with` target, a `setattr` call), and the row pins the
    /// configuration error, which the same statement gets without the
    /// nested quote ([`unevaluable_prolog_or_epilog_fails_the_parse`];
    /// scratch `t19b1b/fix2/specs/ctl_*`): the key fails closed, where the
    /// build went on without the prolog before (scratch
    /// `t19b1b/fix2/specs/oos_*`, `fix2_*`; outputs in
    /// `t19b1b/fix2/out/probes-*.out`).
    #[test]
    fn statements_after_a_pep_701_fstring_read_as_sphinx_reads_them() {
        /// A label, a `conf.py` text, what the namespace holds for some
        /// names (as JSON), the binding of a key the reader cannot evaluate
        /// as `(key, line, reason)`, and the reader's notices as
        /// `(line, message)`.
        type Row = (
            &'static str,
            &'static str,
            &'static [(&'static str, Option<&'static str>)],
            Option<(&'static str, usize, &'static str)>,
            &'static [(usize, &'static str)],
        );
        const PROLOG: Option<&str> = Some("\".. |a| replace:: A\\n\"");
        const LOGO: Option<&str> = Some("\"missing.png\"");
        const X_NESTED_QUOTE: (usize, &str) = (
            2,
            "unsupported value for 'x' dropped (unsupported expression): f\"{\"'\"}\"",
        );
        const X_SPEC_LINE_BREAK: (usize, &str) = (
            2,
            "unsupported value for 'x' dropped (unsupported expression): f\"{1:\n}\"",
        );
        const X_CALL_LINES: (usize, &str) = (
            2,
            "unsupported value for 'x' dropped (unsupported expression): \
             f\"{max(1,  # one \"\n        2,  # two }\n        3)  # three {…",
        );
        let rows: [Row; 34] = [
            // A `#` in a string a field nests.
            (
                "fstring_hash_prolog",
                "extensions = []\nx = f\"{\"#\"}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{\"#\"}\"",
                )],
            ),
            // A quote a field nests, then the line's statements and the
            // next lines'.
            (
                "fstring_misjoined_prolog",
                "extensions = []\nx = f\"{\"'\"}\"; y = 1\nrst_prolog = '.. |a| replace:: A\\n'\n\
                 z = 'q'\n",
                &[
                    ("x", None),
                    ("y", Some("1")),
                    ("rst_prolog", PROLOG),
                    ("z", Some("\"q\"")),
                ],
                None,
                &[X_NESTED_QUOTE],
            ),
            (
                "fstring_misjoined_concat_prolog",
                "extensions = []\nx = f\"{\"'\"}\"; rst_prolog = '.. |a| replace:: A\\n'\n\
                 '.. |b| replace:: B\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[X_NESTED_QUOTE],
            ),
            (
                "fstring_misjoined_generic",
                "extensions = []\nx = f\"{\"'\"}\"; y = 1\nhtml_logo = 'missing.png'\nz = 'q'\n",
                &[
                    ("x", None),
                    ("y", Some("1")),
                    ("html_logo", LOGO),
                    ("z", Some("\"q\"")),
                ],
                None,
                &[X_NESTED_QUOTE],
            ),
            // A field spread over lines, a comment on each.
            (
                "call_lines_semi_prolog",
                "extensions = []\nx = f\"{max(1,  # one \"\n        2,  # two }\n        \
                 3)  # three {\n}\"; rst_prolog = '.. |a| replace:: A\\n'\ny = 'q'\n",
                &[("x", None), ("rst_prolog", PROLOG), ("y", Some("\"q\""))],
                None,
                &[X_CALL_LINES],
            ),
            (
                "call_lines_semi_generic",
                "extensions = []\nx = f\"{max(1,  # one \"\n        2,  # two }\n        \
                 3)  # three {\n}\"; html_logo = 'missing.png'\ny = 'q'\n",
                &[("x", None), ("html_logo", LOGO), ("y", Some("\"q\""))],
                None,
                &[X_CALL_LINES],
            ),
            (
                "call_lines_next_prolog",
                "extensions = []\ntitle = f\"v{'.'.join(map(str, (  # \"parts\n    \
                 1,  # major }\n    2,  # minor '\n)))}\"\nrst_prolog = '.. |a| replace:: A\\n'\n",
                &[("title", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'title' dropped (unsupported expression): \
                     f\"v{'.'.join(map(str, (  # \"parts\n    1,  # major }\n    2,  …",
                )],
            ),
            (
                "r5_field_comment_quote_prolog",
                "extensions = []\nx = f\"{1 # \"\n}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{1 # \"\n}\"",
                )],
            ),
            // A `;` before a quote a field nests; the line after it.
            (
                "r5_guard_import_semi_prolog",
                "extensions = []\nimport os; rst_prolog = '.. |a| replace:: A\\n'; \
                 x = f\"{\"'\"}\"\ny = 1\n",
                &[("rst_prolog", PROLOG), ("x", None), ("y", Some("1"))],
                None,
                &[X_NESTED_QUOTE],
            ),
            (
                "r5_guard_import_semi_generic",
                "extensions = []\nimport os; html_logo = 'missing.png'; x = f\"{\"'\"}\"\ny = 1\n",
                &[("html_logo", LOGO), ("x", None), ("y", Some("1"))],
                None,
                &[X_NESTED_QUOTE],
            ),
            (
                "r5_guard_after_semi_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{\"'\"}\"\ny = 1\n",
                &[("rst_prolog", PROLOG), ("x", None), ("y", Some("1"))],
                None,
                &[X_NESTED_QUOTE],
            ),
            (
                "r5_guard_after_semi_prolog_str",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{\"'\"}\"\n\
                 y = 'z'\n",
                &[("rst_prolog", PROLOG), ("x", None), ("y", Some("\"z\""))],
                None,
                &[X_NESTED_QUOTE],
            ),
            (
                "r5_guard_after_semi_generic",
                "extensions = []\nhtml_logo = 'missing.png'; x = f\"{\"'\"}\"\ny = 1\n",
                &[("html_logo", LOGO), ("x", None), ("y", Some("1"))],
                None,
                &[X_NESTED_QUOTE],
            ),
            // A line break ends a single-quoted f-string's format spec, and
            // the field goes on to its `}`: past blanks, a comment (whose
            // `}` closes nothing) or a field.
            (
                "fstring_spec_line_break",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{1:\n}\"\n",
                &[("rst_prolog", PROLOG), ("x", None)],
                None,
                &[X_SPEC_LINE_BREAK],
            ),
            (
                "fstring_spec_line_break_generic",
                "extensions = []\nhtml_logo = 'missing.png'; x = f\"{1:\n}\"\n",
                &[("html_logo", LOGO), ("x", None)],
                None,
                &[X_SPEC_LINE_BREAK],
            ),
            (
                "spec_nl_next_line_prolog",
                "extensions = []\nx = f\"{1:\n}\"\nrst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[X_SPEC_LINE_BREAK],
            ),
            (
                "spec_nl_comment_brace_prolog",
                "extensions = []\nx = f\"{1:\n# c }\n}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{1:\n# c }\n}\"",
                )],
            ),
            (
                "spec_nl_field_prolog",
                "extensions = []\nx = f\"{1:\n{\"3\"}}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{1:\n{\"3\"}}\"",
                )],
            ),
            (
                "spec_field_nl_prolog",
                "extensions = []\nx = f\"{1:{2}\n}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{1:{2}\n}\"",
                )],
            ),
            (
                "spec_nl_blank_prolog",
                "extensions = []\nx = f\"{1:\n\n   }\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{1:\n\n   }\"",
                )],
            ),
            (
                "spec_text_nl_prolog",
                "extensions = []\nx = f\"{1:>3\n }\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{1:>3\n }\"",
                )],
            ),
            (
                "spec_nl_blanks_continuation_prolog",
                "extensions = []\nx = f\"{1:\n\t\x0c\\\n}\"; \
                 rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{1:\n\t\x0c\\\n}\"",
                )],
            ),
            // The prolog in the f-string's own statement. An assignment
            // expression after it, in its list, and a chained assignment
            // after a subscript it is the key of: the configuration error.
            (
                "oos_walrus_after_nested_quote_prolog",
                "extensions = []\nx = [f\"{\"'\"}\",\
                 \n     (rst_prolog := '.. |a| replace:: A\\n')]\n",
                &[("x", None), ("rst_prolog", None)],
                Some(("rst_prolog", 2, "an assignment expression")),
                &[(
                    2,
                    "unsupported statement dropped: \
                     x = [f\"{\"'\"}\",\n     (rst_prolog := '.. |a| replace:: A\\n')]",
                )],
            ),
            (
                "oos_subscript_nested_quote_prolog",
                "extensions = []\nx = {}\nx[f\"{\"'\"}\"] = rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", Some("{}")), ("rst_prolog", None)],
                Some(("rst_prolog", 3, "an assignment it cannot evaluate")),
                &[(
                    3,
                    "unsupported statement dropped: \
                     x[f\"{\"'\"}\"] = rst_prolog = '.. |a| replace:: A\\n'",
                )],
            ),
            // A subscript's nested `]:[` is no annotation's colon, so the
            // tuple target holds the prolog.
            (
                "fix2_annotation_colon_prolog",
                "extensions = []\nx = {}\nx[f\"{\"]:[\"}\"], rst_prolog = 1, \
                 '.. |a| replace:: A\\n'\n",
                &[("x", Some("{}")), ("rst_prolog", None)],
                Some(("rst_prolog", 3, "an assignment it cannot evaluate")),
                &[(
                    3,
                    "unsupported statement dropped: \
                     x[f\"{\"]:[\"}\"], rst_prolog = 1, '.. |a| replace:: A\\n'",
                )],
            ),
            // The subscript closes, so the annotated assignment is one
            // statement of the `;` line, and the prolog another.
            (
                "fix2_past_bracket_prolog",
                "extensions = []\nx = {}\nx[f\"{\"'\"}\"]: str = 'a'; \
                 rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", Some("{}")), ("rst_prolog", PROLOG)],
                None,
                &[(
                    3,
                    "unsupported statement dropped: x[f\"{\"'\"}\"]: str = 'a'",
                )],
            ),
            // A `setattr` call after the f-string, and one whose first
            // argument holds it: `setup(app)` sets the prolog.
            (
                "fix2_setattr_keys_prolog",
                "extensions = []\ndef setup(app):\n    x = [f\"{\"'\"}\", \
                 setattr(app.config, 'rst_prolog', '.. |a| replace:: A\\n')]\n",
                &[("x", None), ("rst_prolog", None)],
                Some(("rst_prolog", 3, "a setattr call with that name")),
                &[
                    (2, "unsupported statement dropped: def setup(app):"),
                    (
                        3,
                        "unsupported statement dropped: \
                         x = [f\"{\"'\"}\", setattr(app.config, 'rst_prolog', '.. |a| rep…",
                    ),
                ],
            ),
            (
                "fix2_call_arguments_prolog",
                "extensions = []\ndef setup(app):\n    \
                 setattr(app.config if f\"{\"'\"}\" else app, 'rst_prolog', \
                 '.. |a| replace:: A\\n')\n",
                &[("rst_prolog", None)],
                Some(("rst_prolog", 3, "a setattr call with that name")),
                &[(2, "unsupported statement dropped: def setup(app):")],
            ),
            // A header's colon after the f-string: the one-line body binds
            // the prolog in a block.
            (
                "fix2_compound_header_prolog",
                "extensions = []\nif f\"{\"'\"}\": rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", None)],
                Some(("rst_prolog", 2, "an assignment inside a block")),
                &[],
            ),
            // A `for` target's subscript nests `] in [`: the target holds
            // the prolog.
            (
                "fix2_for_target_prolog",
                "extensions = []\nx = {}\nfor x[f\"{\"] in [\"}\"], rst_prolog in \
                 [(1, '.. |a| replace:: A\\n')]: pass\n",
                &[("x", Some("{}")), ("rst_prolog", None)],
                Some(("rst_prolog", 3, "a for target")),
                &[(
                    3,
                    "unsupported statement dropped: \
                     for x[f\"{\"] in [\"}\"], rst_prolog in [(1, '.. |a| replace:: A…",
                )],
            ),
            // A `with` header's `as` after the f-string, and its list
            // target holding one.
            (
                "fix2_as_targets_as_prolog",
                "extensions = []\nfrom contextlib import nullcontext\n\
                 with nullcontext(f\"{\"'\"}\" and '.. |a| replace:: A\\n') as rst_prolog, \
                 nullcontext(f\"{\"'\"}\"): pass\n",
                &[("rst_prolog", None)],
                Some(("rst_prolog", 3, "a with target")),
                &[],
            ),
            (
                "fix2_as_targets_target_prolog",
                "extensions = []\nfrom contextlib import nullcontext\nd = {}\n\
                 with nullcontext([f\"{\"[\"}\", '.. |a| replace:: A\\n']) as \
                 [d[f\"{\"]\"}\"], rst_prolog]: pass\n",
                &[("d", Some("{}")), ("rst_prolog", None)],
                Some(("rst_prolog", 4, "a with target")),
                &[(
                    4,
                    "unsupported statement dropped: \
                     with nullcontext([f\"{\"[\"}\", '.. |a| replace:: A\\n']) as [d[f…",
                )],
            ),
            // A lambda after the f-string: its colon opens no one-line body,
            // so the `;` line splits.
            (
                "fix2_has_lambda_prolog",
                "extensions = []\nx = f\"{\"'\"}\" if 1 else lambda: 1; \
                 rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("x", None), ("rst_prolog", PROLOG)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{\"'\"}\" if 1 else lambda: 1",
                )],
            ),
            // A `case` guard's nested `"rst_prolog"` is a string, which the
            // one-line body's target does not bind.
            (
                "fix2_target_bindings_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'\nmatch 'a':\n    \
                 case 'a' if f\"{\"rst_prolog\"}\": x = 1\n",
                &[("rst_prolog", PROLOG), ("x", None)],
                None,
                &[
                    (3, "unsupported statement dropped: match 'a':"),
                    (
                        4,
                        "unsupported statement dropped: case 'a' if f\"{\"rst_prolog\"}\": x = 1",
                    ),
                ],
            ),
        ];
        for (label, content, names, unevaluable, notices) in rows {
            let p = parse(content);
            for (name, value) in names {
                let held = p.conf_namespace.get(*name).map(ToString::to_string);
                assert_eq!(held.as_deref(), *value, "{label}: {name}");
            }
            let binding = p
                .unevaluable()
                .map(|binding| (binding.key, binding.line, binding.reason.as_str()));
            assert_eq!(binding, unevaluable, "{label}");
            let got: Vec<(usize, String)> = p
                .warnings()
                .iter()
                .map(|warning| (warning.line, warning.message.clone()))
                .collect();
            assert_eq!(got, one_line_each(notices), "{label}");
        }
    }

    /// A statement holding an f-string the scan cannot end ([`skip_literal`])
    /// stays whole, read as before this reader knew f-strings: in each of
    /// the first twenty rows below, a key of [`MUST_EVALUATE`] bound before
    /// or after the f-string fails closed, and any other key reads as it
    /// did. Not `conf.py` rows: Python rejects each text with a
    /// `SyntaxError` (a lone `}`, a line break in a single-quoted
    /// f-string's text, no closing quote, a field's unmatched bracket, a
    /// backslash or an unended comment in a field, the f-string's quote in
    /// its format spec, text after a line break that ended a format spec,
    /// nesting past [`MAX_FSTRING_NESTING`]), and Sphinx 9.1.0 stops with
    /// exit 2 (scratch `t19b1b/out/cpython-specs.out`,
    /// `t19b1b/rows/run-rejected.out`; `t19b1/fix5/specs/fstring_lone_brace`,
    /// `t19b1b/specs/rej_*`, outputs in `t19b1b/out/probes-*.out`).
    ///
    /// The twenty-first row is the twentieth's text with the prolog bound
    /// after the f-string. Past the literal it cannot end, the join strips
    /// what it reads as a comment, and in the text that is left each scan
    /// of the statement ends the f-string where [`simple_statements`]' scan
    /// does ([`skip_string`]). The statement stays whole and the key fails
    /// closed, where the build went on without the prolog while those scans
    /// knew no f-string (scratch `t19b1b/fix2/specs/rej_guard_prolog`,
    /// outputs in `t19b1b/fix2/out/probes-c1-*.out`).
    ///
    /// The last five rows are texts Python rejects for a reason the scan
    /// does not check, so it reads the f-string through, ending it where a
    /// valid one would end (ledger "Ruling (T19b1b concern 2 ...)"): fields
    /// nested in format specs deeper than CPython's three, 150 nested
    /// f-strings (CPython compiles 149), a `=` field (compile's
    /// `ValueError`) or an empty field after a line break that ended a
    /// format spec, and a raw line break in a string nested in a field
    /// whose spec a line break ends. The f-string's statement is dropped
    /// with its notice and the key beside it is read as written, as a
    /// statement that raises is read on its own line (ledger "Ruling
    /// (T19b1 round-4 minor 1 ...)"), where Sphinx stops with exit 2
    /// (scratch `t19b1b/fix2/specs/rv_*`, `fix1_*`,
    /// `rej_nested_nl_spec_prolog`; outputs in
    /// `t19b1b/fix2/out/probes-*.out`; CPython's errors in
    /// `t19b1b/fix2/out/cpython-rejected.out`).
    #[test]
    fn a_statement_holding_an_fstring_the_scan_cannot_end_stays_whole() {
        /// A label, a text, what the namespace holds for some names (as
        /// JSON), the binding of a key the reader cannot evaluate as `(key,
        /// line, reason)`, and the reader's notices as `(line, message)`.
        type Row = (
            &'static str,
            &'static str,
            &'static [(&'static str, Option<&'static str>)],
            Option<(&'static str, usize, &'static str)>,
            &'static [(usize, &'static str)],
        );
        const CANNOT: Option<(&str, usize, &str)> =
            Some(("rst_prolog", 2, "an assignment it cannot evaluate"));
        const PROLOG: Option<&str> = Some("\".. |a| replace:: A\\n\"");
        // 150 nested f-strings, one more than CPython 3.12.2 compiles.
        static FNEST150: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
            format!(
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = {}1{}\n",
                "f\"{".repeat(150),
                "}\"".repeat(150)
            )
        });
        let rows: [Row; 26] = [
            (
                "fstring_lone_brace",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{x}}\"\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     rst_prolog = '.. |a| replace:: A\\n'; x = f\"{x}}\"",
                )],
            ),
            (
                "rej_lone_brace_after_prolog",
                "extensions = []\nx = f\"{x}}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     x = f\"{x}}\"; rst_prolog = '.. |a| replace:: A\\n'",
                )],
            ),
            (
                "rej_lone_brace_generic",
                "extensions = []\nx = f\"{x}}\"; html_logo = 'missing.png'\n",
                &[("html_logo", None), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{x}}\"; html_logo = 'missing.png'",
                )],
            ),
            // The f-string ends as it did, at its closing quote, so the next
            // line is a statement of its own.
            (
                "rej_lone_brace_next_line_generic",
                "extensions = []\nx = f\"{x}}\"\nhtml_logo = 'missing.png'\n",
                &[("html_logo", Some("\"missing.png\"")), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{x}}\"",
                )],
            ),
            (
                "rej_text_nl_before_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"a\nb\"\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     rst_prolog = '.. |a| replace:: A\\n'; x = f\"a\nb\"",
                )],
            ),
            (
                "rej_text_nl_after_prolog",
                "extensions = []\nx = f\"a\nb\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     x = f\"a\nb\"; rst_prolog = '.. |a| replace:: A\\n'",
                )],
            ),
            (
                "rej_text_nl_generic",
                "extensions = []\nx = f\"a\nb\"; html_logo = 'missing.png'\n",
                &[("html_logo", None), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"a\nb\"; html_logo = 'missing.png'",
                )],
            ),
            (
                "rej_eof_before_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"a",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     rst_prolog = '.. |a| replace:: A\\n'; x = f\"a",
                )],
            ),
            (
                "rej_bracket_before_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{(1}\"\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     rst_prolog = '.. |a| replace:: A\\n'; x = f\"{(1}\"",
                )],
            ),
            (
                "rej_bracket_after_prolog",
                "extensions = []\nx = f\"{(1}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     x = f\"{(1}\"; rst_prolog = '.. |a| replace:: A\\n'",
                )],
            ),
            (
                "rej_bracket_generic",
                "extensions = []\nx = f\"{(1}\"; html_logo = 'missing.png'\n",
                &[("html_logo", None), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{(1}\"; html_logo = 'missing.png'",
                )],
            ),
            (
                "rej_backslash_after_prolog",
                "extensions = []\nx = f\"{x\\}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     x = f\"{x\\}\"; rst_prolog = '.. |a| replace:: A\\n'",
                )],
            ),
            (
                "rej_backslash_generic",
                "extensions = []\nx = f\"{x\\}\"; html_logo = 'missing.png'\n",
                &[("html_logo", None), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{x\\}\"; html_logo = 'missing.png'",
                )],
            ),
            (
                "rej_comment_eof_before_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{1 # c",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     rst_prolog = '.. |a| replace:: A\\n'; x = f\"{1 # c",
                )],
            ),
            (
                "rej_spec_quote_before_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f'{1:'>10}'\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     rst_prolog = '.. |a| replace:: A\\n'; x = f'{1:'>10}'",
                )],
            ),
            (
                "rej_spec_quote_generic",
                "extensions = []\nx = f'{1:'>10}'; html_logo = 'missing.png'\n",
                &[("html_logo", None), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f'{1:'>10}'; html_logo = 'missing.png'",
                )],
            ),
            (
                "rej_lone_brace_nested_quote_generic",
                "extensions = []\nx = f\"{\"'\"}}\"; html_logo = 'missing.png'\n",
                &[("html_logo", None), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{\"'\"}}\"; html_logo = 'missing.png'",
                )],
            ),
            // Text after a line break that ended a format spec, which
            // CPython's parser rejects there (`t19b1b/out/spec-tail.out`).
            (
                "rej_spec_break_text_before_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{1:\n>3}\"\n",
                &[("rst_prolog", None), ("x", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     rst_prolog = '.. |a| replace:: A\\n'; x = f\"{1:\n>3}\"",
                )],
            ),
            (
                "rej_spec_break_text_generic",
                "extensions = []\nhtml_logo = 'missing.png'; x = f\"{1:\n>3}\"\n",
                &[("html_logo", None), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'html_logo' dropped (trailing expression): \
                     'missing.png'; x = f\"{1:\n>3}\"",
                )],
            ),
            // The f-string's text after the escaped brace holds a field and a
            // format spec a line break ends, then text the parser rejects:
            // the scan cannot end it, and past `fr'\{'` the join reads
            // `#}}':` as a comment and strips it. `simple_statements`' scan,
            // which reads the stripped text as one f-string, would split the
            // last line's `;`: the line-break guard keeps the statement
            // whole (`t19b1b/specs/rej_guard_generic`).
            (
                "rej_guard_generic",
                "extensions = []\nx = fr'\\{'{1 #}}':\n:>'! \n  }'\n\
                 y = 1; html_logo = 'missing.png'\n",
                &[("html_logo", None), ("x", None), ("y", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     fr'\\{'{1 \n:>'! \n  }'\ny = 1; html_logo = 'missing.png'",
                )],
            ),
            // The same text with the prolog on its last line. Each scan of
            // the statement ends the f-string in the text the join left, as
            // `simple_statements`' scan does (`skip_string`), so the last
            // line's `=` is the statement's and the key fails closed, where
            // the build went on without the prolog before (scratch
            // `t19b1b/fix2/specs/rej_guard_prolog`).
            (
                "rej_guard_prolog",
                "extensions = []\nx = fr'\\{'{1 #}}':\n:>'! \n  }'\n\
                 y = 1; rst_prolog = '.. |a| replace:: A\\n'\n",
                &[("rst_prolog", None), ("x", None), ("y", None)],
                CANNOT,
                &[(
                    2,
                    "unsupported statement dropped: \
                     x = fr'\\{'{1 \n:>'! \n  }'\ny = 1; rst_prolog = '.. |a| replace…",
                )],
            ),
            // Texts the scan reads through (ledger "Ruling (T19b1b concern 2
            // ...)"), one per kind: the f-string's statement is dropped with
            // its notice, and the prolog before it is read.
            (
                "rv_spec_nesting_3_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{1:{2:{3:{4}}}}\"\n",
                &[("rst_prolog", PROLOG), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{1:{2:{3:{4}}}}\"",
                )],
            ),
            (
                "fix1_fnest150_before_prolog",
                FNEST150.as_str(),
                &[("rst_prolog", PROLOG), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{f\"{f\"{f\"{f\"{f\"{f\"{f\"{f\"{f\"{\
                     f\"{f\"{f\"{f\"{f\"{f\"{f\"{f\"{f\"{f\"{…",
                )],
            ),
            (
                "rv_spec_break_debug_field_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{1:\n{2=}}\"\n",
                &[("rst_prolog", PROLOG), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{1:\n{2=}}\"",
                )],
            ),
            (
                "fix1_spec_break_empty_field_before_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{1:\n{}}\"\n",
                &[("rst_prolog", PROLOG), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): f\"{1:\n{}}\"",
                )],
            ),
            (
                "rej_nested_nl_spec_prolog",
                "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{'a\nb':>3\n}\"\n",
                &[("rst_prolog", PROLOG), ("x", None)],
                None,
                &[(
                    2,
                    "unsupported value for 'x' dropped (unsupported expression): \
                     f\"{'a\nb':>3\n}\"",
                )],
            ),
        ];
        for (label, content, names, unevaluable, notices) in rows {
            let p = parse(content);
            for (name, value) in names {
                let held = p.conf_namespace.get(*name).map(ToString::to_string);
                assert_eq!(held.as_deref(), *value, "{label}: {name}");
            }
            let binding = p
                .unevaluable()
                .map(|binding| (binding.key, binding.line, binding.reason.as_str()));
            assert_eq!(binding, unevaluable, "{label}");
            let got: Vec<(usize, String)> = p
                .warnings()
                .iter()
                .map(|warning| (warning.line, warning.message.clone()))
                .collect();
            assert_eq!(got, one_line_each(notices), "{label}");
        }

        // Nesting past the bound, before and after the key, and for
        // another key (`t19b1b/specs/rej_deep_*`).
        let deep = format!(
            "{}1{}",
            "f\"{".repeat(MAX_FSTRING_NESTING + 1),
            "}\"".repeat(MAX_FSTRING_NESTING + 1)
        );
        let prolog = "rst_prolog = '.. |a| replace:: A\\n'";
        for (content, binding) in [
            (format!("{prolog}; x = {deep}\n"), CANNOT),
            (format!("x = {deep}; {prolog}\n"), CANNOT),
            (format!("x = {deep}; html_logo = 'missing.png'\n"), None),
        ] {
            let p = parse(&format!("extensions = []\n{content}"));
            assert_eq!(p.conf_namespace.get("rst_prolog"), None);
            assert_eq!(p.conf_namespace.get("html_logo"), None);
            let got = p
                .unevaluable()
                .map(|binding| (binding.key, binding.line, binding.reason.as_str()));
            assert_eq!(got, binding);
            let lines: Vec<usize> = p.warnings().iter().map(|warning| warning.line).collect();
            assert_eq!(lines, [2]);
        }
    }

    /// The conf.py reader's string literals, as CPython 3.12.2 compiles
    /// them (scratch `t17b-fix1/esc/cpython.out`, through the locked core
    /// profile): every escape of a `str` and a `bytes` literal, a raw
    /// literal's kept backslashes, implicit concatenation of a raw and a
    /// plain literal, and the literals CPython rejects. A `bytes` value
    /// reads as the `str` of its bytes' Latin-1 code points. Two values
    /// CPython gives fail here instead: a `\N{...}` escape (this crate has
    /// no Unicode name table) and a lone surrogate (a `String` holds none).
    #[test]
    fn string_literals_read_as_cpython_compiles_them() {
        let rows: [(&str, Result<&str, &str>, &str); 46] = [
            ("'a\\\nb'", Ok("ab"), "str"),
            (
                "\"\"\"\\\n.. |a| replace:: A\n\"\"\"",
                Ok(".. |a| replace:: A\n"),
                "str",
            ),
            ("'\\a\\b\\f\\v'", Ok("\u{7}\u{8}\u{c}\u{b}"), "str"),
            ("'\\n\\r\\t\\\\\\'\\\"'", Ok("\n\r\t\\'\""), "str"),
            ("'\\0'", Ok("\0"), "str"),
            ("'\\12'", Ok("\n"), "str"),
            ("'\\123'", Ok("S"), "str"),
            ("'\\1234'", Ok("S4"), "str"),
            ("'\\400'", Ok("\u{100}"), "str"),
            ("'\\777'", Ok("\u{1ff}"), "str"),
            ("'\\8'", Ok("\\8"), "str"),
            ("'\\9'", Ok("\\9"), "str"),
            ("'\\d'", Ok("\\d"), "str"),
            ("'\\q'", Ok("\\q"), "str"),
            ("'\\x41'", Ok("A"), "str"),
            ("'\\x4'", Err("truncated \\xXX escape"), ""),
            ("'\\xg1'", Err("truncated \\xXX escape"), ""),
            ("'\\xE9'", Ok("\u{e9}"), "str"),
            ("'\\u0041'", Ok("A"), "str"),
            ("'\\u004'", Err("truncated \\uXXXX escape"), ""),
            ("'\\u00e9x'", Ok("\u{e9}x"), "str"),
            ("'\\U00000041'", Ok("A"), "str"),
            ("'\\U0001F600'", Ok("\u{1f600}"), "str"),
            ("'\\U00110000'", Err("illegal Unicode character"), ""),
            ("'\\U0000004'", Err("truncated \\UXXXXXXXX escape"), ""),
            ("'\\N{BULLET}'", Err("a \\N{...} escape"), ""),
            ("'\\ud800'", Err("a lone surrogate"), ""),
            ("r'\\n'", Ok("\\n"), "str"),
            ("r'\\''", Ok("\\'"), "str"),
            ("R'\\x41'", Ok("\\x41"), "str"),
            ("r'a\\\nb'", Ok("a\\\nb"), "str"),
            ("'a' r'\\b'", Ok("a\\b"), "str"),
            ("r'\\b' '\\b'", Ok("\\b\u{8}"), "str"),
            ("b'\\x41'", Ok("A"), "bytes"),
            ("b'\\u0041'", Ok("\\u0041"), "bytes"),
            ("b'\\777'", Ok("\u{ff}"), "bytes"),
            ("b'\\N{BULLET}'", Ok("\\N{BULLET}"), "bytes"),
            ("b'\\a'", Ok("\u{7}"), "bytes"),
            ("rb'\\x41'", Ok("\\x41"), "bytes"),
            ("b'\\xff'", Ok("\u{ff}"), "bytes"),
            (
                "b'a' 'b'",
                Err("cannot mix bytes and nonbytes literals"),
                "",
            ),
            (
                "b'\u{e9}'",
                Err("bytes can only contain ASCII literal characters"),
                "",
            ),
            ("'\\\r\nb'", Ok("b"), "str"),
            ("'a\nb'", Err("unterminated string literal"), ""),
            ("u'\\x41'", Ok("A"), "str"),
            ("'\\x41\\\nx'", Ok("Ax"), "str"),
        ];
        for (src, expected, type_name) in rows {
            let got = parse_python_literal_typed(src);
            match expected {
                Ok(value) => assert_eq!(
                    got,
                    Ok((serde_json::Value::String(value.to_string()), type_name)),
                    "{src:?}"
                ),
                Err(reason) => assert_eq!(got, Err(reason.to_string()), "{src:?}"),
            }
        }

        // What CPython rejects or this reader cannot hold is any other
        // key's drop warning, as before.
        let p = parse("project = '\\x4'\n");
        assert_eq!(p.conf_namespace.get("project"), None);
        assert_eq!(
            p.warnings()[0].message,
            "unsupported value for 'project' dropped (truncated \\xXX escape): '\\x4'"
        );
    }

    #[test]
    fn a_conf_py_without_numfig_keeps_the_defaults() {
        let p = parse("project = 'Docs'\n");
        let config = p
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();

        assert!(!config.numfig);
        assert_eq!(config.numfig_secnum_depth, 1);
        assert_eq!(config.numfig_format["figure"], "Fig. %s");
    }

    /// conf.py side of `check_confval_types` for the two `int | None` keys
    /// (panel fix round B, [18]): an int or `None` is taken as is; any
    /// other literal is recorded with its python type name for
    /// `BuildConfig::validate` to report, and the key stays unset.
    #[test]
    fn a_mistyped_none_default_int_key_in_conf_py_is_recorded_not_coerced() {
        let p = parse(
            "maximum_signature_line_length = '88'\n\
             python_maximum_signature_line_length = 42\n",
        );
        let config = p.extract_configuration().unwrap();
        assert_eq!(config.maximum_signature_line_length, None);
        assert_eq!(config.python_maximum_signature_line_length, Some(42));
        let build = config.to_build_config().unwrap();
        assert_eq!(build.maximum_signature_line_length, None);
        assert_eq!(
            build.validate(),
            vec![
                "The config value `maximum_signature_line_length' has type `str'; expected \
                 `NoneType' or `int'."
                    .to_string()
            ]
        );

        for (literal, type_name) in [
            ("88.0", "float"),
            ("True", "bool"),
            ("[88]", "list"),
            ("{'a': 1}", "dict"),
        ] {
            let p = parse(&format!(
                "python_maximum_signature_line_length = {literal}\n"
            ));
            let config = p.extract_configuration().unwrap();
            assert_eq!(
                config.python_maximum_signature_line_length, None,
                "{literal}"
            );
            assert_eq!(
                mistyped(&config),
                vec![(
                    "python_maximum_signature_line_length".to_string(),
                    type_name.to_string()
                )],
                "{literal}"
            );
        }

        // `None` and an absent key are the same thing, and neither is a
        // mismatch.
        let p = parse("maximum_signature_line_length = None\n");
        let config = p.extract_configuration().unwrap();
        assert_eq!(config.maximum_signature_line_length, None);
        assert_eq!(mistyped(&config), []);
    }

    /// `source_encoding` is a standard key: read from conf.py, handed to
    /// the build configuration, and never dropped into `custom_configs`.
    #[test]
    fn source_encoding_is_read_from_conf_py() {
        let p = parse("source_encoding = 'latin-1'\n");
        let config = p.extract_configuration().unwrap();
        assert_eq!(config.source_encoding.as_deref(), Some("latin-1"));
        assert!(!config.custom_configs.contains_key("source_encoding"));
        assert_eq!(config.to_build_config().unwrap().source_encoding, "latin-1");

        let p = parse("project = 'x'\n");
        let config = p.extract_configuration().unwrap();
        assert_eq!(config.source_encoding, None);
        assert_eq!(
            config.to_build_config().unwrap().source_encoding,
            "utf-8-sig"
        );
    }

    /// `keep_warnings` is a standard key (`config.py:261`): read from
    /// conf.py into the build configuration, never into `custom_configs`;
    /// unset, it keeps Sphinx's `False`.
    #[test]
    fn keep_warnings_is_read_from_conf_py() {
        let p = parse("keep_warnings = True\n");
        let config = p.extract_configuration().unwrap();
        assert!(!config.custom_configs.contains_key("keep_warnings"));
        assert!(config.to_build_config().unwrap().keep_warnings);

        let p = parse("keep_warnings = False\n");
        let config = p.extract_configuration().unwrap();
        assert!(!config.to_build_config().unwrap().keep_warnings);

        let p = parse("project = 'x'\n");
        let config = p.extract_configuration().unwrap();
        assert!(!config.to_build_config().unwrap().keep_warnings);
    }

    /// `trim_doctest_flags` is a standard key (`config.py:267`): read from
    /// conf.py into the build configuration, never into `custom_configs`;
    /// unset, it keeps Sphinx's `True`.
    #[test]
    fn trim_doctest_flags_is_read_from_conf_py() {
        let p = parse("trim_doctest_flags = False\n");
        let config = p.extract_configuration().unwrap();
        assert!(!config.custom_configs.contains_key("trim_doctest_flags"));
        assert!(!config.to_build_config().unwrap().trim_doctest_flags);

        let p = parse("trim_doctest_flags = True\n");
        let config = p.extract_configuration().unwrap();
        assert!(config.to_build_config().unwrap().trim_doctest_flags);

        let p = parse("project = 'x'\n");
        let config = p.extract_configuration().unwrap();
        assert!(config.to_build_config().unwrap().trim_doctest_flags);
    }

    /// The smart-quotes keys are standard keys (`config.py:289-295`): read
    /// from conf.py into the build configuration, never into
    /// `custom_configs`. Only `smartquotes = False` turns smart quotes off:
    /// Sphinx tests the value with `is False`
    /// (`SP/sphinx/transforms/__init__.py:389`), so `0`, `None` and `''`
    /// keep them on, as an unset key does. A `smartquotes_excludes` dict is
    /// read key by key with `.get(key, [])`, so a key it leaves out
    /// excludes nothing, and each value as `in` tests it: a list or a
    /// tuple by its names, a string as a string, a dict by its keys.
    //
    // oracle (Sphinx 9.1.0, [SQ] S2 `probe_conftypes.out`): with
    //   `smartquotes = 0`, `None` or `''` in conf.py, `"Hi" -- it's` is
    //   educated, as it is unset. The values' `in`: `settings_for`'s test.
    #[test]
    fn smartquotes_keys_are_read_from_conf_py() {
        use crate::config::{ExcludedNames, SmartquotesExcludes};

        let build = |source: &str| {
            parse(source)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap()
        };
        assert!(!build("smartquotes = False\n").smartquotes);
        for on in [
            "smartquotes = True\n",
            "smartquotes = 0\n",
            "smartquotes = None\n",
            "smartquotes = ''\n",
            "project = 'x'\n",
        ] {
            assert!(build(on).smartquotes, "{on:?}");
        }

        let config = parse(
            "smartquotes_action = 'qe'\n\
             smartquotes_excludes = {'builders': ['dummy', 'man'], 'other': ['x']}\n",
        )
        .extract_configuration()
        .unwrap();
        for key in ["smartquotes_action", "smartquotes_excludes"] {
            assert!(!config.custom_configs.contains_key(key), "{key}");
        }
        let built = config.to_build_config().unwrap();
        assert_eq!(built.smartquotes_action, "qe");
        let names = |values: &[&str]| {
            ExcludedNames::Names(values.iter().map(|value| value.to_string()).collect())
        };
        assert_eq!(
            built.smartquotes_excludes,
            SmartquotesExcludes {
                languages: ExcludedNames::default(),
                builders: names(&["dummy", "man"]),
                not_a_dict: None,
            }
        );
        assert!(!parse("smartquotes = 1\n")
            .extract_configuration()
            .unwrap()
            .custom_configs
            .contains_key("smartquotes"));

        let unset = build("project = 'x'\n");
        assert_eq!(unset.smartquotes_action, "qDe");
        assert_eq!(unset.smartquotes_excludes, SmartquotesExcludes::default());
        assert_eq!(
            build("smartquotes_excludes = {'languages': 'ja', 'builders': ('html',)}\n")
                .smartquotes_excludes,
            SmartquotesExcludes {
                languages: ExcludedNames::Text("ja".to_string()),
                builders: names(&["html"]),
                not_a_dict: None,
            }
        );
        // A key's value `in` cannot search keeps its type, and a value
        // that is no dict its own, for the crash Sphinx 9.1.0 meets
        // (`S/t19b8b/specs/sq/`, `out/sq_*.out`).
        let not_iterable = |type_name: &str| ExcludedNames::NotIterable {
            not_iterable: type_name.to_string(),
        };
        assert_eq!(
            build("smartquotes_excludes = {'builders': {'html': 1}, 'languages': None}\n")
                .smartquotes_excludes,
            SmartquotesExcludes {
                languages: not_iterable("NoneType"),
                builders: names(&["html"]),
                not_a_dict: None,
            }
        );
        assert_eq!(
            build("smartquotes_excludes = {'builders': True, 'languages': 1.5}\n")
                .smartquotes_excludes,
            SmartquotesExcludes {
                languages: not_iterable("float"),
                builders: not_iterable("bool"),
                not_a_dict: None,
            }
        );
        for (value, type_name) in [
            ("['html']", "list"),
            ("('html',)", "tuple"),
            ("'x'", "str"),
            ("None", "NoneType"),
            ("1", "int"),
        ] {
            assert_eq!(
                build(&format!("smartquotes_excludes = {value}\n")).smartquotes_excludes,
                SmartquotesExcludes {
                    not_a_dict: Some(type_name.to_string()),
                    ..SmartquotesExcludes::empty()
                },
                "{value}"
            );
        }
        // A value the reader cannot evaluate is dropped, with its notice,
        // as any other key's: no crash is made up for it.
        assert_eq!(
            build("smartquotes_excludes = make()\n").smartquotes_excludes,
            SmartquotesExcludes::default()
        );
    }

    /// A `-D smartquotes_excludes.<key>` override goes into the dict
    /// conf.py assigned, whose other key stays (with none, it starts an
    /// empty one: `config::tests::smartquotes_keys_take_sphinxs_override_grammar`).
    //
    // oracle (Sphinx 9.1.0, `-b html`, wave 5a T16b fix round 1, scratch
    //   `t16bf/probe_excludes.out`): with `language = 'ja'` and
    //   `smartquotes_excludes = {'languages': ['ja'], 'builders': []}`,
    //   `-D smartquotes_excludes.builders=man` leaves `"Hi" -- it's`.
    #[test]
    fn a_dotted_excludes_override_keeps_the_conf_py_dict() {
        use crate::config::{ExcludedNames, SmartquotesExcludes};

        let mut config = parse(
            "language = 'ja'\n\
             smartquotes_excludes = {'languages': ['ja'], 'builders': []}\n",
        )
        .extract_configuration()
        .unwrap()
        .to_build_config()
        .unwrap();
        assert!(config
            .apply_override("smartquotes_excludes.builders", "man")
            .unwrap()
            .is_none());
        assert_eq!(
            config.smartquotes_excludes,
            SmartquotesExcludes {
                languages: ExcludedNames::Names(vec!["ja".to_string()]),
                builders: ExcludedNames::Text("man".to_string()),
                not_a_dict: None,
            }
        );
        assert_eq!(
            config.conf_values.get("smartquotes_excludes"),
            Some(&serde_json::json!({"languages": ["ja"], "builders": "man"}))
        );
        assert_eq!(
            crate::transforms::smartquotes::settings_for(&config, "ja", "html"),
            None
        );

        // Without the conf.py dict, the override's dict has no `languages`.
        let mut config = parse("language = 'ja'\n")
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap();
        assert!(config
            .apply_override("smartquotes_excludes.builders", "man")
            .unwrap()
            .is_none());
        assert!(crate::transforms::smartquotes::settings_for(&config, "ja", "html").is_some());
    }

    /// `check_confval_types` (`config.py:775-847`) on `smartquotes`, a
    /// `bool`: a value whose type shares no base with `bool` warns, after
    /// the `int | None` key Sphinx registers before it and before the one
    /// the python domain registers, and Sphinx keeps it, so smart quotes
    /// stay on; an `int`, `bool`'s base, does not warn, and neither does a
    /// value a `-D smartquotes=0|1` override replaces. A tuple is read as
    /// a list here, so its warning names `list` where Sphinx's names
    /// `tuple` (`python_type_name`).
    //
    // oracle (Sphinx 9.1.0, `-b html` builds, wave 5a T16b fix round 1,
    //   scratch `t16bf/probe_conftypes.out`): each warning line as
    //   asserted, `WARNING: ` and the text with no location and no type, on
    //   stderr and in the `-w` file; none for `0`, `1`, `False`, or `None`
    //   with `-D smartquotes=0` or `=1`; the four in the order asserted
    //   (the frozenset's members print in Python's hash order, which the
    //   ENUM warning here spells in registration order, as before).
    #[test]
    fn a_mistyped_smartquotes_warns_like_check_confval_types() {
        let build = |source: &str| {
            parse(source)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap()
        };
        let warning = |type_name: &str| {
            format!("The config value `smartquotes' has type `{type_name}'; expected `bool'.")
        };
        for (literal, type_name) in [
            ("None", "NoneType"),
            ("''", "str"),
            ("'yes'", "str"),
            ("1.5", "float"),
            ("[]", "list"),
            ("{}", "dict"),
        ] {
            let config = build(&format!("smartquotes = {literal}\n"));
            assert!(config.smartquotes, "{literal}");
            assert_eq!(config.validate(), [warning(type_name)], "{literal}");
        }
        for literal in ["0", "1", "True", "False"] {
            let config = build(&format!("smartquotes = {literal}\n"));
            assert!(config.validate().is_empty(), "{literal}");
        }
        for (value, on) in [("0", false), ("1", true)] {
            let mut config = build("smartquotes = None\n");
            assert!(config
                .apply_override("smartquotes", value)
                .unwrap()
                .is_none());
            assert_eq!(config.smartquotes, on);
            assert!(config.validate().is_empty(), "-D smartquotes={value}");
        }

        let config = build(
            "toc_object_entries_show_parents = 'bogus'\n\
             maximum_signature_line_length = 'a'\n\
             smartquotes = None\n\
             python_maximum_signature_line_length = 'b'\n",
        );
        assert_eq!(
            config.validate(),
            [
                "The config value `toc_object_entries_show_parents` has to be a one of \
                 frozenset({'domain', 'all', 'hide'}), but `bogus` is given."
                    .to_string(),
                "The config value `maximum_signature_line_length' has type `str'; expected \
                 `NoneType' or `int'."
                    .to_string(),
                warning("NoneType"),
                "The config value `python_maximum_signature_line_length' has type `str'; \
                 expected `NoneType' or `int'."
                    .to_string(),
            ]
        );
    }

    /// `today` and `today_fmt` are standard keys (`config.py:227-229`):
    /// read from conf.py into the build configuration, never into
    /// `custom_configs`; unset, or `today_fmt = None`, they keep Sphinx's
    /// `''` and `None`.
    #[test]
    fn today_and_today_fmt_are_read_from_conf_py() {
        let p = parse("today = 'April 1'\ntoday_fmt = '%Y-%m-%d'\n");
        let config = p.extract_configuration().unwrap();
        assert!(!config.custom_configs.contains_key("today"));
        assert!(!config.custom_configs.contains_key("today_fmt"));
        let build = config.to_build_config().unwrap();
        assert_eq!(build.today, "April 1");
        assert_eq!(build.today_fmt.as_deref(), Some("%Y-%m-%d"));

        for source in ["project = 'x'\n", "today_fmt = None\n"] {
            let build = parse(source)
                .extract_configuration()
                .unwrap()
                .to_build_config()
                .unwrap();
            assert_eq!(build.today, "", "{source:?}");
            assert_eq!(build.today_fmt, None, "{source:?}");
        }
    }

    /// The statements of `setup(app)` and of the `config-inited` handlers
    /// it connects on which Sphinx 9.1.0 crashes, in the order it runs
    /// them, and the boundaries: a statement Sphinx carries out, or one
    /// that may not run, crashes nothing here and keeps its configuration
    /// error (oracle: S/t19b8a/specs/del_*, attr_*, setup_set_then_*,
    /// inited_plus_*, outputs in S/t19b8a/out/).
    #[test]
    fn config_crashes_follow_sphinxs_setup_order() {
        use ConfigCrashPoint::{ConfigInited, Setup};
        /// A crash as the rows spell it: key, line, point, exception.
        type Row<'k> = (&'k str, usize, ConfigCrashPoint, String);
        let missing =
            |key: &str| format!("AttributeError: 'Config' object has no attribute '{key}'");
        let added = |handler: &str, right: &str| {
            format!(
                "sphinx.errors.ExtensionError: Handler <function {handler} at 0x...> for event \
                 'config-inited' threw an exception (exception: unsupported operand type(s) for \
                 +=: 'NoneType' and '{right}')"
            )
        };
        let handler = |body: &str| {
            format!(
                "def f(app, config):\n    {body}\ndef setup(app):\n    \
                 app.connect('config-inited', f)\n"
            )
        };
        let cases: Vec<(String, Vec<Row<'_>>)> =
            vec![
            (
                "def setup(app):\n    del app.config.rst_prolog\n".to_string(),
                vec![("rst_prolog", 2, Setup, missing("rst_prolog"))],
            ),
            (
                "rst_epilog = 'a'\ndef setup(app):\n    x = 1\n    del app.config['rst_epilog']\n"
                    .to_string(),
                vec![("rst_epilog", 4, Setup, missing("rst_epilog"))],
            ),
            // The attribute is in the instance's `__dict__` once set.
            (
                "def setup(app):\n    app.config.rst_prolog = 'x'\n    \
                 del app.config.rst_prolog\n"
                    .to_string(),
                vec![],
            ),
            // A statement that may not run, or a function Sphinx never calls.
            (
                "def setup(app):\n    if app:\n        del app.config.rst_prolog\n".to_string(),
                vec![],
            ),
            ("def g(app):\n    del app.config.rst_prolog\n".to_string(), vec![]),
            ("def setup(app): del app.config.rst_prolog\n".to_string(), vec![]),
            // A setup crash ends the list.
            (
                format!(
                    "{}    del app.config.rst_epilog\n",
                    handler("config.rst_prolog += 'x'")
                ),
                vec![("rst_epilog", 5, Setup, missing("rst_epilog"))],
            ),
            (
                handler("config.rst_epilog += 'x'"),
                vec![("rst_epilog", 2, ConfigInited, added("f", "str"))],
            ),
            (
                format!("rst_epilog = None\n{}", handler("config.rst_epilog += ['x']")),
                vec![("rst_epilog", 3, ConfigInited, added("f", "list"))],
            ),
            // A value, one this reader cannot tell, or an addend it cannot
            // type.
            (
                format!("rst_epilog = 'a'\n{}", handler("config.rst_epilog += 'x'")),
                vec![],
            ),
            (
                format!("rst_epilog = make()\n{}", handler("config.rst_epilog += 'x'")),
                vec![],
            ),
            (handler("config.rst_epilog += make()"), vec![]),
            (handler("config.rst_epilog = 'x'"), vec![]),
            (handler("config.source_suffix += 'x'"), vec![]),
            // Set in `setup()` first, or connected at another priority.
            (
                "def f(app, config):\n    config.rst_epilog += 'x'\ndef setup(app):\n    \
                 app.config.rst_epilog = 'a'\n    app.connect('config-inited', f)\n"
                    .to_string(),
                vec![],
            ),
            (
                "def f(app, config):\n    config.rst_epilog += 'x'\ndef setup(app):\n    \
                 app.connect('config-inited', f, priority=900)\n"
                    .to_string(),
                vec![],
            ),
            (
                "def f(app, config):\n    config.rst_epilog += 'x'\ndef setup(app):\n    \
                 app.connect('builder-inited', f)\n"
                    .to_string(),
                vec![],
            ),
            // In the order `setup()` connects them; a handler run before
            // that binds the attribute leaves the later one nothing to crash
            // on.
            (
                "def f(app, config):\n    config.rst_prolog += 'x'\n\
                 def g(app, config):\n    config.rst_epilog += 'y'\n    \
                 config.rst_prolog = 'p'\ndef setup(app):\n    \
                 app.connect('config-inited', g)\n    app.connect('config-inited', f)\n"
                    .to_string(),
                vec![("rst_epilog", 4, ConfigInited, added("g", "str"))],
            ),
        ];
        for (content, expected) in cases {
            let p = parse(&content);
            let crashes: Vec<Row<'_>> = p
                .config_crashes(&content)
                .into_iter()
                .map(|crash| (crash.key, crash.line, crash.point, crash.crash.to_string()))
                .collect();
            assert_eq!(crashes, expected, "{content}");
        }
    }

    /// `source_suffix` is a key this reader must evaluate (decision D2,
    /// T17c-06): a literal of any type evaluates, a `str`, a list, a tuple
    /// or a dict among them, with a dict's key order; `+=` evaluates where
    /// Python's gives a value the reader holds (list and list, tuple and
    /// tuple, str and str); anything else, a `bytes` literal among them, is
    /// the binding the configuration error names. Python's `+=` on a list
    /// takes a tuple too, which this reader leaves unevaluated. (Oracle:
    /// Sphinx 9.1.0 over S/t19b8a/specs/ss_*.json, outputs in
    /// S/t19b8a/out/ss_*.base.out: each evaluated row builds with the value
    /// shown, and `ss_aug_unset` and `ss_bytes` exit 2.)
    #[test]
    fn source_suffix_must_evaluate() {
        /// What `source_suffix` holds, as JSON, with its Python type and a
        /// dict's key order; or the binding `(line, reason)` it cannot
        /// evaluate.
        type Expected = Result<Option<(&'static str, &'static str)>, (usize, &'static str)>;
        let rows: [(&str, Expected); 16] = [
            ("source_suffix = '.rst'\n", Ok(Some(("\".rst\"", "str")))),
            (
                "source_suffix = ['.rst', '.txt']\n",
                Ok(Some(("[\".rst\",\".txt\"]", "list"))),
            ),
            (
                "source_suffix = ('.rst', '.txt')\n",
                Ok(Some(("[\".rst\",\".txt\"]", "tuple"))),
            ),
            (
                "source_suffix = {\n    '.txt': 'restructuredtext',\n    '.rst': None,\n}\n",
                Ok(Some((
                    "{\".rst\":null,\".txt\":\"restructuredtext\"}",
                    "dict",
                ))),
            ),
            ("source_suffix = None\n", Ok(Some(("null", "NoneType")))),
            (
                "source_suffix = ['.rst']\nsource_suffix += ['.txt']\n",
                Ok(Some(("[\".rst\",\".txt\"]", "list"))),
            ),
            (
                "source_suffix = ('.rst',)\nsource_suffix += ('.txt',)\n",
                Ok(Some(("[\".rst\",\".txt\"]", "tuple"))),
            ),
            (
                "source_suffix = '.r'\nsource_suffix += 'st'\n",
                Ok(Some(("\".rst\"", "str"))),
            ),
            (
                "source_suffix = foo()\nsource_suffix = ['.rst']\n",
                Ok(Some(("[\".rst\"]", "list"))),
            ),
            ("source_suffix = ['.rst']\ndel source_suffix\n", Ok(None)),
            (
                "source_suffix = ['.rst']\nsource_suffix += ('.txt',)\n",
                Err((2, "an augmented assignment")),
            ),
            (
                "source_suffix = {'.rst': None}\nsource_suffix |= {'.txt': None}\n",
                Err((2, "an augmented assignment")),
            ),
            (
                "source_suffix += ['.txt']\n",
                Err((1, "an augmented assignment")),
            ),
            (
                "source_suffix = ['.rst'] + ['.txt']\n",
                Err((1, "trailing expression")),
            ),
            (
                "source_suffix = dict.fromkeys(['.rst'], 'restructuredtext')\n",
                Err((1, "unsupported expression")),
            ),
            ("source_suffix = b'.rst'\n", Err((1, "a bytes literal"))),
        ];
        for (content, expected) in rows {
            let p = parse(content);
            let got = match p.unevaluable() {
                Some(binding) => {
                    assert_eq!(binding.key, "source_suffix", "{content}");
                    assert!(binding.overridable, "{content}");
                    Err((binding.line, binding.reason.clone()))
                }
                None => Ok(p
                    .conf_namespace
                    .get("source_suffix")
                    .map(|value| (value.to_string(), p.literal_type("source_suffix").unwrap()))),
            };
            let expected = expected
                .map(|held| held.map(|(json, type_name)| (json.to_string(), type_name)))
                .map_err(|(line, reason)| (line, reason.to_string()));
            assert_eq!(got, expected, "{content}");
        }
        let p = parse("source_suffix = {'.txt': 'restructuredtext', '.rst': None}\n");
        assert_eq!(
            p.dict_key_orders.get("source_suffix"),
            Some(&vec![".txt".to_string(), ".rst".to_string()])
        );
        let p = parse("source_suffix = {'.txt': None}\nsource_suffix = ['.rst']\n");
        assert_eq!(p.dict_key_orders.get("source_suffix"), None);
    }

    /// A statement that changes the list or the dict `source_suffix` holds
    /// in place, by a method call or an item of it, is a binding of the
    /// key this reader cannot evaluate: a mutating method called on the
    /// name, at the top level, in a block or in a function, or an item of
    /// the name assigned or deleted. Reading the value, or a method that
    /// changes nothing, is no binding. (Oracle: Sphinx 9.1.0 over
    /// S/t19b8a/specs/ss_append.json, ss_update.json, ss_item.json: each
    /// builds with `.txt` among the suffixes; ss_append_after_assign.json:
    /// a later literal wins.)
    #[test]
    fn a_source_suffix_changed_in_place_cannot_be_evaluated() {
        let method = "a call of a method that changes it";
        let item = "an assignment to an item of it";
        /// A `conf.py` text, and the `(line, reason, deferred)` of the
        /// binding it leaves, if any.
        type Row = (&'static str, Option<(usize, &'static str, bool)>);
        let rows: [Row; 14] = [
            (
                "source_suffix = ['.rst']\nsource_suffix.append('.txt')\n",
                Some((2, method, false)),
            ),
            (
                "source_suffix = {'.rst': None}\nsource_suffix.update({'.txt': None})\n",
                Some((2, method, false)),
            ),
            (
                "source_suffix = {'.rst': None}\nx = source_suffix .setdefault ('.txt', None)\n",
                Some((2, method, false)),
            ),
            (
                "source_suffix = ['.rst']\nif True:\n    source_suffix.extend(['.txt'])\n",
                Some((3, method, false)),
            ),
            (
                "source_suffix = ['.rst']\nfor s in ['.txt']: source_suffix.insert(0, s)\n",
                Some((2, method, false)),
            ),
            (
                "source_suffix = ['.rst']\ndef setup(app):\n    source_suffix.append('.txt')\n",
                Some((3, method, true)),
            ),
            (
                "source_suffix = {'.rst': None}\nsource_suffix['.txt'] = None\n",
                Some((2, item, false)),
            ),
            (
                "source_suffix = {'.rst': None, '.txt': None}\ndel source_suffix['.txt']\n",
                Some((2, "a del of an item of it", false)),
            ),
            // A later literal wins.
            (
                "source_suffix = ['.rst']\nsource_suffix.append('.txt')\n\
                 source_suffix = ['.rst', '.txt']\n",
                None,
            ),
            // Reading it, or a method that changes nothing.
            ("source_suffix = ['.rst']\nx = source_suffix[0]\n", None),
            ("source_suffix = ['.rst']\nx = source_suffix.copy()\n", None),
            (
                "source_suffix = ['.rst']\nx = 'source_suffix.append(1)'\n",
                None,
            ),
            // Another object's method or attribute of that name.
            (
                "source_suffix = ['.rst']\nother.source_suffix.append('.txt')\n",
                None,
            ),
            (
                "source_suffix = ['.rst']\nmy_source_suffix.append('.txt')\n",
                None,
            ),
        ];
        for (content, expected) in rows {
            let p = parse(content);
            // A binding in a function runs after every top-level statement
            // ([`Pending::deferred`]).
            let got = p.unevaluable().map(|binding| {
                let deferred = p.pending("source_suffix").is_none();
                (binding.line, binding.reason.as_str(), deferred)
            });
            assert_eq!(got, expected, "{content}");
            if let Some(binding) = p.unevaluable() {
                assert_eq!(binding.key, "source_suffix", "{content}");
                assert!(binding.overridable, "{content}");
            }
        }
    }

    /// `check_confval_types` (`SP/sphinx/config.py:777-851`) warns about a
    /// discovery key's literal of another type than its default's or a
    /// valid one, under its Python type (S/t19b8a/specs/types/*.json,
    /// outputs in S/t19b8a/out/types/): `exclude_patterns` and
    /// `include_patterns` take a `str` beside their default's list, so a
    /// tuple, a `bytes`, an int, `None` or a dict warns; `templates_path`
    /// takes a list alone, so a `str` warns too. `html_static_path` and
    /// `html_extra_path` never warn: the HTML builder's validators, which
    /// run first, leave a list of a `str`'s or a dict's entries (and
    /// crash on `None`, an int or a `bytes`). The other checked keys report
    /// a literal's Python type too, a tuple as `tuple`
    /// (`smartquotes_tuple.json`, `tuple_others.json`). Each discovery key's
    /// literal type reaches the build configuration.
    #[test]
    fn the_discovery_keys_warn_under_their_literal_type() {
        let rows: [(&str, &[(&str, &str)]); 12] = [
            (
                "exclude_patterns = ('_build',)\n",
                &[("exclude_patterns", "tuple")],
            ),
            ("exclude_patterns = '_build'\n", &[]),
            ("exclude_patterns = ['_build']\n", &[]),
            (
                "include_patterns = None\nexclude_patterns = 1\n",
                &[
                    ("exclude_patterns", "int"),
                    ("include_patterns", "NoneType"),
                ],
            ),
            (
                "include_patterns = {'**': 1}\ntemplates_path = b'_t'\n",
                &[("include_patterns", "dict"), ("templates_path", "bytes")],
            ),
            ("templates_path = '_t'\n", &[("templates_path", "str")]),
            ("templates_path = ('_t',)\n", &[("templates_path", "tuple")]),
            ("html_static_path = ('_s',)\nhtml_extra_path = '_e'\n", &[]),
            ("html_static_path = {'_s': 1}\n", &[]),
            ("smartquotes = ()\n", &[("smartquotes", "tuple")]),
            (
                "maximum_signature_line_length = ()\n",
                &[("maximum_signature_line_length", "tuple")],
            ),
            (
                "python_maximum_signature_line_length = 1.5\n",
                &[("python_maximum_signature_line_length", "float")],
            ),
        ];
        for (content, expected) in rows {
            let config = parse(content).extract_configuration().unwrap();
            let mismatches = mistyped(&config);
            let mismatches: Vec<(&str, &str)> = mismatches
                .iter()
                .map(|(key, type_name)| (key.as_str(), type_name.as_str()))
                .collect();
            assert_eq!(mismatches, expected, "{content}");
        }
        let config = parse(
            "exclude_patterns = ('_build',)\ninclude_patterns = ['**']\ntemplates_path = '_t'\n\
             html_static_path = ('_s',)\nhtml_extra_path = {'_e': 1}\nproject = ('P',)\n",
        )
        .extract_configuration()
        .unwrap();
        let types: Vec<(&str, &str)> = config.discovery_types.into_iter().collect();
        assert_eq!(
            types,
            [
                ("exclude_patterns", "tuple"),
                ("html_extra_path", "dict"),
                ("html_static_path", "tuple"),
                ("include_patterns", "list"),
                ("templates_path", "str"),
            ]
        );
    }

    /// The rows of the `literals` section of
    /// `tests/fixtures/html_config_units.json`
    /// (`tools/gen_html_config_fixture.py`): each source and the value
    /// CPython's `ast.literal_eval` gives it.
    fn literal_rows() -> Vec<(String, PyLiteral)> {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/html_config_units.json")).unwrap();
        let rows = fixture["literals"].as_array().unwrap();
        assert_eq!(rows.len(), 22);
        rows.iter()
            .map(|row| {
                let src = row["src"].as_str().unwrap().to_string();
                (src, PyLiteral::from_py_json(&row["value"]).unwrap())
            })
            .collect()
    }

    #[test]
    fn ordered_literals_match_python() {
        for (src, value) in literal_rows() {
            assert_eq!(parse_python_literal_ordered(&src), Ok(value), "{src}");
        }
    }

    #[test]
    fn ordered_reader_agrees_with_the_typed_reader() {
        for (src, _) in literal_rows() {
            assert_eq!(
                parse_python_literal_ordered(&src).unwrap().to_json(),
                parse_python_literal_typed(&src).unwrap().0,
                "{src}"
            );
        }
    }

    /// The order of a dict's keys, the types JSON does not tell apart, and
    /// the three values the typed reader reads otherwise.
    #[test]
    fn ordered_reader_unit_rows() {
        let bytes = || Err("a bytes literal".to_string());
        let non_finite = || Err("a non-finite float".to_string());
        let rows = [
            ("{'b': 1, 'a': 2}", Ok(d([("b", i(1)), ("a", i(2))]))),
            // The first position, the last value.
            (
                "{'a': 1, 'b': 2, 'a': 3}",
                Ok(d([("a", i(3)), ("b", i(2))])),
            ),
            ("('x',)", Ok(t([s("x")]))),
            ("('x')", Ok(s("x"))),
            ("['x']", Ok(l([s("x")]))),
            (
                "(None, {'body': 'b'})",
                Ok(t([PyLiteral::None, d([("body", s("b"))])])),
            ),
            ("9223372036854775807", Ok(i(i64::MAX))),
            ("-9223372036854775808", Ok(i(i64::MIN))),
            (
                "123456789012345678901234567890",
                Ok(big("123456789012345678901234567890")),
            ),
            ("-9223372036854775809", Ok(big("-9223372036854775809"))),
            (
                "[+9_223_372_036_854_775_808]",
                Ok(l([big("9223372036854775808")])),
            ),
            ("'9223372036854775808'", Ok(s("9223372036854775808"))),
            ("+1_0", Ok(i(10))),
            ("b'x'", bytes()),
            ("{'a': b'x'}", bytes()),
            ("{b'a': 'x'}", bytes()),
            ("{'a': b'x', 'a': 1}", bytes()),
            ("1e999", non_finite()),
            ("{'a': [-1e999]}", non_finite()),
            ("f'{x}'", Err("unsupported expression".to_string())),
        ];
        for (src, expected) in rows {
            assert_eq!(parse_python_literal_ordered(src), expected, "{src}");
        }

        // Every other error has the typed reader's text, that of an int no
        // float holds included.
        let too_long = "9".repeat(400);
        for src in [
            "{1: 'a'}",
            "{9223372036854775808: 'a'}",
            "{('a', 1): 'b'}",
            "[1",
            "1 2",
            "'a' b'b'",
            "",
            "1__0",
            &too_long,
        ] {
            assert_eq!(
                parse_python_literal_ordered(src).unwrap_err(),
                parse_python_literal_typed(src).unwrap_err(),
                "{src}"
            );
        }
    }

    fn build(content: &str) -> BuildConfig {
        parse(content)
            .extract_configuration()
            .unwrap()
            .to_build_config()
            .unwrap()
    }

    #[test]
    fn conf_py_fills_the_ordered_side_field() {
        let config = build(
            "html_theme_options = {'page_width': '940px', 'nosidebar': True}\n\
             html_sidebars = {'**': ['b.html', 'a.html'], 'index': []}\n\
             html_context = {'zeta': 1, 'alpha': (1, 2)}\n\
             copyright = ('2019, A', '2020, B')\n\
             html_css_files = ['site.css', ('print.css', {'media': 'print'})]\n\
             html_js_files = [(None, {'body': 'x'})]\n\
             highlight_options = {'stripnl': False}\n\
             mathjax_options = {'defer': 'defer'}\n\
             mathjax3_config = {'tex': {'b': 1, 'a': 2}}\n\
             mathjax4_config = {'z': 1, 'a': 2}\n\
             html_title = 'T'\nautodoc_mock_imports = ('m',)\nnot_registered = 1\n\
             rst_prolog = 'p'\nsource_suffix = ('.txt',)\n",
        );
        let registered = [
            "autodoc_mock_imports",
            "copyright",
            "highlight_options",
            "html_context",
            "html_css_files",
            "html_js_files",
            "html_sidebars",
            "html_theme_options",
            "html_title",
            "mathjax3_config",
            "mathjax4_config",
            "mathjax_options",
            "rst_prolog",
            "source_suffix",
        ];
        assert_eq!(
            config
                .conf_literals
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            registered
        );
        assert_eq!(config.conf_literals["source_suffix"], t([s(".txt")]));
        assert!(config.conf_types.keys().eq(registered));
        assert_eq!(
            config.conf_literals["copyright"],
            t([s("2019, A"), s("2020, B")])
        );
        assert_eq!(
            config.conf_literals["html_context"],
            d([("zeta", i(1)), ("alpha", t([i(1), i(2)]))])
        );
        assert_in_step(&config);

        // `project_copyright` wins over `copyright`, whichever comes last.
        for (content, expected) in [
            ("project_copyright = ('p',)\n", t([s("p")])),
            ("copyright = 'A'\nproject_copyright = ['B']\n", l([s("B")])),
            ("project_copyright = ['B']\ncopyright = 'A'\n", l([s("B")])),
        ] {
            let config = build(content);
            assert_eq!(config.conf_literals["copyright"], expected, "{content}");
            assert!(!config.conf_literals.contains_key("project_copyright"));
            assert_in_step(&config);
        }

        // An int outside `i64` is its digits in `conf_values` and in the
        // typed `html_context`.
        let digits = "123456789012345678901234567890";
        let config = build(&format!("html_context = {{'n': {digits}}}\n"));
        assert_eq!(
            config.conf_literals["html_context"],
            d([("n", big(digits))])
        );
        assert_eq!(
            config.conf_values["html_context"]["n"],
            serde_json::json!(digits)
        );
        assert_eq!(config.html_context["n"], serde_json::json!(digits));
        assert_in_step(&config);

        // A value the ordered reader rejects stays out, and `conf_values`
        // keeps the typed reader's.
        let config = build("html_context = {'a': b'x'}\n");
        assert!(!config.conf_literals.contains_key("html_context"));
        assert_eq!(
            config.conf_values["html_context"],
            serde_json::json!({"a": "x"})
        );
        let config = build("copyright = 'A'\nproject_copyright = b'B'\n");
        assert!(!config.conf_literals.contains_key("copyright"));
        assert!(!build("html_context = {'a': 1e999}\n")
            .conf_literals
            .contains_key("html_context"));

        // The last assignment of a name is the one that stands; one the
        // reader cannot evaluate leaves the value before it.
        let config = build("html_context = {'b': 1}\nhtml_context = {'a': b'x'}\n");
        assert!(!config.conf_literals.contains_key("html_context"));
        let config = build("html_context = {'b': 1}\nhtml_context = f()\n");
        assert_eq!(config.conf_literals["html_context"], d([("b", i(1))]));
        assert_in_step(&config);
    }

    const NUL: &str = "a NUL byte";
    const OPEN_STRING: &str = "a string literal that is not closed";
    const NEVER_CLOSED: &str = "a bracket that is never closed";
    const UNOPENED: &str = "a closing bracket without an opening one";
    const MISMATCHED: &str = "a closing bracket that does not match its opening one";
    const INDENT: &str = "an unexpected indent";
    const NO_BODY: &str = "a block without an indented body";
    const UNINDENT: &str = "an unindent that matches no outer level";
    const RAISE: &str = "a raise statement at the top level";

    /// Asserts what [`unloadable`] says of each text: a line and a reason,
    /// or nothing.
    fn assert_unloadable(rows: &[(&str, Option<(usize, &'static str)>)]) {
        for (text, expected) in rows {
            let expected = expected.map(|(line, reason)| Unloadable { line, reason });
            assert_eq!(unloadable(text), expected, "{text:?}");
        }
    }

    /// The files of scratch `plan5b2/probes/p01_conf_load.py` that are
    /// UTF-8, under their numbers there, as [`PythonConfigParser::parse_conf_py`]
    /// normalises them. Sphinx 9.1.0 ends the build with exit status 2 on
    /// each that is flagged, and on some that are not (`p01_conf_load.out`).
    #[test]
    fn unloadable_follows_cpython() {
        assert_unloadable(&[
            // 01 bracket never closed
            (
                "project = 'p'\nextensions = [\n    'a',\n",
                Some((2, NEVER_CLOSED)),
            ),
            // 02 closing bracket with none open
            ("project = 'p'\nx = 1)\n", Some((2, UNOPENED))),
            // 03 closing bracket of another kind
            ("x = (1, 2]\n", Some((1, MISMATCHED))),
            // 04 unterminated string
            ("project = 'p\nrelease = '1'\n", Some((1, OPEN_STRING))),
            // 05 unterminated triple-quoted string
            (
                "project = 'p'\ndoc = '''abc\nrelease = '1'\n",
                Some((2, OPEN_STRING)),
            ),
            // 06 unterminated f-string field
            ("x = 1\ny = f'{x'\n", Some((2, OPEN_STRING))),
            // 07 unexpected indent on the first statement
            ("  project = 'p'\n", Some((1, INDENT))),
            // 08 unexpected indent after a simple statement
            ("project = 'p'\n    release = '1'\n", Some((2, INDENT))),
            // 09 expected an indented block
            ("if True:\nproject = 'p'\n", Some((2, NO_BODY))),
            // 10 unindent matches no outer level
            (
                "if True:\n    project = 'p'\n  release = '1'\n",
                Some((3, UNINDENT)),
            ),
            // 11 top-level raise
            (
                "project = 'p'\nraise ValueError('boom')\n",
                Some((2, RAISE)),
            ),
            // 12 top-level bare raise
            ("raise\n", Some((1, RAISE))),
            // 13 top-level raise SystemExit
            ("raise SystemExit(3)\n", Some((1, RAISE))),
            // 14 top-level raise of a ConfigError
            (
                "from sphinx.errors import ConfigError\nraise ConfigError('my own')\n",
                Some((2, RAISE)),
            ),
            // 15 NameError
            ("project = undefined_name\n", None),
            // 16 failing import
            ("import nosuchmodule_p01\n", None),
            // 17 sys.exit()
            ("import sys\nsys.exit()\n", None),
            // 18 sys.exit(0) after values
            ("import sys\nproject = 'p'\nsys.exit(0)\n", None),
            // 19 invalid syntax (x = = 1)
            ("x = = 1\n", None),
            // 20 Python 2 print
            ("print 'x'\n", None),
            // 21 ZeroDivisionError
            ("x = 1/0\n", None),
            // 22 assert False
            ("assert False, 'no'\n", None),
            // 26 NUL byte
            ("project = 'p'\n\0\n", Some((2, NUL))),
            // 27 NUL byte in a string
            ("project = 'p\0q'\n", Some((1, NUL))),
            // 28 raise in a branch not taken (loads)
            (
                "if False:\n    raise ValueError('no')\nproject = 'p'\n",
                None,
            ),
            // 29 raise caught (loads)
            (
                "try:\n    raise ValueError('no')\nexcept ValueError:\n    project = 'p'\n",
                None,
            ),
            // 30 backslash at the end of the file
            ("x = 1 + \\", None),
            // 31 stray character after a continuation
            ("x = 1 + \\ 2\n", None),
            // 32 tabs and spaces mixed inconsistently
            ("if True:\n        x = 1\n\ty = 2\n", None),
            // 33 a bracket in a comment and in a string (loads)
            ("x = '('  # [\nproject = 'p'\n", None),
            // 34 a def body that raises, never called (loads)
            ("def f():\n    raise ValueError\nproject = 'p'\n", None),
            // 35 setup that is no callable
            ("setup = 5\n", None),
            // 36 empty file (loads)
            ("", None),
            // 37 form feed before a statement (loads)
            ("\x0cproject = 'p'\n", None),
            // 38 indented comment and blank lines only at the top (loads)
            ("    # comment\n\n   \nproject = 'p'\n", None),
            // 39 continuation lines inside brackets at any indent (loads)
            ("x = [\n1,\n        2,\n]\nif True:\n    y = (\n1)\n", None),
            // 40 line joined by a backslash, next line at another indent (loads)
            ("x = 1 + \\\n        2\nproject = 'p'\n", None),
            // 41 UTF-8 BOM (loads)
            ("project = 'p'\n", None),
            // 42 UTF-8 BOM and a latin-1 cookie
            ("# coding: latin-1\nproject = 'p'\n", None),
            // 43 cookie of an unknown encoding
            ("# coding: nosuchcodec\nproject = 'p'\n", None),
            // 44 raise at the top level after a block
            (
                "if True:\n    x = 1\nraise RuntimeError('late')\n",
                Some((3, RAISE)),
            ),
            // 45 one-line compound with raise (if False: raise) (loads)
            ("if False: raise ValueError('x')\nproject = 'p'\n", None),
            // 46 a string prefix Python 3.12 lacks (t-string)
            ("x = t'a'\n", None),
            // 47 CR-only line ends (loads)
            ("project = 'p'\nrelease = '1'\n", None),
            // 48 single-quoted string continued by a backslash (loads)
            ("x = 'a\\\nb'\nproject = 'p'\n", None),
        ]);
    }

    /// One shape is told, by the order of the rules, not of the lines.
    #[test]
    fn unloadable_reports_one_shape_in_its_order() {
        assert_unloadable(&[
            ("x = (\n\x00", Some((2, NUL))),
            ("  x = 1\nraise E\n", Some((1, INDENT))),
            ("if a:\n    x = [\n", Some((2, NEVER_CLOSED))),
            ("x = 1; raise E\n", Some((1, RAISE))),
            (
                "def f():\n    return 1\n\n\nraise E # c\n",
                Some((5, RAISE)),
            ),
            ("x = '''a\nraise\n'''\n", None),
            ("if a:\n\tx = 1\n  y = 2\n", None),
            ("class A:\n    pass\n", None),
            ("x = {\n'a': 1}\n", None),
            ("@d\ndef f(): pass\n", None),
            ("x = f'{d[\"(\"]}'\n", None),
        ]);
    }

    /// Texts CPython 3.12.2 loads that a plainer reading of the rules
    /// would flag, and their neighbours it does not (scratch
    /// `t45/edge_cpython.out`).
    #[test]
    fn unloadable_flags_no_text_cpython_loads() {
        assert_unloadable(&[
            // A backslash in a line's indentation: the column is that of
            // the first one, or of the text where that is 0.
            ("if 1:\n\\\n    x = 1\n", None),
            ("if 1:\n    \\\nx = 1\n", None),
            ("x = 1\n    \\\n# c\ny = 2\n", None),
            ("x = 1\n    \\\n\ny = 2\n", None),
            ("if 0:\n    \\\n\x0craise E\n", None),
            ("if 0:\n    x = 1\n\\\n    raise E\n", None),
            // Blanks, a comment or a joined empty line after the colon.
            ("if 1:\x0c\n    x = 1\n", None),
            ("if 1: \\\n\n    x = 1\n", None),
            ("if 1:  # c:\n    x = 1\n", None),
            // Names that go on past `raise`, and bodies on one line.
            ("raise\u{301} = 1\n", None),
            ("raise\u{b7}x = 1\n", None),
            ("raise_x = 1\n", None),
            ("if 0: x = 1; raise E\n", None),
            ("def f(): x = 1; raise E\n", None),
            ("f = lambda: 0; raise E\n", Some((1, RAISE))),
            ("if 0:\n    pass\n\x0craise E\n", Some((3, RAISE))),
            // A coding line that makes other characters of ASCII bytes.
            ("# coding: utf-7\nx = (1 +ACk-\n", None),
            (
                "#!/x\n# vim: set fileencoding=utf-7 :\nx = (1 +ACk-\n",
                None,
            ),
            ("# coding: gbk\nx = '\u{3042}\\'\n", None),
            ("# coding: unicode_escape\nx = (1\\x29\n", None),
            ("# coding: utf-7\nx = '\0'\n", Some((2, NUL))),
            (
                "x = 1\n# coding: utf-7\ny = (1 +ACk-\n",
                Some((3, NEVER_CLOSED)),
            ),
            ("# coding: latin-1\nx = (\n", Some((2, NEVER_CLOSED))),
            (
                "# -*- coding: UTF_8-unix -*-\nx = (\n",
                Some((2, NEVER_CLOSED)),
            ),
            // The end of the file is the line past the last statement's.
            ("if 1:", Some((2, NO_BODY))),
            ("if (1 and\n 2):\n\n\n", Some((3, NO_BODY))),
        ]);
    }

    /// No `conf.py` of the fixtures is flagged: CPython 3.12.2 compiles
    /// each, and Sphinx loads the oracle's.
    #[test]
    fn no_fixture_conf_py_is_unloadable() {
        let mut directories = vec![Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")];
        let mut read = 0;
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    directories.push(entry.path());
                } else if entry.file_name() == "conf.py" {
                    let content = std::fs::read_to_string(entry.path()).unwrap();
                    let content = normalised(&content);
                    assert_eq!(unloadable(&content), None, "{}", entry.path().display());
                    read += 1;
                }
            }
        }
        assert!(read > 1000, "{read} files read");
    }
}
