use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::confval_registry::{
    registered, registered_values, ConfDefault, ConfVal, EnumItem, PyType, ValidTypes,
    KNOWN_EXTENSIONS, REGISTRY,
};
use crate::html::config as html_config;
use crate::html::pytext::{py_repr, py_str, PyLiteral};
use crate::python_config::{PythonConfigParser, Unloadable};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BuildConfig {
    /// Number of parallel jobs to use (defaults to number of CPU cores)
    pub parallel_jobs: Option<usize>,

    /// Maximum cache size in MB
    pub max_cache_size_mb: usize,

    /// Cache expiration time in hours
    pub cache_expiration_hours: u64,

    /// Output format configuration
    pub output: OutputConfig,

    /// Theme configuration
    pub theme: ThemeConfig,

    /// Extension configuration
    pub extensions: Vec<String>,

    /// Custom template directories
    pub template_dirs: Vec<PathBuf>,

    /// Static file directories
    pub static_dirs: Vec<PathBuf>,

    /// Build optimization settings
    pub optimization: OptimizationConfig,

    // Sphinx-compatible fields
    /// Project name
    #[serde(deserialize_with = "project_or_default")]
    pub project: String,

    /// Project version
    pub version: Option<String>,

    /// Project release
    pub release: Option<String>,

    /// `today`, default `''` (`config.py:227`, rebuild class `'env'`): the
    /// text of the `|today|` default substitution when it is set
    /// ([`crate::read::ReadSettings::today`]).
    pub today: String,

    /// `today_fmt`, default `None` (`config.py:229`, rebuild class
    /// `'env'`): the strftime format `|today|` gives the build date when
    /// `today` is empty; unset, the language's own, `'%b %d, %Y'` in `en`
    /// ([`crate::read::ReadSettings::today_fmt`]).
    pub today_fmt: Option<String>,

    /// Copyright notice
    pub copyright: Option<String>,

    /// Language code
    pub language: Option<String>,

    /// Root document
    pub root_doc: Option<String>,

    /// HTML theme style files
    pub html_style: Vec<String>,

    /// HTML CSS files
    pub html_css_files: Vec<String>,

    /// HTML JavaScript files
    pub html_js_files: Vec<String>,

    /// HTML static paths
    pub html_static_path: Vec<PathBuf>,

    /// `html_extra_path`, default `[]` (`SP/sphinx/builders/html/__init__.py`,
    /// a list): directories, relative to the configuration directory, whose
    /// files the HTML builder copies to the output root. Like
    /// `html_static_path`, it is one of the HTML builder's asset paths,
    /// which discovery leaves out (`get_asset_paths`, `:406-407`).
    pub html_extra_path: Vec<PathBuf>,

    /// HTML logo file
    pub html_logo: Option<String>,

    /// HTML favicon file
    pub html_favicon: Option<String>,

    /// HTML title
    pub html_title: Option<String>,

    /// HTML short title
    pub html_short_title: Option<String>,

    /// Show copyright in HTML
    pub html_show_copyright: Option<bool>,

    /// Show Sphinx attribution
    pub html_show_sphinx: Option<bool>,

    /// Copy source files
    pub html_copy_source: Option<bool>,

    /// Show source links
    pub html_show_sourcelink: Option<bool>,

    /// Source link suffix
    pub html_sourcelink_suffix: Option<String>,

    /// Use index
    pub html_use_index: Option<bool>,

    /// Use OpenSearch
    pub html_use_opensearch: Option<bool>,

    /// Last updated format
    pub html_last_updated_fmt: Option<String>,

    /// Templates path
    pub templates_path: Vec<PathBuf>,

    /// Turn warnings into errors
    pub fail_on_warning: bool,

    /// Glob-style patterns for file inclusion (Sphinx compatibility)
    /// Default: ["**"] (include all files)
    pub include_patterns: Vec<String>,

    /// Glob-style patterns for file exclusion (Sphinx compatibility)
    /// Default: [] (exclude nothing)
    /// Exclusions have priority over inclusions
    pub exclude_patterns: Vec<String>,

    /// Warn about all missing cross-references (Sphinx `nitpicky` / `-n`)
    pub nitpicky: bool,

    /// `(reftype, target)` pairs whose missing-reference warnings `nitpicky`
    /// must not raise (`nitpick_ignore`, `config.py`). Matched exactly, with
    /// the reftype spelled either `domain:type` or — for the std domain —
    /// bare `type` (`post_transforms/__init__.py:266-273`).
    pub nitpick_ignore: Vec<(String, String)>,

    /// The same, with both halves matched as regular expressions that must
    /// match in full (`nitpick_ignore_regex`, `:274-282`).
    pub nitpick_ignore_regex: Vec<(String, String)>,

    /// Tags set via `-t`, which `.. only::` reads beside the builder's own
    /// ([`crate::transforms::tags::Tags`])
    pub tags: Vec<String>,

    /// Cache/doctree directory override (Sphinx `-d`); defaults to
    /// `<output>/.sphinx-ultra-cache` when unset
    pub doctree_dir: Option<std::path::PathBuf>,

    /// Extra HTML template variables (conf.py `html_context`, CLI `-A`).
    ///
    /// Ordered, not hashed: this struct's serialization is the cache/
    /// environment fingerprint (`builder::config_fingerprint`), and a
    /// `HashMap` would emit its entries in `RandomState` order — a digest
    /// that differs on every process, wiping the cache directory on every
    /// build for any project that sets two or more `html_context` keys.
    pub html_context: std::collections::BTreeMap<String, serde_json::Value>,

    /// Every value `conf.py` assigned (plus `-D` overrides), as the literal
    /// it was assigned: Sphinx's `Config` namespace before any defaults.
    /// A YAML or JSON configuration file's top-level keys that carry the
    /// name of a value the HTML builder has are here as `conf.py`'s are.
    /// [`Self::html_config_inited`] and [`Self::correct_copyright_year`]
    /// then rewrite `copyright` (under both its names), the asset lists
    /// (`html_css_files`, `html_js_files`, `epub_css_files`),
    /// `html_extra_path` and `html_static_path`, a missing `html_logo` or
    /// `html_favicon`, `highlight_options` and an empty `numfig_format`, as
    /// Sphinx's `config-inited` handlers do.
    ///
    /// The typed fields above can't tell "unset" from "set to the default"
    /// (`html_static_path = ['_static']` is both sphinx-quickstart's
    /// default and this crate's), and Sphinx's `.buildinfo` hash covers
    /// every html-category key *as configured*; this map is how
    /// [`crate::builder::sphinx_build_info_contents`] tells the two apart,
    /// and hashes a key the typed fields don't model at all.
    pub conf_values: std::collections::BTreeMap<String, serde_json::Value>,

    /// The value of each setting Sphinx registers, as `conf.py`, a YAML
    /// file, a `-D` or an `-A` set it, with the order of its dicts and its
    /// Python types (a JSON file's dicts have their keys sorted).
    /// [`Self::conf_values`] holds the JSON form of each, under the same
    /// key; `project_copyright`, when it is set, is `copyright`'s value here
    /// and has no entry of its own. A `conf.py` value that holds a `bytes`
    /// is absent, unless a dotted override added an entry to it: it is then
    /// read from its JSON form, the `bytes` as a `str`.
    ///
    /// Ordered for the reason [`Self::html_context`] is.
    #[doc(hidden)]
    pub conf_literals: std::collections::BTreeMap<String, PyLiteral>,

    /// Run directive/role validation during the build
    pub validate_directives: bool,

    /// `suppress_warnings`, default `[]` (`config.py:262`, a list or tuple):
    /// `type`, `type.*` or `type.subtype` patterns whose records are dropped
    /// before they are printed or counted
    /// ([`crate::diagnostics::WarningFilter`]).
    pub suppress_warnings: Vec<String>,

    /// `show_warning_types`, default `True` (`config.py:263`): whether a
    /// record carries its ` [type.subtype]` suffix
    /// ([`crate::diagnostics::Diagnostic::render`]).
    pub show_warning_types: bool,

    /// `keep_warnings`, default `False` (`config.py:261`, rebuild class
    /// `'env'`): whether `FilterSystemMessages` keeps the reporter's
    /// `system_message`s of level WARNING and up in the post-read doctree
    /// ([`crate::read::ReadSettings::keep_warnings`]). A `-D` override takes
    /// Sphinx's bool grammar, `0` or `1` only ([`STRICT_BOOL_KEYS`]).
    pub keep_warnings: bool,

    /// `smartquotes`, default `True` (`config.py:289`, rebuild class
    /// `'env'`): whether `SphinxSmartQuotes` (750) educates the quotes,
    /// dashes and ellipses of the read's text
    /// ([`crate::transforms::smartquotes::settings_for`]). The transform
    /// tests the value with `is False`
    /// (`SP/sphinx/transforms/__init__.py:389`), so only a `conf.py` that
    /// sets it to `False` turns it off; `0`, `None` and `''` leave it on.
    /// A `-D` override takes Sphinx's bool grammar, `0` or `1` only
    /// ([`STRICT_BOOL_KEYS`]).
    pub smartquotes: bool,

    /// `smartquotes_action`, default `'qDe'` (`config.py:290`, rebuild
    /// class `'env'`): what the transform educates, docutils'
    /// `educate_tokens` attribute string
    /// ([`crate::transforms::smartquotes::educate::Actions::parse`]).
    pub smartquotes_action: String,

    /// `smartquotes_excludes` (`config.py:291-295`, rebuild class `'env'`):
    /// the languages and builders the transform does not run for
    /// ([`SmartquotesExcludes`]). A dict, so a `-D` override sets one key
    /// of it to the string as given (`-D smartquotes_excludes.builders=man`),
    /// never the whole, and when `conf.py` did not set the dict, the
    /// override starts a new one, so the other key excludes nothing
    /// ([`Self::apply_override`]). A dict a `sphinx-ultra.yaml` or `.json`
    /// file sets counts as `conf.py`'s.
    pub smartquotes_excludes: SmartquotesExcludes,

    /// `trim_doctest_flags`, default `True` (`config.py:267`, rebuild class
    /// `'env'`): whether `TrimDoctestFlagsTransform`, the post-transform at
    /// priority 401, strips `# doctest: +FLAG` comments and `<BLANKLINE>`
    /// markers from doctest blocks and Python console literal blocks
    /// ([`crate::transforms::post`]). A `-D` override takes Sphinx's bool
    /// grammar, `0` or `1` only ([`STRICT_BOOL_KEYS`]).
    pub trim_doctest_flags: bool,

    /// `primary_domain`, default `'py'` (`config.py:268`, rebuild class
    /// `'env'`, `None` allowed): every document's default domain
    /// ([`crate::rst::ReadConfig::primary_domain`]). A name no domain is
    /// registered under warns at `config-inited` ([`Self::validate`]) and,
    /// like `None`, leaves documents without a default domain.
    pub primary_domain: Option<String>,

    /// `highlight_language`, default `'default'` (`config.py:257`, rebuild
    /// class `'env'`): the language of a `code-block` or `code` directive
    /// with no argument and no `.. highlight::` before it
    /// ([`crate::rst::ReadConfig::highlight_language`]).
    pub highlight_language: String,

    /// `default_role`, default `None` (`config.py:247`, rebuild class
    /// `'env'`): the role bare interpreted text has in every document
    /// ([`crate::rst::ReadConfig::default_role`]).
    pub default_role: Option<String>,

    /// `manpages_url`, default `None` (`config.py:271`, rebuild class
    /// `'env'`): where the `manpage` role links a page
    /// ([`crate::rst::ReadConfig::manpages_url`]).
    pub manpages_url: Option<String>,

    /// `rst_prolog`, default `None` (`config.py:266`, rebuild class
    /// `'env'`): text read before every document's own lines
    /// ([`crate::rst::ReadConfig::rst_prolog`]). A `conf.py` value this
    /// crate cannot evaluate is a configuration error, never dropped
    /// ([`crate::python_config`]).
    pub rst_prolog: Option<String>,

    /// `rst_epilog`, default `None` (`config.py:265`, rebuild class
    /// `'env'`): text read after every document's last line
    /// ([`crate::rst::ReadConfig::rst_epilog`]), evaluated as `rst_prolog`
    /// is.
    pub rst_epilog: Option<String>,

    /// `math_number_all`, default `False` (`config.py:282`, rebuild class
    /// `'env'`): the `math` directive numbers an equation with no label
    /// too ([`crate::rst::ReadConfig::math_number_all`]). A `-D` override
    /// takes Sphinx's bool grammar ([`STRICT_BOOL_KEYS`]).
    pub math_number_all: bool,

    /// `math_eqref_format`, default `None` (`config.py:283`, rebuild class
    /// `'env'`): the text of a reference to an equation, its `{number}`
    /// formatted in; `None` is `({number})`
    /// ([`crate::env::math::resolve_xref`]).
    pub math_eqref_format: Option<String>,

    /// `math_numfig`, default `True` (`config.py:284`, rebuild class
    /// `'env'`): with `numfig`, an equation's number is the one the
    /// toctree's figure numbering gave it. A `-D` override takes Sphinx's
    /// bool grammar ([`STRICT_BOOL_KEYS`]).
    pub math_numfig: bool,

    /// `math_numsep`, default `'.'` (`config.py:285`, rebuild class
    /// `'env'`): what separates an equation's own number from its
    /// section's in such a number.
    pub math_numsep: String,

    /// Number figures, tables and code blocks (`numfig`, `config.py:275`).
    /// Off by default, exactly like Sphinx; when off,
    /// `assign_figure_numbers` assigns nothing and `:numref:` degrades.
    pub numfig: bool,

    /// Per-figtype number format (`numfig_format`, `config.py:682-693`).
    ///
    /// Sphinx seeds this with `{section: 'Section %s', figure: 'Fig. %s',
    /// table: 'Table %s', code-block: 'Listing %s'}` and **merges** the
    /// user's dict over those defaults rather than replacing them, so a
    /// `conf.py` that only overrides `figure` keeps the other three. That
    /// merge lives in [`crate::python_config::PythonConfig::to_build_config`];
    /// this field always holds the merged result, which is why
    /// [`Default`] populates it with the four defaults.
    pub numfig_format: std::collections::BTreeMap<String, String>,

    /// How many leading section numbers a figure number is scoped by
    /// (`numfig_secnum_depth`, `config.py:276`). 0 numbers figures
    /// project-globally (1, 2, 3...); 1 (the default) numbers them per
    /// top-level section (1.1, 1.2, 2.1...).
    pub numfig_secnum_depth: u32,

    /// `source_encoding` (`config.py:244`, default `'utf-8-sig'`, rebuild
    /// class `'env'` — so it enters the cache fingerprint like every other
    /// read-phase key). The encoding the file-inserting directives decode
    /// their targets with when no `:encoding:` option is given: `include`
    /// through `settings.input_encoding`, which the environment sets from
    /// this key (`environment/__init__.py:375`), and `literalinclude`
    /// through `config.source_encoding` directly (`code.py:210`). A value
    /// other than UTF-8 earns sphinx's own deprecation warning at config
    /// time ([`BuildConfig::validate`]). Documented limitation: this
    /// crate still reads its OWN source documents as UTF-8.
    pub source_encoding: String,

    /// `source_suffix`, default `{'.rst': 'restructuredtext'}`
    /// (`config.py:243`, rebuild class `'env'`), as `convert_source_suffix`
    /// normalizes it ([`SourceSuffix`]): which files are documents, in the
    /// native subcommand as in sphinx-build mode, the suffix a toctree
    /// entry is stripped of, and the one `doc2path` appends to a name the
    /// project has no file for. A document whose file type is not
    /// `'restructuredtext'`, the one this crate reads, stops the build
    /// once discovery finds it (`SphinxBuilder::build`).
    pub source_suffix: SourceSuffix,

    /// What Sphinx makes of a `conf.py` value it cannot use
    /// ([`SourceSuffix::from_conf_value`]): a `ConfigError` or a crash,
    /// raised where Sphinx raises it once the `-D` overrides are in, unless
    /// one set `source_suffix` ([`Self::check_source_suffix`],
    /// [`Self::source_suffix_config_crash`],
    /// [`Self::source_suffix_discovery_crash`]). Diagnostic state like
    /// [`Self::conf_types`]: skipped by serde.
    #[serde(skip)]
    pub source_suffix_error: Option<SourceSuffixError>,

    /// The Python type (`type(value).__name__`) of the value Sphinx's
    /// `Config` holds for each registered setting that `conf.py`, a
    /// configuration file or a `-D` sets, which
    /// [`Self::check_confval_types`] checks: a `bytes` is `bytes`, a tuple
    /// `tuple`. [`Self::html_config_inited`] and
    /// [`Self::correct_copyright_year`] change an entry with its value.
    ///
    /// A setting is absent, and so is not checked, when a statement of
    /// `conf.py` may have bound it to a value this crate does not know:
    /// [`Self::conf_values`] then holds the last literal, which may not be
    /// Sphinx's value. Diagnostic state rather than configuration: skipped
    /// by serde, so it neither enters the cache fingerprint nor survives a
    /// save/load.
    #[serde(skip)]
    pub conf_types: std::collections::BTreeMap<String, &'static str>,

    /// The `conf.py` bindings of `rst_prolog`, `rst_epilog` and
    /// `source_suffix` this crate could not evaluate, the first by line
    /// first ([`crate::python_config::Unevaluable`]): a configuration error once
    /// the `-D` overrides are in, for a key no override set, and for a
    /// binding no override replaces, of an attribute or an item of that
    /// name ([`crate::python_config::Unevaluable::overridable`],
    /// [`Self::check_evaluated`]). Sphinx reads an override, never what
    /// `conf.py` bound the module's name to. Diagnostic state like
    /// [`Self::conf_types`]: skipped by serde.
    #[serde(skip)]
    pub unevaluable: Vec<crate::python_config::Unevaluable>,

    /// The `conf.py` statements on which Sphinx crashes as it sets its
    /// configuration up, in the order it runs them
    /// ([`crate::python_config::ConfigCrash`], [`Self::setup_crash`],
    /// [`Self::config_inited_crash`]). Each is also among
    /// [`Self::unevaluable`], whose configuration error stands for a caller
    /// that does not ask for the crash. Diagnostic state like
    /// [`Self::conf_types`]: skipped by serde, which a `-D`
    /// override's round trip carries across ([`Self::apply_override`]).
    #[serde(skip)]
    pub config_crashes: Vec<crate::python_config::ConfigCrash>,

    /// The Python type (`type(value).__name__`) of the literal `conf.py`
    /// holds for each key of [`crate::python_config::DISCOVERY_KEYS`],
    /// which the typed fields cannot tell: a tuple reads as a list does.
    /// Sphinx's discovery cannot join a tuple to a list (`find_files`,
    /// `SP/sphinx/environment/__init__.py:490-495`). A key is not in it
    /// when it holds a list Sphinx gives it: the default, or a `-D`
    /// override, which `convert_overrides` splits at its commas
    /// (`config.py:383-384`). Diagnostic state like
    /// [`Self::conf_types`]: skipped by serde, which a `-D`
    /// override's round trip carries across, an override of the key
    /// dropping its entry ([`Self::apply_override`]).
    #[serde(skip)]
    pub discovery_types: std::collections::BTreeMap<&'static str, &'static str>,

    /// `(key, python type name)` for a `conf.py` `rst_prolog` or
    /// `rst_epilog` that is true and no `str`, which the typed fields
    /// cannot hold (they read `None`): Sphinx's reader raises
    /// `AttributeError` on its `splitlines` as it reads the first document
    /// (decision 13, [`crate::rst::ReadConfig::decoration_crash`]). A `-D`
    /// override, a `str`, clears its key's. Skipped by serde, it enters
    /// the cache fingerprint all the same (`builder::config_fingerprint`):
    /// it changes what every read does.
    #[serde(skip)]
    pub decoration_crashes: Vec<(String, String)>,

    /// For each key a whole `-D` override replaced in
    /// [`Self::conf_values`], the raw value it replaced there (`None` for
    /// none): Sphinx's `raw_config` entry, which it keeps apart from the
    /// overrides (`self._overrides`, `SP/sphinx/config.py:303-312`). A
    /// whole override wins Sphinx's read and the `.buildinfo` hash, so
    /// `conf_values` holds it; a dotted `-D` of the same name goes into
    /// the raw value beneath it, and crashes on that value alone
    /// ([`Self::entry_override_crash`]), whatever order the two come in.
    /// Diagnostic state like [`Self::conf_types`]: skipped by
    /// serde, which a `-D` override's round trip carries across.
    #[serde(skip)]
    pub raw_under_overrides: std::collections::BTreeMap<String, Option<serde_json::Value>>,

    /// `<table>.<key>` for each key a YAML or JSON file sets in one of this
    /// crate's own tables, `output`, `theme` and `optimization`, in the
    /// file's order (a JSON file's sorted): nothing reads them, which
    /// [`Self::html_notices`] says. A `-D` never names one.
    #[serde(skip)]
    pub native_table_keys: Vec<String>,

    /// Each value the HTML writer follows whose `conf.py` assignment this
    /// crate cannot evaluate, with the `<conf.py path>:<line>` of the last
    /// one: Sphinx's default, or the entries a `-A` or a dotted `-D` adds,
    /// stands for it, which [`Self::html_notices`] says unless a whole `-D`
    /// sets the value.
    #[serde(skip)]
    pub unevaluated_html_keys: Vec<(String, String)>,

    /// Whether `epub_copyright` is set, or may be: `conf.py` names it in a
    /// statement, evaluated or dropped, or a configuration file or a `-D`
    /// gives it. The list a corrected `copyright` leaves in it is reported
    /// only when it is not ([`Self::correct_copyright_year`]).
    #[serde(skip)]
    pub epub_copyright_set: bool,

    /// What is known of `epub_css_files`, whose default is
    /// `html_css_files`: by the rule of [`Self::epub_copyright_set`], but
    /// told apart from a value this crate knows. It decides which entries
    /// the `invalid css_file` records name.
    #[serde(skip)]
    pub epub_css_files_setting: Setting,

    /// The NOTICE texts, without their prefix, of the `-D` overrides whose
    /// name neither Sphinx's values nor those of the extensions this crate
    /// knows hold, while [`Self::extensions`] names others, which may
    /// register it ([`Self::apply_override`]): [`Self::html_notices`]
    /// returns them after its own.
    #[serde(skip)]
    pub override_notices: Vec<String>,

    // --- Object-signature / py-domain family (research spec §1-5, §7) ---
    //
    // The first ten keys below are rebuild category `'env'` in sphinx, i.e.
    // read-phase inputs: a change to any of them invalidates every parsed
    // document. `modindex_common_prefix` alone is `'html'` (`config.py:264`),
    // a write-phase key. All eleven still enter the build-cache fingerprint,
    // which hashes this whole struct minus
    // `builder::EXCLUDED_FROM_FINGERPRINT`: over-invalidating on the one
    // write-only key costs a rebuild, while under-invalidating on any of the
    // other ten would serve stale doctrees.
    /// `maximum_signature_line_length`, default `None` (`config.py:279-281`):
    /// the wrap threshold shared by the py/js/c/cpp object domains, behind
    /// each domain's own override. See [`crate::py::PySigConfig::max_len`]
    /// for how the two py keys combine.
    pub maximum_signature_line_length: Option<i64>,

    /// `python_maximum_signature_line_length`, default `None`
    /// (`domains/python/__init__.py:1108-1113`). An explicit `0` is *not*
    /// the same as unset: see [`crate::py::PySigConfig::max_len`].
    pub python_maximum_signature_line_length: Option<i64>,

    /// `python_trailing_comma_in_multi_line_signatures`, default `True`
    /// (`domains/python/__init__.py:1114-1119`).
    pub python_trailing_comma_in_multi_line_signatures: bool,

    /// `python_display_short_literal_types`, default `False`
    /// (`domains/python/__init__.py:1120-1122`).
    pub python_display_short_literal_types: bool,

    /// `python_use_unqualified_type_names`, default `False`
    /// (`domains/python/__init__.py:1105-1107`).
    pub python_use_unqualified_type_names: bool,

    /// `toc_object_entries`, default `True` (`config.py:250`).
    pub toc_object_entries: bool,

    /// `toc_object_entries_show_parents`, default `'domain'`, an
    /// `ENUM('domain', 'all', 'hide')` (`config.py:251-253`). Stored as the
    /// raw string because sphinx only *warns* about a value outside the
    /// enum and keeps it — see [`BuildConfig::validate`].
    pub toc_object_entries_show_parents: String,

    /// `add_function_parentheses`, default `True` (`config.py:248`) — the
    /// `fix_parens` roles (`:py:func:`, `:py:meth:`) append `()` to an
    /// implicit title, and object descriptions do the same for `_toc_name`.
    pub add_function_parentheses: bool,

    /// `add_module_names`, default `True` (`config.py:249`): whether a
    /// signature renders its module prefix.
    pub add_module_names: bool,

    /// `strip_signature_backslash`, default `False`
    /// (`directives/__init__.py:370-372`): strip backslashes out of a
    /// signature before it is measured and parsed.
    pub strip_signature_backslash: bool,

    /// `modindex_common_prefix`, default `[]` (`config.py:264`): module-name
    /// prefixes the python module index ignores when sorting. The one
    /// `'html'`-rebuild key in this family.
    pub modindex_common_prefix: Vec<String>,

    /// `intersphinx_mapping`, normalised and validated
    /// (`ext/intersphinx/_load.py:38-136`): project name -> (target URI,
    /// inventory locations). [`Self::init_intersphinx_mapping`] fills it
    /// from the `conf.py` value at `config-inited`, after the `-D`
    /// overrides, and only with `sphinx.ext.intersphinx` loaded; a mapping
    /// that fails validation is then an error, exactly as Sphinx's
    /// `ConfigError` aborts the build — see
    /// [`crate::intersphinx::validate_mapping`].
    pub intersphinx_mapping: crate::intersphinx::IntersphinxMapping,

    /// `intersphinx_disabled_reftypes`, default `['std:doc']`
    /// (`ext/intersphinx/__init__.py:79`). Entries are `domain:objtype`,
    /// `domain:*` or `*`, and they only ever block a *bare* reference: the
    /// `inv:target` and `:external:` forms bypass them.
    pub intersphinx_disabled_reftypes: Vec<String>,

    /// `intersphinx_resolve_self`, default `''` (`__init__.py:69`): the
    /// inventory name that means "this project", so `name:target` resolves
    /// locally instead of through an inventory.
    pub intersphinx_resolve_self: String,

    /// `intersphinx_cache_limit` in days, default 5 (`__init__.py:70`).
    /// Negative means a cached inventory never expires.
    pub intersphinx_cache_limit: i64,

    /// `intersphinx_timeout` in seconds, default `None` — which Sphinx
    /// passes to `requests` as no timeout at all (`__init__.py:71`).
    pub intersphinx_timeout: Option<f64>,

    /// `tls_verify`, default `True` (`config.py:286`).
    pub tls_verify: bool,

    /// `tls_cacerts`, default `None` (`config.py:287`): one CA bundle path,
    /// or a per-host mapping of them.
    pub tls_cacerts: Option<crate::intersphinx::TlsCacerts>,

    /// `user_agent`, default `None` (`config.py:288`) — unset means
    /// [`crate::intersphinx::DEFAULT_USER_AGENT`].
    pub user_agent: Option<String>,
}

/// The tables of a YAML or JSON configuration file that are this crate's
/// own ([`BuildConfig::native_table_keys`]).
const NATIVE_TABLES: [&str; 3] = ["output", "theme", "optimization"];

/// Sphinx's default `source_encoding` (`config.py:244`).
pub const DEFAULT_SOURCE_ENCODING: &str = crate::rst::DEFAULT_SOURCE_ENCODING;

/// The config keys whose only valid type is `bool` and that this crate
/// types, whose `-D` value takes Sphinx's bool grammar: `convert_overrides`
/// turns `'0'` and `'1'` into `False` and `True` and raises `ConfigError`
/// for anything else (`config.py:366-374`). Every such key of
/// [`html_config::CLASSIFICATION`] is here or, with no typed field of
/// Sphinx's shape, converted by [`BuildConfig::override_html_value`]. The
/// crate's other bool keys still also take `true`/`false`.
const STRICT_BOOL_KEYS: [&str; 18] = [
    "keep_warnings",
    "trim_doctest_flags",
    "smartquotes",
    "math_number_all",
    "math_numfig",
    "html_use_index",
    "html_copy_source",
    "html_show_sourcelink",
    "html_show_copyright",
    "html_show_sphinx",
    "numfig",
    "strip_signature_backslash",
    "add_function_parentheses",
    "toc_object_entries",
    "python_use_unqualified_type_names",
    "python_trailing_comma_in_multi_line_signatures",
    "python_display_short_literal_types",
    "add_module_names",
];

/// What [`BuildConfig::check_confval_types`] finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfvalCheck {
    /// Records with neither a location nor a type, in Sphinx's order.
    pub records: Vec<String>,
    /// The `ExtensionError` of a value the check crashes on, after them.
    pub crash: Option<crate::rst::SphinxCrash>,
}

/// What [`BuildConfig::html_config_inited`] leaves: the records in the
/// handlers' order, then at most one of the two ends.
#[derive(Debug)]
#[non_exhaustive]
pub struct ConfigInited {
    /// Records with neither a location nor a type.
    pub records: Vec<String>,
    /// A handler's `ConfigError`.
    pub error: Option<anyhow::Error>,
    /// The `ExtensionError` of a handler that crashes Sphinx.
    pub crash: Option<crate::rst::SphinxCrash>,
}

/// `smartquotes_excludes` as `SphinxSmartQuotes.is_available` reads it
/// (`SP/sphinx/transforms/__init__.py:383-397`): the two keys of a dict,
/// each read with `.get(key, [])` and tested with Python's `in`
/// ([`ExcludedNames`]): `name in builders` and `config.language in
/// languages`. Unset, the dict is Sphinx's default ([`Default`]:
/// `{'languages': ['ja', 'zh_CN', 'zh_TW'], 'builders': ['man', 'text']}`,
/// `config.py:291-295`); a dict that leaves a key out excludes nothing by
/// that key, which is what an empty list reads as.
///
/// A `conf.py` value that is no dict ([`Self::not_a_dict`]) has no `.get`,
/// which `is_available` calls first, before it tests `smartquotes`: Sphinx
/// crashes as it reads the first document, smart quotes on or off
/// (decision 13; [`crate::transforms::smartquotes::settings_for`]).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SmartquotesExcludes {
    /// The values of `language` the transform does not run for.
    #[serde(default)]
    pub languages: ExcludedNames,
    /// The names of the builders the transform does not run for
    /// ([`crate::builder::BuilderKind::name`]).
    #[serde(default)]
    pub builders: ExcludedNames,
    /// The Python type of a `conf.py` value that is no dict (`list`,
    /// `tuple`, `str`, `NoneType`, ...), on whose `.get` Sphinx raises
    /// `AttributeError`, and which `check_confval_types` reports
    /// (`expected `dict'`); `None` for a dict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_a_dict: Option<String>,
}

impl Default for SmartquotesExcludes {
    fn default() -> Self {
        let names = |values: &[&str]| {
            ExcludedNames::Names(values.iter().map(|value| value.to_string()).collect())
        };
        Self {
            languages: names(&["ja", "zh_CN", "zh_TW"]),
            builders: names(&["man", "text"]),
            not_a_dict: None,
        }
    }
}

impl SmartquotesExcludes {
    /// An empty dict, `{}`, whose keys both exclude nothing: what a dotted
    /// `-D smartquotes_excludes.<key>` override starts from when `conf.py`
    /// set no dict ([`BuildConfig::apply_override`]).
    pub fn empty() -> Self {
        Self {
            languages: ExcludedNames::default(),
            builders: ExcludedNames::default(),
            not_a_dict: None,
        }
    }
}

/// What this crate knows of the value of a setting it reads only to say
/// what Sphinx's handlers do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Setting {
    /// Nothing sets it: Sphinx's default stands.
    #[default]
    Unset,
    /// [`BuildConfig::conf_values`] holds its value.
    Known,
    /// It is set, or may be, to a value this crate does not know.
    Unknown,
}

/// One value of [`SmartquotesExcludes`], as Python's `name in value` tests
/// a name against it ([`Self::contains`]).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum ExcludedNames {
    /// A list or a tuple, or a dict, whose keys `in` tests: a name is in it
    /// when it is one of them, whole (`zh_CN` does not exclude `zh-CN`).
    Names(Vec<String>),
    /// A string, which `in` searches: a name is in it when it occurs in it
    /// (`'html' in 'dirhtml'`, `'en' in 'en_GB'`). A `-D
    /// smartquotes_excludes.<key>` override is one, the string as given
    /// ([`BuildConfig::apply_override`]).
    Text(String),
    /// Any other value (`None`, a number, a bool), by its Python type:
    /// `in` raises `TypeError` on it, which crashes Sphinx where the
    /// transform's availability test reaches it (decision 13).
    NotIterable {
        /// The value's Python type.
        not_iterable: String,
    },
}

impl Default for ExcludedNames {
    /// `[]`, what `.get(key, [])` gives for a key the dict leaves out.
    fn default() -> Self {
        ExcludedNames::Names(Vec::new())
    }
}

impl ExcludedNames {
    /// Python's `name in value`, or the message of the `TypeError` it
    /// raises on a value it cannot search ([`Self::NotIterable`]).
    pub fn contains(&self, name: &str) -> Result<bool, String> {
        match self {
            ExcludedNames::Names(names) => Ok(names.iter().any(|known| known == name)),
            ExcludedNames::Text(text) => Ok(text.contains(name)),
            ExcludedNames::NotIterable { not_iterable } => {
                Err(format!("argument of type '{not_iterable}' is not iterable"))
            }
        }
    }
}

/// The file type Sphinx reads with its reStructuredText parser, the only
/// one this crate reads.
const RESTRUCTUREDTEXT: &str = "restructuredtext";

/// `source_suffix` (`config.py:243`, default `{'.rst': 'restructuredtext'}`,
/// rebuild class `'env'`, typed `Any`) as `convert_source_suffix`
/// (`config.py:636-667`) leaves it at `config-inited`: every suffix a
/// document's file name ends with, in the order the configuration names
/// them, each with the file type that reads it. A string is the one
/// suffix and a list or a tuple its suffixes, each of type
/// `'restructuredtext'` (`dict.fromkeys`); a file type that is false
/// (`None`, `''`) reads as `'restructuredtext'` too (`get_filetype`,
/// `SP/sphinx/util/__init__.py:27-36`).
///
/// The order is data: the first suffix is what `doc2path` appends to a
/// name the project has no file for (`Project._first_source_suffix`,
/// `SP/sphinx/project.py:34`, `:114-128`), and of the suffixes a file name
/// ends with, the first is the one its docname drops (`path2doc`, `:94-112`).
/// It serializes as a list of `[suffix, file type]` pairs, which keeps it
/// where a JSON object would not: `serde_json` keeps an object's keys
/// sorted, and the configuration's own fingerprint and every `-D` override
/// pass through one ([`BuildConfig::apply_override`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSuffix(Vec<(String, String)>);

impl Default for SourceSuffix {
    /// `{'.rst': 'restructuredtext'}`.
    fn default() -> Self {
        SourceSuffix(vec![(".rst".to_string(), RESTRUCTUREDTEXT.to_string())])
    }
}

impl SourceSuffix {
    /// `-D source_suffix=<text>`: the option is typed `Any`, so
    /// `convert_overrides` passes the text as given (`config.py:354-358`)
    /// and `convert_source_suffix` makes it the one suffix `{text:
    /// 'restructuredtext'}`. No comma splits it.
    pub fn from_override(text: &str) -> Self {
        SourceSuffix(vec![(text.to_string(), RESTRUCTUREDTEXT.to_string())])
    }

    /// `convert_source_suffix` over a configuration value in its JSON form
    /// (a `conf.py` literal, an oracle fixture's `conf`): a string is one
    /// suffix, a list (or tuple) one per distinct item, a dict its entries,
    /// each with its value as the file type, a false one
    /// `'restructuredtext'`. A JSON object keeps its keys sorted, which is
    /// not always the order a dict was written in ([`Self::in_order`]).
    ///
    /// Any other value is the `ConfigError` Sphinx raises
    /// (`config.py:662-667`). A list holding an item that is not a string
    /// is one Sphinx crashes on (decision 13), where [`SourceSuffixError`]
    /// says.
    pub fn from_conf_value(value: &serde_json::Value) -> Result<Self, SourceSuffixError> {
        use serde_json::Value;
        let mut entries = Vec::new();
        match value {
            Value::String(suffix) => insert_suffix(&mut entries, suffix, RESTRUCTUREDTEXT),
            Value::Array(items) => {
                // `dict.fromkeys` hashes every item first, then discovery
                // tests file names against the keys in order.
                if let Some(item) = items
                    .iter()
                    .find(|item| matches!(item, Value::Array(_) | Value::Object(_)))
                {
                    return Err(SourceSuffixError::Unhashable(
                        crate::python_config::python_type_name(item).to_string(),
                    ));
                }
                for item in items {
                    let Value::String(suffix) = item else {
                        return Err(SourceSuffixError::NotAString(
                            crate::python_config::python_type_name(item).to_string(),
                        ));
                    };
                    insert_suffix(&mut entries, suffix, RESTRUCTUREDTEXT);
                }
            }
            Value::Object(map) => {
                for (suffix, filetype) in map {
                    let filetype = match filetype {
                        Value::String(filetype) if !filetype.is_empty() => filetype.clone(),
                        Value::Null | Value::Bool(false) | Value::String(_) => {
                            RESTRUCTUREDTEXT.to_string()
                        }
                        Value::Number(number) if number.as_f64() == Some(0.0) => {
                            RESTRUCTUREDTEXT.to_string()
                        }
                        Value::Array(items) if items.is_empty() => RESTRUCTUREDTEXT.to_string(),
                        Value::Object(map) if map.is_empty() => RESTRUCTUREDTEXT.to_string(),
                        other => python_literal(other),
                    };
                    insert_suffix(&mut entries, suffix, &filetype);
                }
            }
            other => {
                return Err(SourceSuffixError::Config(format!(
                    "The config value `source_suffix' expects a dictionary, a string, or a \
                     list of strings. Got `{}' instead (type <class '{}'>).",
                    python_literal(other),
                    crate::python_config::python_type_name(other)
                )))
            }
        }
        Ok(SourceSuffix(entries))
    }

    /// [`Self::from_conf_value`] over the `conf` of an oracle fixture, whose
    /// generators write every JSON object with its keys sorted
    /// (`sort_keys=True`): a dict of more than one suffix has lost the order
    /// Sphinx read it in, and with it the first suffix, so it is refused
    /// rather than read in an order Sphinx did not see. A string, a list
    /// and a dict of one suffix read as `conf.py`'s do.
    pub fn from_fixture_conf(value: &serde_json::Value) -> Result<Self, String> {
        if let serde_json::Value::Object(map) = value {
            if map.len() > 1 {
                return Err(format!(
                    "a dict of {} suffixes cannot be read from an oracle fixture: its keys are \
                     sorted, which loses the order Sphinx read them in, and with it the first \
                     suffix",
                    map.len()
                ));
            }
        }
        Self::from_conf_value(value).map_err(|error| error.to_string())
    }

    /// The entries in the order `order` names their suffixes: the order a
    /// `conf.py` dict was written in, which its JSON form does not keep
    /// ([`Self::from_conf_value`]). A suffix `order` leaves out keeps its
    /// place after the ones it names.
    pub fn in_order(mut self, order: &[String]) -> Self {
        self.0.sort_by_key(|(suffix, _)| {
            order
                .iter()
                .position(|named| named == suffix)
                .unwrap_or(usize::MAX)
        });
        self
    }

    /// The suffixes, in order.
    pub fn suffixes(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(suffix, _)| suffix.as_str())
    }

    /// `Project._first_source_suffix`: what `doc2path` appends to a name
    /// the project has no file for, `''` when there is no suffix.
    pub fn first(&self) -> &str {
        self.suffixes().next().unwrap_or_default()
    }

    /// `Project.path2doc` (`SP/sphinx/project.py:94-112`) over `relative`,
    /// a path relative to the source directory with `/` as its separator:
    /// the path less the first suffix its file name ends with, or `None`
    /// when it ends with none, or when nothing is left, which Sphinx's
    /// callers take for no document.
    pub fn docname(&self, relative: &str) -> Option<String> {
        let name = relative.rsplit('/').next().unwrap_or(relative);
        let suffix = self.suffixes().find(|suffix| name.ends_with(suffix))?;
        let docname = &relative[..relative.len() - suffix.len()];
        (!docname.is_empty()).then(|| docname.to_string())
    }

    /// `get_filetype` (`SP/sphinx/util/__init__.py:27-36`) over the path
    /// of a document's file: the first suffix the path ends with, and its
    /// file type.
    pub fn filetype(&self, path: &str) -> Option<(&str, &str)> {
        self.0
            .iter()
            .find(|(suffix, _)| path.ends_with(suffix.as_str()))
            .map(|(suffix, filetype)| (suffix.as_str(), filetype.as_str()))
    }

    /// Whether `filetype` is `'restructuredtext'`, the one file type this
    /// crate reads.
    pub fn is_restructuredtext(filetype: &str) -> bool {
        filetype == RESTRUCTUREDTEXT
    }
}

/// A `conf.py` `source_suffix` Sphinx 9.1.0 cannot use, by where it fails
/// ([`SourceSuffix::from_conf_value`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceSuffixError {
    /// Neither a string, a list (or a tuple) nor a dict: the `ConfigError`
    /// `convert_source_suffix` raises at `config-inited`
    /// (`config.py:662-667`; [`BuildConfig::check_source_suffix`]).
    Config(String),
    /// A list holding an item Python cannot hash, of the Python type named
    /// (`list`, `dict`): `dict.fromkeys` raises `TypeError` in
    /// `convert_source_suffix`, which Sphinx reports as its `config-inited`
    /// handler's `ExtensionError` (decision 13;
    /// [`BuildConfig::source_suffix_config_crash`]). A tuple, which Python
    /// hashes, reads as a list: its JSON form is an array too.
    Unhashable(String),
    /// A list holding an item that is no string, of the Python type named
    /// (`int`, `float`, `bool`, `NoneType`): Sphinx keeps it as a suffix,
    /// and its discovery raises `TypeError` once it tests a file name
    /// against it (`Project.path2doc`, decision 13;
    /// [`BuildConfig::source_suffix_discovery_crash`]).
    NotAString(String),
}

impl std::fmt::Display for SourceSuffixError {
    /// The `ConfigError`'s message, or the `TypeError`'s.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceSuffixError::Config(message) => f.write_str(message),
            SourceSuffixError::Unhashable(type_name) => {
                write!(f, "unhashable type: '{type_name}'")
            }
            SourceSuffixError::NotAString(type_name) => write!(
                f,
                "endswith first arg must be str or a tuple of str, not {type_name}"
            ),
        }
    }
}

/// `dict[suffix] = filetype`: a new suffix goes last, a known one keeps its
/// place and takes the new type.
fn insert_suffix(entries: &mut Vec<(String, String)>, suffix: &str, filetype: &str) {
    match entries.iter_mut().find(|(known, _)| known == suffix) {
        Some((_, known)) => *known = filetype.to_string(),
        None => entries.push((suffix.to_string(), filetype.to_string())),
    }
}

/// `repr(value)` of a configuration value in its JSON form, as Python
/// prints the literal it was.
fn python_literal(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(number) => crate::pyformat::number_str(number),
        Value::String(text) => crate::utils::py_repr_str(text),
        Value::Array(items) => format!(
            "[{}]",
            items
                .iter()
                .map(python_literal)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, value)| format!(
                    "{}: {}",
                    crate::utils::py_repr_str(key),
                    python_literal(value)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

impl Serialize for SourceSuffix {
    /// `[[suffix, file type], ...]`, in order.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SourceSuffix {
    /// The list of pairs [`Serialize`] writes, or, in a YAML or JSON
    /// configuration file, the forms `conf.py` takes: a string, a list of
    /// strings, or a map from suffix to file type (`null` for
    /// `'restructuredtext'`), in the order the file writes it.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Item {
            Suffix(String),
            Typed(String, Option<String>),
        }

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = SourceSuffix;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter
                    .write_str("a suffix, a list of suffixes, or a map of suffixes to file types")
            }

            fn visit_str<E: serde::de::Error>(self, suffix: &str) -> Result<SourceSuffix, E> {
                Ok(SourceSuffix::from_override(suffix))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<SourceSuffix, A::Error> {
                let mut entries = Vec::new();
                while let Some(item) = seq.next_element::<Item>()? {
                    let (suffix, filetype) = match item {
                        Item::Suffix(suffix) => (suffix, None),
                        Item::Typed(suffix, filetype) => (suffix, filetype),
                    };
                    let filetype = filetype.filter(|filetype| !filetype.is_empty());
                    insert_suffix(
                        &mut entries,
                        &suffix,
                        filetype.as_deref().unwrap_or(RESTRUCTUREDTEXT),
                    );
                }
                Ok(SourceSuffix(entries))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<SourceSuffix, A::Error> {
                let mut entries = Vec::new();
                while let Some((suffix, filetype)) = map.next_entry::<String, Option<String>>()? {
                    let filetype = filetype.filter(|filetype| !filetype.is_empty());
                    insert_suffix(
                        &mut entries,
                        &suffix,
                        filetype.as_deref().unwrap_or(RESTRUCTUREDTEXT),
                    );
                }
                Ok(SourceSuffix(entries))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// `deprecate_source_encoding` (`config.py:886-896`, a `config-inited`
/// handler at priority 790): the encodings it does NOT warn about.
const UTF8_SPELLINGS: [&str; 3] = ["utf-8", "utf-8-sig", "utf8"];

/// The three values `toc_object_entries_show_parents` accepts —
/// `ENUM('domain', 'all', 'hide')` (`config.py:251-253`), in sphinx's own
/// registration order.
pub const TOC_OBJECT_ENTRIES_SHOW_PARENTS: [&str; 3] = ["domain", "all", "hide"];

/// Sphinx's `numfig_format` defaults (`config.py:682-693`), which user
/// entries merge over.
pub fn default_numfig_format() -> std::collections::BTreeMap<String, String> {
    [
        ("section", "Section %s"),
        ("figure", "Fig. %s"),
        ("table", "Table %s"),
        ("code-block", "Listing %s"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OutputConfig {
    /// Output HTML format
    pub html_theme: String,

    /// Enable syntax highlighting
    pub syntax_highlighting: bool,

    /// Syntax highlighting theme
    pub highlight_theme: String,

    /// Generate search index
    pub search_index: bool,

    /// Minify output HTML
    pub minify_html: bool,

    /// Compress output files
    pub compress_output: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeConfig {
    /// Theme name
    pub name: String,

    /// Theme-specific configuration
    pub options: serde_json::Value,

    /// Custom CSS files
    pub custom_css: Vec<PathBuf>,

    /// Custom JavaScript files
    pub custom_js: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OptimizationConfig {
    /// Enable parallel processing
    pub parallel_processing: bool,

    /// Enable incremental builds
    pub incremental_builds: bool,

    /// Cache parsed documents
    pub document_caching: bool,

    /// Optimize images
    pub image_optimization: bool,

    /// Bundle assets
    pub asset_bundling: bool,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            parallel_jobs: None,
            max_cache_size_mb: 500,
            cache_expiration_hours: 24,
            output: OutputConfig::default(),
            theme: ThemeConfig::default(),
            extensions: vec![
                "sphinx.ext.autodoc".to_string(),
                "sphinx.ext.viewcode".to_string(),
                "sphinx.ext.intersphinx".to_string(),
            ],
            template_dirs: vec![],
            static_dirs: vec![],
            optimization: OptimizationConfig::default(),

            // Sphinx-compatible defaults
            project: "Sphinx Ultra Project".to_string(),
            // Sphinx defaults both values to the empty string when conf.py
            // does not define them. Keep None here so artifact headers use
            // that same default while explicit conf.py values remain intact.
            version: None,
            release: None,
            today: String::new(),
            today_fmt: None,
            copyright: Some("2024, Sphinx Ultra".to_string()),
            language: Some("en".to_string()),
            root_doc: Some("index".to_string()),
            html_style: vec!["sphinx_rtd_theme.css".to_string()],
            html_css_files: vec![],
            html_js_files: vec![],
            html_static_path: vec![PathBuf::from("_static")],
            html_extra_path: vec![],
            html_logo: None,
            html_favicon: None,
            html_title: None,
            html_short_title: None,
            html_show_copyright: Some(true),
            html_show_sphinx: Some(true),
            html_copy_source: Some(true),
            html_show_sourcelink: Some(true),
            html_sourcelink_suffix: Some(".txt".to_string()),
            html_use_index: Some(true),
            html_use_opensearch: Some(false),
            html_last_updated_fmt: Some("%b %d, %Y".to_string()),
            templates_path: vec![PathBuf::from("_templates")],

            // Warning handling
            fail_on_warning: false,

            // File pattern matching (Sphinx compatibility)
            include_patterns: vec!["**".to_string()],
            exclude_patterns: vec![],

            nitpicky: false,
            nitpick_ignore: vec![],
            nitpick_ignore_regex: vec![],
            tags: vec![],
            doctree_dir: None,
            html_context: std::collections::BTreeMap::new(),
            conf_values: std::collections::BTreeMap::new(),
            conf_literals: std::collections::BTreeMap::new(),
            validate_directives: true,
            suppress_warnings: Vec::new(),
            show_warning_types: true,
            keep_warnings: false,
            smartquotes: true,
            smartquotes_action: "qDe".to_string(),
            smartquotes_excludes: SmartquotesExcludes::default(),
            trim_doctest_flags: true,
            primary_domain: Some("py".to_string()),
            highlight_language: "default".to_string(),
            default_role: None,
            manpages_url: None,
            rst_prolog: None,
            rst_epilog: None,
            math_number_all: false,
            math_eqref_format: None,
            math_numfig: true,
            math_numsep: ".".to_string(),

            numfig: false,
            numfig_format: default_numfig_format(),
            numfig_secnum_depth: 1,
            source_encoding: DEFAULT_SOURCE_ENCODING.to_string(),
            source_suffix: SourceSuffix::default(),
            source_suffix_error: None,
            conf_types: std::collections::BTreeMap::new(),
            unevaluable: Vec::new(),
            config_crashes: Vec::new(),
            discovery_types: std::collections::BTreeMap::new(),
            decoration_crashes: Vec::new(),
            raw_under_overrides: std::collections::BTreeMap::new(),
            native_table_keys: Vec::new(),
            unevaluated_html_keys: Vec::new(),
            epub_copyright_set: false,
            epub_css_files_setting: Setting::Unset,
            override_notices: Vec::new(),

            // Object-signature / py-domain family, probe-verified against
            // sphinx 9.1.0 (task-2 brief, "Probe outcomes").
            maximum_signature_line_length: None,
            python_maximum_signature_line_length: None,
            python_trailing_comma_in_multi_line_signatures: true,
            python_display_short_literal_types: false,
            python_use_unqualified_type_names: false,
            toc_object_entries: true,
            toc_object_entries_show_parents: "domain".to_string(),
            add_function_parentheses: true,
            add_module_names: true,
            strip_signature_backslash: false,
            modindex_common_prefix: Vec::new(),

            intersphinx_mapping: Default::default(),
            intersphinx_disabled_reftypes: vec!["std:doc".to_string()],
            intersphinx_resolve_self: String::new(),
            intersphinx_cache_limit: 5,
            intersphinx_timeout: None,
            tls_verify: true,
            tls_cacerts: None,
            user_agent: None,
        }
    }
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            html_theme: "sphinx_rtd_theme".to_string(),
            syntax_highlighting: true,
            highlight_theme: "github".to_string(),
            search_index: true,
            minify_html: false,
            compress_output: false,
        }
    }
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            name: "sphinx_rtd_theme".to_string(),
            options: serde_json::json!({}),
            custom_css: vec![],
            custom_js: vec![],
        }
    }
}

impl Default for OptimizationConfig {
    fn default() -> Self {
        Self {
            parallel_processing: true,
            incremental_builds: true,
            document_caching: true,
            image_optimization: false,
            asset_bundling: false,
        }
    }
}

impl BuildConfig {
    pub fn from_file<P: AsRef<std::path::Path>>(path: P) -> Result<Self> {
        let path = path.as_ref();

        // Sphinx projects configure via conf.py; route it to the Python
        // config parser so `--config conf.py` behaves like auto-detection.
        let is_python = path.file_name().and_then(|s| s.to_str()) == Some("conf.py")
            || path.extension().and_then(|s| s.to_str()) == Some("py");
        if is_python {
            return Self::from_conf_py(path);
        }

        let content = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("cannot read config file {}: {e}", path.display()))?;
        let invalid = |e: &dyn std::fmt::Display| {
            anyhow::anyhow!("invalid config file {}: {e}", path.display())
        };
        // The typed read goes first and over the text: it reads a plain
        // YAML scalar as the text it is where the field is a `str`
        // (`version: 1.10`), and its errors name the line. An entry with a
        // value JSON cannot hold is left out of the second.
        let is_yaml = matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("yaml" | "yml")
        );
        let (mut config, entries): (Self, Vec<_>) = if is_yaml {
            let config = serde_yaml::from_str(&content).map_err(|e| invalid(&e))?;
            let file: serde_yaml::Value =
                serde_yaml::from_str(&content).map_err(|e| invalid(&e))?;
            let mut texts = ScalarTexts::of(&file, &content);
            let entries = file.as_mapping().into_iter().flatten();
            let entries = entries.filter_map(|(key, value)| {
                let key = key.as_str()?;
                let literal = match texts.remove(key) {
                    Some(text) => PyLiteral::Str(text),
                    None => literal_of_yaml(value)?,
                };
                Some((key.to_string(), literal))
            });
            (config, entries.collect())
        } else {
            let config = serde_json::from_str(&content).map_err(|e| invalid(&e))?;
            let file: serde_json::Value =
                serde_json::from_str(&content).map_err(|e| invalid(&e))?;
            let entries = file.as_object().into_iter().flatten();
            let entries = entries.map(|(key, value)| {
                let literal = match value {
                    serde_json::Value::Number(_) | serde_json::Value::Bool(_)
                        if file_scalar_is_text(key) =>
                    {
                        PyLiteral::Str(value.to_string())
                    }
                    _ => literal_of_json(value),
                };
                (key.clone(), literal)
            });
            (config, entries.collect())
        };
        config.take_file_entries(entries)?;
        Ok(config)
    }

    /// The top-level entries of a YAML or JSON configuration file, in its
    /// order, that [`Self::conf_values`] and [`Self::conf_literals`] hold as
    /// they hold `conf.py`'s: those named as a value of
    /// [`html_config::CLASSIFICATION`]. The keys of the native tables go to
    /// [`Self::native_table_keys`]. A null is an unset value: the file is no
    /// input of Sphinx's, which crashes on the `None` of a `conf.py` for
    /// many a key, and [`Self::save_to_file`] writes what is unset as one.
    /// Only a null `language` stays, for its record
    /// ([`Self::language_none_record`]).
    fn take_file_entries(&mut self, entries: Vec<(String, PyLiteral)>) -> Result<()> {
        let typed = serde_json::to_value(&*self)?;
        for (name, literal) in entries {
            if literal == PyLiteral::None && name != "language" {
                continue;
            }
            self.epub_copyright_set |= name == "epub_copyright";
            if name == "epub_css_files" {
                self.epub_css_files_setting = Setting::Unknown;
            }
            if NATIVE_TABLES.contains(&name.as_str()) {
                if let PyLiteral::Dict(items) = &literal {
                    self.native_table_keys
                        .extend(items.iter().map(|(key, _)| format!("{name}.{key}")));
                }
            } else if html_config::classified(&name).is_some() {
                let literal = as_typed(literal, typed.get(&name));
                self.set_conf_literal(&name, literal);
                // `false` is this crate's own way to turn it off: Sphinx's
                // value is a `str`.
                if name == "html_use_opensearch" {
                    self.conf_types.remove(&name);
                }
            }
        }
        // One setting under two names, `master_doc` first; the typed field
        // is `root_doc`'s.
        if let Some(root) = self.conf_values.get("master_doc").and_then(|v| v.as_str()) {
            self.root_doc = Some(root.to_string());
        }
        // The `.buildinfo` hash reads the typed field, which so holds an
        // int outside `i64` as `conf_values` does.
        if let Some(PyLiteral::Dict(items)) = self.conf_literals.get("html_context") {
            self.html_context = items
                .iter()
                .map(|(key, value)| (key.clone(), value.to_json()))
                .collect();
        }
        Ok(())
    }

    /// Load configuration from a Sphinx conf.py file
    pub fn from_conf_py<P: AsRef<std::path::Path>>(conf_py_path: P) -> Result<Self> {
        let conf_py_path = conf_py_path.as_ref();
        let mut parser = PythonConfigParser::new()?;
        let parsed = parser.parse_conf_py(conf_py_path);
        if let Some(Unloadable { line, reason }) = parser.unloadable() {
            // A value left unevaluated ends this build too
            // ([`Self::check_evaluated`]), unless a `-D` override, not known
            // here, replaces it: nothing is said of the build then.
            let goes_on = parsed
                .as_ref()
                .is_ok_and(|parsed| parsed.unevaluable.is_empty());
            let build = match goes_on {
                true => "; sphinx-ultra builds with the values it can read",
                false => "",
            };
            crate::html::notice(&format!(
                "{}:{line}: Sphinx cannot load this conf.py ({reason}) and stops with a \
                 configuration error{build}",
                conf_py_path.display()
            ));
        }
        // Silent dropping is banned: surface every construct the parser
        // could not handle, before the configuration error a value it must
        // evaluate and cannot makes. A value the HTML writer follows, which
        // so has Sphinx's default, is named by [`Self::html_notices`], once
        // the overrides are in; not one an evaluated assignment gives
        // another value.
        let default_stands = |key: &str| {
            html_config::classified(key)
                .is_some_and(|row| row.support == html_config::Support::Implemented)
                && parsed
                    .as_ref()
                    .is_ok_and(|parsed| !parsed.raw_values.contains_key(key))
        };
        let mut unevaluated: Vec<(String, String)> = Vec::new();
        for warning in parser.warnings() {
            let place = format!("{}:{}", conf_py_path.display(), warning.line);
            match &warning.key {
                Some(key) if default_stands(key) => {
                    unevaluated.retain(|(noted, _)| noted != key);
                    unevaluated.push((key.clone(), place));
                }
                _ => crate::html::notice(&format!("{place}: {}", warning.message)),
            }
        }
        let mut config = parsed?.to_build_config()?;
        config.unevaluated_html_keys = unevaluated;
        config.epub_copyright_set = parser.setting("epub_copyright") != Setting::Unset;
        config.epub_css_files_setting = parser.setting("epub_css_files");
        Ok(config)
    }

    /// Try to auto-detect and load configuration from various sources
    pub fn auto_detect<P: AsRef<std::path::Path>>(source_dir: P) -> Result<Self> {
        let source_dir = source_dir.as_ref();

        // Try conf.py first (Sphinx standard)
        let conf_py_path = source_dir.join("conf.py");
        if conf_py_path.exists() {
            return Self::from_conf_py(conf_py_path);
        }

        // Try sphinx-ultra.yaml
        let yaml_path = source_dir.join("sphinx-ultra.yaml");
        if yaml_path.exists() {
            return Self::from_file(yaml_path);
        }

        // Try sphinx-ultra.yml
        let yml_path = source_dir.join("sphinx-ultra.yml");
        if yml_path.exists() {
            return Self::from_file(yml_path);
        }

        // Try sphinx-ultra.json
        let json_path = source_dir.join("sphinx-ultra.json");
        if json_path.exists() {
            return Self::from_file(json_path);
        }

        // Return default configuration
        Ok(Self::default())
    }

    /// Sphinx's `check_confval_types` pass, which runs once at
    /// `config-inited` — after `conf.py` *and* after every `-D` override —
    /// and reports values outside a setting's declared type or enum.
    ///
    /// It **warns**; it does not fail. A rejected value is left in place and
    /// the build carries on with it (probe E of the task-2 brief:
    /// `-D toc_object_entries_show_parents=bogus` builds successfully with
    /// `config.toc_object_entries_show_parents == 'bogus'`). Returns the
    /// warning texts so the caller can log them, write them to `-w`, and
    /// count them toward `-W`, like every other config-time warning.
    ///
    /// Sphinx renders the candidate set as a python `frozenset` repr, whose
    /// element order is hash-order and therefore varies between processes
    /// (verified: three runs, three orders). The registration order is used
    /// here instead, which is the only deterministic choice.
    ///
    /// The `config-inited` handlers run in priority order, which fixes the
    /// order of the warnings: `deprecate_source_encoding` (790) before
    /// `check_confval_types` (800), and inside the latter the options in
    /// registration order — `exclude_patterns` and `include_patterns`
    /// (`config.py:245-246`) before `toc_object_entries_show_parents`
    /// (`config.py:251`) before `templates_path` (`:259`) and
    /// `maximum_signature_line_length` (`config.py:279`) before the py
    /// domain's `python_maximum_signature_line_length`
    /// ([`Self::check_confval_types`]).
    ///
    /// `check_primary_domain` (800, registered after
    /// `check_confval_types`, `config.py:854-858`) closes the list: a
    /// `primary_domain` that names no registered domain warns. Sphinx then
    /// sets it to `None`; [`crate::rst::ReadConfig`] reads such a name as
    /// no domain anyway.
    ///
    /// The two halves, [`Self::validate_source_encoding`] (790) and
    /// [`Self::validate_confval_types`] (800, `sphinx.config`'s), are
    /// apart in a build: the HTML builder's 800 handlers run between them,
    /// and `correct_copyright_year` before the second.
    pub fn validate(&self) -> Vec<String> {
        let mut warnings = self.validate_source_encoding();
        warnings.extend(self.validate_confval_types());
        warnings
    }

    /// [`Self::validate`]'s first half: `deprecate_source_encoding`
    /// (`config-inited` @790), and this crate's own note on a codec it
    /// cannot decode.
    pub fn validate_source_encoding(&self) -> Vec<String> {
        let mut warnings = Vec::new();

        // config-inited @790: `deprecate_source_encoding`. Byte-exact.
        if !UTF8_SPELLINGS.contains(&self.source_encoding.to_lowercase().as_str()) {
            warnings.push(
                "Support for source encodings other than UTF-8 is deprecated and will be \
                 removed in Sphinx 10. Please comment at \
                 https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a problem."
                    .to_string(),
            );
        }
        // This crate's own check (sphinx has none — it raises `LookupError`
        // at the first file it opens): a codec outside the include
        // directives' table cannot be decoded here, and the parser falls
        // back to the default rather than mis-decoding silently.
        if !crate::rst::block::is_supported_encoding(&self.source_encoding) {
            warnings.push(format!(
                "source_encoding '{}' is not an encoding sphinx-ultra can decode \
                 (utf-8, utf-8-sig, ascii, latin-1); included files will be read as \
                 '{DEFAULT_SOURCE_ENCODING}'",
                self.source_encoding
            ));
        }
        warnings
    }

    /// [`Self::validate`]'s second half: `check_confval_types`, then
    /// `check_primary_domain` (`config-inited` @800, registered by
    /// `sphinx.config` in that order, after `correct_copyright_year`).
    /// The first may end the event ([`Self::project_type_crash`]), and the
    /// second then does not run.
    pub fn validate_confval_types(&self) -> Vec<String> {
        let ConfvalCheck {
            records: mut warnings,
            crash,
        } = self.check_confval_types();
        if crash.is_some() {
            return warnings;
        }
        // config-inited @800: `check_primary_domain`, registered after
        // `check_confval_types`.
        if let Some(primary_domain) = self
            .primary_domain
            .as_deref()
            .filter(|name| !name.is_empty())
        {
            if crate::rst::roles::DomainId::from_name(primary_domain).is_none() {
                warnings.push(format!(
                    "primary_domain {} not found, ignored.",
                    crate::utils::py_repr_str(primary_domain)
                ));
            }
        }
        warnings
    }

    /// Sphinx's `check_confval_types` (`SP/sphinx/config.py:775-847`) over
    /// every value the build registers, in the order it registers them:
    /// a record for each value of [`Self::conf_types`] whose type is neither
    /// its default's, nor one of its valid types, nor shares a base with its
    /// default's, and for each one outside its `ENUM`. A value nothing sets
    /// has its default's type.
    ///
    /// Sphinx prints the candidates of an `ENUM` in the hash order of the
    /// run; here they are in the order its source gives them.
    ///
    /// The check ends at the first value it raises on: one an `ENUM` cannot
    /// be matched against, or one whose default is computed from a setting
    /// of the wrong type, whether the value is set or not.
    pub fn check_confval_types(&self) -> ConfvalCheck {
        // The check rewrites a list that may be a tuple or a frozenset
        // (`:817-820`), which a default that is that value then has.
        let mut types = self.conf_types.clone();
        let mut records = Vec::new();
        for row in registered_values(&self.extensions) {
            match self.check_confval(row, &mut types) {
                Ok(record) => records.extend(record),
                Err(cause) => {
                    let crash = crate::rst::SphinxCrash::extension_error(
                        "Extension error (sphinx.config)",
                        "check_confval_types",
                        "config-inited",
                        &cause,
                    );
                    return ConfvalCheck {
                        records,
                        crash: Some(crash),
                    };
                }
            }
        }
        ConfvalCheck {
            records,
            crash: None,
        }
    }

    /// One turn of [`Self::check_confval_types`]: the record about the value
    /// of `row`, or the message of the exception it raises.
    fn check_confval(
        &self,
        row: &ConfVal,
        types: &mut std::collections::BTreeMap<String, &'static str>,
    ) -> std::result::Result<Option<String>, String> {
        let name = row.name;
        self.compute_default(name, types)?;
        let holder = self.holder(name);
        let Some(&type_name) = types.get(holder) else {
            return Ok(None);
        };
        let default = self.default_type(row, types);
        let valid = match row.valid {
            ValidTypes::Any => return Ok(None),
            ValidTypes::Enum(candidates) => {
                let Some(value) = self.held_literal(holder, type_name) else {
                    return Ok(None);
                };
                let accepted = enum_matches(candidates, &value, type_name)?;
                return Ok((!accepted).then(|| outside_enum(name, candidates, &value, type_name)));
            }
            ValidTypes::Types(valid) => valid,
        };
        if default == Some(PyType::NoneType) && valid.is_empty() {
            return Ok(None);
        }
        let given = PyType::of(type_name);
        if given.is_some() && given == default {
            return Ok(None);
        }
        if given.is_some_and(|given| valid.contains(&given)) {
            let rewritten = match type_name {
                "list" | "tuple" if valid.contains(&PyType::FrozenSet) => Some("frozenset"),
                "list" if valid.contains(&PyType::Tuple) => Some("tuple"),
                _ => None,
            };
            if let Some(rewritten) = rewritten {
                types.insert(holder.to_string(), rewritten);
            }
            return Ok(None);
        }
        // `{*type(value).__bases__, type(value)} & {*type(default).__bases__}`
        if let (Some(given), Some(default)) = (given, default) {
            let shared = |kind: &PyType| *kind == given || given.bases().contains(kind);
            if default.bases().iter().any(shared) {
                return Ok(None);
            }
        }
        let spelled: Vec<String> = valid
            .iter()
            .map(|kind| format!("`{}'", kind.name()))
            .collect();
        let expected = match spelled.as_slice() {
            [] => {
                let default = default.map_or("object", PyType::name);
                return Ok(Some(format!(
                    "The config value `{name}' has type `{type_name}', defaults to `{default}'."
                )));
            }
            [first, second, others @ .., last] => {
                let first = [first, second].into_iter().chain(others);
                let first: Vec<&str> = first.map(String::as_str).collect();
                format!("{}, or {last}", first.join(", "))
            }
            few => few.join(" or "),
        };
        Ok(Some(format!(
            "The config value `{name}' has type `{type_name}'; expected {expected}."
        )))
    }

    /// The exceptions of the functions that compute the default of `name`,
    /// which the check calls whether the value is set or not: `make_filename`
    /// over `project` (`SP/sphinx/builders/epub3.py:292-297`), then
    /// `default_latex_engine` over `language` and `default_latex_documents`
    /// over `latex_engine` and `author`
    /// (`SP/sphinx/builders/latex/__init__.py:548-587`). The others read
    /// nothing these have not read before them.
    fn compute_default(
        &self,
        name: &str,
        types: &std::collections::BTreeMap<String, &'static str>,
    ) -> std::result::Result<(), String> {
        let mistyped = |name: &str| types.get(name).copied().filter(|kind| *kind != "str");
        let cause = match name {
            "epub_basename" => mistyped("project").map(no_text),
            "latex_engine" => mistyped("language").map(|kind| match kind {
                "bytes" => "startswith first arg must be bytes or a tuple of bytes, not str".into(),
                kind => format!("'{kind}' object has no attribute 'startswith'"),
            }),
            "latex_documents" => {
                let engine = types
                    .get("latex_engine")
                    .and_then(|kind| self.held_literal("latex_engine", kind));
                let unhashable = engine.as_ref().and_then(unhashable);
                let author = || {
                    mistyped("author").map(|kind| match kind {
                        "bytes" => "a bytes-like object is required, not 'dict'".into(),
                        kind => format!("'{kind}' object has no attribute 'translate'"),
                    })
                };
                unhashable.or_else(author)
            }
            _ => None,
        };
        cause.map_or(Ok(()), Err)
    }

    /// The name under which the value of `name` is held: for a setting with
    /// two names, the one that wins ([`html_config::ALIASES`]).
    fn holder<'a>(&self, name: &'a str) -> &'a str {
        for (winner, other) in html_config::ALIASES {
            if name == winner || name == other {
                return match self.conf_values.contains_key(winner) {
                    true => winner,
                    false => other,
                };
            }
        }
        name
    }

    /// The type of the default of `row`; `None` for one of no type
    /// [`PyType`] names.
    fn default_type(
        &self,
        row: &ConfVal,
        types: &std::collections::BTreeMap<String, &'static str>,
    ) -> Option<PyType> {
        match row.default {
            ConfDefault::Value(kind) | ConfDefault::Computed(kind) => Some(kind),
            ConfDefault::Alias(other) => match types.get(self.holder(other)) {
                Some(kind) => PyType::of(kind),
                None => {
                    let other = REGISTRY.iter().find(|row| row.name == other)?;
                    self.default_type(other, types)
                }
            },
            ConfDefault::Other => None,
        }
    }

    /// The value held under `name`, whose type is `type_name`. A `bytes`,
    /// which no literal holds, is the `str` of its bytes' code points.
    fn held_literal(&self, name: &str, type_name: &str) -> Option<PyLiteral> {
        let literal = self.conf_literals.get(name).cloned();
        let literal = literal.filter(|literal| literal.type_name() == type_name);
        literal.or_else(|| self.conf_values.get(name).map(literal_of_json))
    }

    /// Fails with the configuration error of the first `conf.py` binding
    /// of `rst_prolog`, `rst_epilog` or `source_suffix` this crate could not
    /// evaluate and no `-D` override replaced ([`Self::unevaluable`]): run
    /// once the overrides are in. A binding no override replaces comes
    /// first, whatever its line
    /// ([`crate::python_config::Unevaluable::overridable`]): no override
    /// builds while one stands, so no error that offers one is shown
    /// before it. The error names the key and, for a binding an override
    /// replaces, the override that builds without an edit to `conf.py`:
    /// with `native`, for the native subcommand, which takes no `-D`, in
    /// the sphinx-build form of the command
    /// ([`crate::python_config::Unevaluable::native_message`]).
    pub fn check_evaluated(&self, native: bool) -> Result<()> {
        let first = self
            .unevaluable
            .iter()
            .find(|binding| !binding.overridable)
            .or(self.unevaluable.first());
        match first {
            Some(binding) if native => Err(anyhow::anyhow!("{}", binding.native_message())),
            Some(binding) => Err(anyhow::anyhow!("{binding}")),
            None => Ok(()),
        }
    }

    /// The value `conf.py` gave `name`, whatever override replaced it.
    fn conf_py_value(&self, name: &str) -> Option<&serde_json::Value> {
        match self.raw_under_overrides.get(name) {
            Some(raw) => raw.as_ref(),
            None => self.conf_values.get(name),
        }
    }

    /// The record Sphinx logs as it reads a `conf.py` that assigns `language
    /// = None` (`SP/sphinx/config.py:573-581`), before every other one and
    /// whatever a `-D` gives. A YAML or JSON file's null reads as `None`.
    pub fn language_none_record(&self) -> Option<String> {
        self.conf_py_value("language")?.is_null().then(|| {
            "Invalid configuration value found: 'language = None'. Update your configuration to \
             a valid language code. Falling back to 'en' (English)."
                .to_string()
        })
    }

    /// The `TypeError` of Sphinx's `_init_i18n` (`SP/sphinx/application.py`)
    /// for a true `language` of `conf.py`'s that is no `str` and that no
    /// override replaces: it joins the value to each directory of
    /// `locale_dirs`, before `conf.py`'s `setup(app)` runs and before any
    /// record about the configuration. Ask once the overrides of the two
    /// values are in. The type is its JSON form's: a tuple is named `list`,
    /// and a `bytes` reads as a `str`.
    ///
    /// A false `language` that is no `str`, or any with an empty
    /// `locale_dirs`, crashes Sphinx later, in its type check
    /// ([`Self::check_confval_types`]).
    pub fn language_crash(&self) -> Option<crate::rst::SphinxCrash> {
        use serde_json::Value;
        if self.raw_under_overrides.contains_key("language") {
            return None;
        }
        let language = self.conf_values.get("language")?;
        let joined = match self.conf_values.get("locale_dirs") {
            None => true,
            Some(Value::Array(dirs)) => !dirs.is_empty(),
            Some(Value::String(dirs)) => !dirs.is_empty(),
            Some(_) => false,
        };
        if !joined || language.is_string() || !literal_of_json(language).is_truthy() {
            return None;
        }
        Some(crate::rst::SphinxCrash::python(
            "TypeError",
            format!(
                "unsupported operand type(s) for /: '_StrPath' and '{}'",
                crate::python_config::python_type_name(language)
            ),
            crate::rst::LogLocation::None,
        ))
    }

    /// Sphinx's `config-inited` handlers between `deprecate_source_encoding`
    /// and `convert_source_suffix`, over the finished configuration: the
    /// placeholders of `copyright`, then the HTML builder's checks. The
    /// values they rewrite are rewritten here.
    pub fn html_config_inited(&mut self, confdir: &Path, outdir: &Path) -> ConfigInited {
        html_config::config_inited(self, confdir, outdir, &crate::pydate::SystemClock)
    }

    /// Sphinx's `correct_copyright_year` with the environment's
    /// `SOURCE_DATE_EPOCH`, and its type check's rewrite of a list
    /// `copyright` into a tuple. It runs before
    /// [`Self::validate_confval_types`], which reports the `epub_copyright`
    /// it leaves.
    pub fn correct_copyright_year(&mut self) {
        let epoch = std::env::var_os("SOURCE_DATE_EPOCH");
        let epoch = epoch.as_ref().map(|value| value.to_string_lossy());
        html_config::correct_copyright_year(self, epoch.as_deref(), &crate::pydate::SystemClock);
    }

    /// The crash of a statement of `conf.py`'s `setup(app)`
    /// ([`crate::python_config::ConfigCrashPoint::Setup`]): Sphinx runs it
    /// before it logs anything about the configuration, with or without a
    /// `-D` override.
    pub fn setup_crash(&self) -> Option<crate::rst::SphinxCrash> {
        use crate::python_config::ConfigCrashPoint;
        self.config_crashes
            .iter()
            .find(|crash| crash.point == ConfigCrashPoint::Setup)
            .map(|crash| crash.crash.clone())
    }

    /// The crash of the first `config-inited` handler of `conf.py` that
    /// crashes Sphinx ([`crate::python_config::ConfigCrashPoint::ConfigInited`]),
    /// when no `-D` override sets its key (`overridden`): it runs after the
    /// override warnings, before Sphinx's own handlers.
    pub fn config_inited_crash(
        &self,
        overridden: impl Fn(&str) -> bool,
    ) -> Option<crate::rst::SphinxCrash> {
        use crate::python_config::ConfigCrashPoint;
        self.config_crashes
            .iter()
            .find(|crash| crash.point == ConfigCrashPoint::ConfigInited && !overridden(crash.key))
            .map(|crash| crash.crash.clone())
    }

    /// `convert_source_suffix` (`config-inited` @800, `config.py:636-667`)
    /// over the finished configuration, the `-D` overrides in: the
    /// `ConfigError` it raises for a `conf.py` value that is no string,
    /// list or dict ([`SourceSuffixError::Config`]). A file type other
    /// than `'restructuredtext'` is no error here: Sphinx fails only as it
    /// reads a document of that type, and the build stops once discovery
    /// finds one (`SphinxBuilder::build`).
    pub fn check_source_suffix(&self) -> Result<()> {
        if let Some(SourceSuffixError::Config(message)) = &self.source_suffix_error {
            anyhow::bail!("{message}");
        }
        Ok(())
    }

    /// The crash `convert_source_suffix` (`config-inited` @800) raises for
    /// a list holding an item Python cannot hash
    /// ([`SourceSuffixError::Unhashable`]): `dict.fromkeys`'s `TypeError`,
    /// which Sphinx's event manager reports as the handler's
    /// `ExtensionError` (decision 13).
    pub fn source_suffix_config_crash(&self) -> Option<crate::rst::SphinxCrash> {
        let Some(error @ SourceSuffixError::Unhashable(_)) = &self.source_suffix_error else {
            return None;
        };
        Some(crate::rst::SphinxCrash::extension_error(
            "Extension error (sphinx.config)",
            "convert_source_suffix",
            "config-inited",
            &error.to_string(),
        ))
    }

    /// The crash Sphinx's discovery raises for a list holding an item that
    /// is no string ([`SourceSuffixError::NotAString`]): `path2doc` tests
    /// each file name against the suffixes in order, and the item raises
    /// `TypeError` for the first name no string before it ends
    /// (`SP/sphinx/project.py:107-108`, decision 13). With a fresh
    /// environment Sphinx discovers its documents while it sets its
    /// application up (`_post_init_env`, `SP/sphinx/application.py:414`),
    /// after `config-inited` and before `builder-inited`. A project whose
    /// every file ends with an earlier suffix, `conf.py` kept elsewhere,
    /// gets past discovery and crashes later in Sphinx, which is not
    /// modelled: the build stops here.
    pub fn source_suffix_discovery_crash(&self) -> Option<crate::rst::SphinxCrash> {
        let Some(error @ SourceSuffixError::NotAString(_)) = &self.source_suffix_error else {
            return None;
        };
        Some(crate::rst::SphinxCrash::python(
            "TypeError",
            error.to_string(),
            crate::rst::LogLocation::None,
        ))
    }

    /// The crash of `check_confval_types` ([`Self::check_confval_types`]):
    /// on a `project` that is no `str`, or on any other value it raises on.
    /// It follows the records of [`Self::validate_confval_types`], which
    /// stop there.
    pub fn project_type_crash(&self) -> Option<crate::rst::SphinxCrash> {
        self.check_confval_types().crash
    }

    /// The `TypeError` of a `release` or a `version` that is no `str`.
    /// Sphinx raises it once the documents are read, for `release`
    /// (`StandaloneHTMLBuilder.prepare_writing`), and once the pages are
    /// written, for `version` (`InventoryFile.dump`); here both end the
    /// configuration, after its last handler. Ask after
    /// [`Self::init_intersphinx_mapping`].
    pub fn release_or_version_type_crash(&self) -> Option<crate::rst::SphinxCrash> {
        let mistyped = |name: &str| {
            let type_name = self.conf_types.get(name).copied();
            type_name.filter(|type_name| *type_name != "str")
        };
        let type_name = mistyped("release").or_else(|| mistyped("version"))?;
        Some(crate::rst::SphinxCrash::python(
            "TypeError",
            no_text(type_name),
            crate::rst::LogLocation::None,
        ))
    }

    /// Whether `sphinx.ext.intersphinx` is in `extensions`. Without it,
    /// Sphinx registers none of intersphinx's configuration values, loads
    /// no inventory and has no `:external:` role: `intersphinx_mapping` is
    /// an ordinary `conf.py` variable ([TW F12]).
    pub fn intersphinx_enabled(&self) -> bool {
        self.extensions
            .iter()
            .any(|extension| extension == "sphinx.ext.intersphinx")
    }

    /// `validate_intersphinx_mapping` (`ext/intersphinx/_load.py:38-136`),
    /// the `config-inited` handler `sphinx.ext.intersphinx` registers
    /// (priority 800, after Sphinx's own): with the extension, normalise
    /// `intersphinx_mapping` as `conf.py` wrote it ([`Self::conf_values`]),
    /// or fail with the `ERROR` records it logs for each rejected entry and
    /// the `ConfigError` it raises; a mapping no `conf.py` wrote (a YAML or
    /// JSON configuration's typed value) stands. Without the extension
    /// there is no such configuration value, and no inventory loads.
    pub fn init_intersphinx_mapping(&mut self) -> Result<(), crate::error::ConfigInitError> {
        if !self.intersphinx_enabled() {
            self.intersphinx_mapping.clear();
            return Ok(());
        }
        let Some(raw) = self.conf_values.get("intersphinx_mapping") else {
            return Ok(());
        };
        let (mapping, errors) = crate::intersphinx::validate_mapping(raw);
        if !errors.is_empty() {
            return Err(crate::error::ConfigInitError {
                message: crate::intersphinx::mapping_config_error(errors.len()),
                errors,
            });
        }
        self.intersphinx_mapping = mapping;
        Ok(())
    }

    /// `validate_html_logo`/`validate_html_favicon`
    /// (`builders/html/__init__.py:1404-1423`, run at `config-inited`): a
    /// logo or favicon that is neither a file under the confdir nor a URL
    /// is warned about and unset, so the build — and the `.buildinfo`
    /// hash — see `None`. Returns the warnings, worded as Sphinx words them.
    pub fn validate_html_logo_and_favicon(&mut self, confdir: &Path) -> Vec<String> {
        let mut messages = Vec::new();
        for (key, label) in [("html_logo", "logo"), ("html_favicon", "favicon")] {
            let field = match key {
                "html_logo" => &mut self.html_logo,
                _ => &mut self.html_favicon,
            };
            // `is_url`: `'://' in url`; an empty value is falsy and skipped.
            let missing = field.take_if(|value| {
                !(value.is_empty() || value.contains("://") || confdir.join(value).is_file())
            });
            if let Some(value) = missing {
                messages.push(format!(
                    "{label} file {} does not exist",
                    crate::utils::py_repr_str(&value)
                ));
                self.set_conf_literal(key, PyLiteral::None);
            }
        }
        messages
    }

    /// Sets `key`, `html_static_path` or `html_extra_path`, to the entries
    /// the HTML builder's validator keeps, wherever the setting is held: it
    /// is a list from then on, whatever `conf.py` wrote.
    pub(crate) fn set_validated_path_list(&mut self, key: &str, entries: Vec<String>) {
        let paths = entries.iter().map(PathBuf::from).collect();
        match key {
            "html_static_path" => self.html_static_path = paths,
            "html_extra_path" => self.html_extra_path = paths,
            _ => unreachable!("{key} is no validated path list"),
        }
        let entries = entries.into_iter().map(PyLiteral::Str).collect();
        self.set_conf_literal(key, PyLiteral::List(entries));
        self.discovery_types.remove(key);
    }

    /// The value an `-A name=value` stores in `html_context`, as Sphinx's
    /// `_parse_confoverrides` reads it (`SP/sphinx/cmd/build.py:379-387`):
    /// the int where Python's `int()` reads `value` ([`crate::pyformat::int`]:
    /// leading zeros, underscores between digits, a sign, surrounding
    /// whitespace, decimal digits of any script), the `str` as given
    /// otherwise. An int outside `i64` is the `str` of its canonical digits,
    /// which Sphinx's `.buildinfo` hash reads as it reads the int (its
    /// `str()`); [`Self::conf_literals`] holds it as the int it is.
    pub fn html_define_value(value: &str) -> serde_json::Value {
        html_define_literal(value).to_json()
    }

    /// `-A name=value`: Sphinx's dotted override `html_context.<name>`
    /// (`SP/sphinx/cmd/build.py:379-387`), whose value is an int where
    /// `int()` reads it ([`Self::html_define_value`]). Over an `html_context`
    /// that is no dict Sphinx crashes: ask [`Self::override_crash`] first.
    /// Such a value stays as it is, with no entry added.
    pub fn define_html_context(&mut self, name: &str, value: &str) {
        let literal = html_define_literal(value);
        let value = literal.to_json();
        self.set_conf_entry("html_context", name, literal);
        if self.conf_values["html_context"].is_object() {
            self.html_context.insert(name.to_string(), value);
        }
    }

    /// Apply a `-D key=value` override (sphinx-build semantics): the value is
    /// coerced to the type the field already has, and an unknown key warns
    /// and is ignored rather than failing the build.
    ///
    /// A dotted `name.entry` is Sphinx's `Config.__init__`
    /// (`SP/sphinx/config.py:309-312`) for every name:
    /// `raw_config.setdefault(name, {})[entry] = value`, split at the first
    /// dot, the value the string as given, with no warning
    /// ([`Self::override_entry`]). So this crate's own nesting (`output.*`,
    /// `theme.*`) is out of `-D`'s reach, as in Sphinx, which files
    /// `-D output.minify_html=true` under a raw `output` and reads nothing
    /// from it. A dict setting Sphinx refuses to take whole warns and is
    /// ignored ([`Self::whole_dict_override_rank`]). A value Sphinx
    /// registers and this crate has no field for is converted as Sphinx
    /// converts it ([`Self::override_registered_value`]).
    ///
    /// Returns the sphinx-style warning message when the override was ignored
    /// — the caller decides how to report it (it must count toward `-W`).
    /// An unknown key while [`Self::extensions`] holds a module whose values
    /// this crate does not know is ignored too, but returns `Ok(None)` and
    /// leaves its text in [`Self::override_notices`].
    /// A dotted override over a `conf.py` value that is no dict is the
    /// `TypeError` Sphinx crashes on: an error here, which the CLI asks for
    /// first, as a crash ([`Self::override_crash`]).
    pub fn apply_override(&mut self, key: &str, value: &str) -> Result<Option<String>> {
        match key.split('.').next() {
            Some("epub_copyright") => self.epub_copyright_set = true,
            Some("epub_css_files") => self.epub_css_files_setting = Setting::Unknown,
            _ => {}
        }
        if let Some((name, entry)) = key.split_once('.') {
            if let Some(crash) = self.entry_override_crash(name) {
                anyhow::bail!("{crash}");
            }
            self.override_entry(name, entry, value);
            return Ok(None);
        }
        let record = self.apply_whole_override(key, value)?;
        // Sphinx's type check reads the value `convert_overrides` gives,
        // which the field that holds it here may have as another type.
        if let (None, Some((_, row))) = (&record, registered(key, &self.extensions)) {
            if let Ok(Ok(converted)) = convert_override(row, value) {
                self.conf_types
                    .insert(key.to_string(), converted.type_name());
            }
        }
        Ok(record)
    }

    /// [`Self::apply_override`] of a key with no dot.
    fn apply_whole_override(&mut self, key: &str, value: &str) -> Result<Option<String>> {
        // Whether a field of this crate types it or not.
        if let Some((_, row)) = registered(key, &self.extensions) {
            if row.default == ConfDefault::Value(PyType::Dict) && row.valid != ValidTypes::Any {
                return Ok(Some(dict_override(key)));
            }
        }
        // `html_theme` is the Sphinx name; it lives in two places here.
        // Fan aliases out first so both copies stay in sync.
        match key {
            "html_theme" => {
                self.output.html_theme = value.to_string();
                self.theme.name = value.to_string();
                self.set_override_conf_value(key, serde_json::Value::String(value.to_string()));
                return Ok(None);
            }
            "templates_path" => {
                self.apply_override("template_dirs", value)?;
                // fall through to set templates_path itself below
            }
            "html_static_path" => {
                self.apply_override("static_dirs", value)?;
                // fall through to set html_static_path itself below
            }
            _ => {}
        }

        // `convert_overrides` (`config.py:354-399`) has no `int` branch for
        // a key whose default is `None`: control reaches `isinstance(default,
        // str) or default is None: return value`, so the value stays the
        // raw STRING, and `check_confval_types` then warns that it has type
        // `str'. Sphinx keeps that string — and the first py signature
        // raises `TypeError: '>' not supported between instances of 'int'
        // and 'str'` at `_object.py:304` (probe-pinned, panel fix round B)
        // — so "unset" is the only value this crate can sanely carry. The
        // warning itself is reported by [`Self::validate`], at
        // `config-inited` like sphinx's.
        match key {
            "maximum_signature_line_length" => {
                self.maximum_signature_line_length = None;
                return Ok(None);
            }
            "python_maximum_signature_line_length" => {
                self.python_maximum_signature_line_length = None;
                return Ok(None);
            }
            _ => {}
        }

        // Sphinx's bool grammar: anything but `0` and `1` is a `ConfigError`,
        // which aborts configuration (`config.py:366-374`).
        if STRICT_BOOL_KEYS.contains(&key) && !matches!(value, "0" | "1") {
            anyhow::bail!("'{key}' must be '0' or '1', got '{value}'");
        }

        // `master_doc` and `root_doc` are one setting (`Config.__setattr__`
        // copies either into the other, `config.py:434-439`), which
        // `check_confval_types` reads as `master_doc` first (`:239-240`),
        // an override before conf.py's value (`Config.__getattr__`): the
        // root is the first of an override of `master_doc`, conf.py's
        // `master_doc`, an override of `root_doc` and conf.py's `root_doc`,
        // whatever order the overrides come in. An override of `root_doc`
        // yields to a `master_doc` conf.py or an override set, without a
        // word, as in Sphinx.
        if matches!(key, "master_doc" | "root_doc") {
            if key == "master_doc" || !self.conf_values.contains_key("master_doc") {
                self.root_doc = Some(value.to_string());
            }
            self.set_override_conf_value(key, serde_json::Value::String(value.to_string()));
            return Ok(None);
        }
        // `source_suffix` is typed `Any`: the override is the text as given,
        // which `convert_source_suffix` makes the one suffix it names
        // ([`SourceSuffix::from_override`]), whatever `conf.py` said.
        // Sphinx reads the override, never what `conf.py` bound the
        // module's name to, which this crate may not have evaluated; a
        // binding of an attribute or an item of that name it reads over the
        // override (`Unevaluable::overridable`), which stays.
        if key == "source_suffix" {
            self.source_suffix = SourceSuffix::from_override(value);
            self.source_suffix_error = None;
            self.unevaluable
                .retain(|binding| binding.key != "source_suffix" || !binding.overridable);
            self.set_override_conf_value(key, serde_json::Value::String(value.to_string()));
            return Ok(None);
        }
        let mut tree = serde_json::to_value(&*self)?;

        // A key no field holds may still be a value the HTML builder has
        // ([`Self::override_html_value`]), as may one whose field has another
        // shape than Sphinx's value. Neither this crate's own sections
        // (`output`, `theme`) nor any other key is a setting: Sphinx warns
        // that it does not know it, as it does here.
        // (`tls_cacerts`, a path or a dict of them, takes the string.)
        let slot = match tree.get_mut(key) {
            Some(slot)
                if (!slot.is_object() || key == "tls_cacerts")
                    && !matches!(key, "html_style" | "html_use_opensearch") =>
            {
                slot
            }
            _ => return self.override_html_value(key, value),
        };

        let coerced = Self::coerce_override_value(slot, key, value)?;
        let retry_as_string = matches!(coerced, serde_json::Value::Number(_))
            && matches!(slot, serde_json::Value::Null);
        *slot = coerced;

        let mut applied: Self = match serde_json::from_value(tree.clone()) {
            Ok(config) => config,
            // A Null slot gave no type information and the numeric guess was
            // wrong (e.g. -D html_title=2024 targets an Option<String>):
            // retry with the raw string before giving up.
            Err(first_err) => {
                if retry_as_string {
                    let mut retry_tree = tree;
                    retry_tree[key] = serde_json::Value::String(value.to_string());
                    serde_json::from_value(retry_tree).map_err(|e| {
                        anyhow::anyhow!("invalid value for -D {}={}: {}", key, value, e)
                    })?
                } else {
                    return Err(anyhow::anyhow!(
                        "invalid value for -D {}={}: {}",
                        key,
                        value,
                        first_err
                    ));
                }
            }
        };

        // Did the key survive the round-trip? Structs drop unknown fields
        // silently; a vanished key means the setting doesn't exist.
        let check = serde_json::to_value(&applied)?;
        if check.get(key).is_none() {
            return self.override_registered_value(key, value);
        }

        // Serde-skipped state does not survive the round trip; carry it.
        applied.carry_transient_fields(self);
        // An override of a discovery key is a list (`convert_overrides`
        // splits it at its commas), which replaces the literal's type.
        if crate::python_config::DISCOVERY_KEYS.contains(&key) {
            applied.discovery_types.remove(key);
        }
        // Sphinx does not read the prolog or epilog `conf.py` bound the
        // module's name to, which this crate may not have evaluated, or on
        // which Sphinx's reader would crash: an override of the key
        // replaces it. It does not replace a binding of an attribute or an
        // item of that name (`Unevaluable::overridable`): that binding
        // stays.
        if matches!(key, "rst_prolog" | "rst_epilog") {
            applied
                .unevaluable
                .retain(|binding| binding.key != key || !binding.overridable);
            applied
                .decoration_crashes
                .retain(|(crashing, _)| crashing != key);
        }
        // The `.buildinfo` hash sees the override as conf.py would have.
        if let Some(value) = check.get(key) {
            applied.set_override_conf_value(key, value.clone());
        }
        *self = applied;
        Ok(None)
    }

    /// A whole `-D` of a value only [`Self::conf_values`] holds: one of
    /// [`html_config::CLASSIFICATION`], converted as `convert_overrides`
    /// converts it (`SP/sphinx/config.py:354-399`), by the type of its
    /// default. A bool is `0` or `1`, and anything else a `ConfigError`,
    /// except for `html_domain_indices`, whose other values stay text (it
    /// has other types than `bool`); a list splits at the commas; a `str`,
    /// `None` or a default Sphinx computes keeps the text. Any other key,
    /// `pygments_dark_style` too, a theme's setting, is
    /// [`Self::override_registered_value`]'s.
    fn override_html_value(&mut self, key: &str, value: &str) -> Result<Option<String>> {
        if html_config::classified(key).is_none() || key == "pygments_dark_style" {
            return self.override_registered_value(key, value);
        }
        let converted = match (html_config::default_of(key), value) {
            (Some(PyLiteral::Bool(_)), "0") => false.into(),
            (Some(PyLiteral::Bool(_)), "1") => true.into(),
            (Some(PyLiteral::Bool(_)), _) if key != "html_domain_indices" => {
                anyhow::bail!("'{key}' must be '0' or '1', got '{value}'")
            }
            (Some(PyLiteral::List(_)), _) => value.split(',').collect(),
            _ => value.into(),
        };
        self.set_override_conf_value(key, converted);
        Ok(None)
    }

    /// A whole `-D` of a name no field and no rule of this crate takes: a
    /// value Sphinx registers with these extensions goes to
    /// [`Self::conf_values`] as [`convert_override`] converts it, or gets
    /// its record. Any other name gets Sphinx's record of an unknown one,
    /// unless [`Self::extensions`] holds a module whose values this crate
    /// does not know: that module may register the name, so the override is
    /// ignored with a NOTICE ([`Self::override_notices`]), once per name.
    fn override_registered_value(&mut self, key: &str, value: &str) -> Result<Option<String>> {
        if let Some((_, row)) = registered(key, &self.extensions) {
            return Ok(match convert_override(row, value)? {
                Ok(converted) => {
                    self.set_override_literal(key, converted);
                    None
                }
                Err(record) => Some(record),
            });
        }
        let unknown: Vec<&str> = self
            .extensions
            .iter()
            .map(String::as_str)
            .filter(|extension| !KNOWN_EXTENSIONS.contains(extension))
            .collect();
        if unknown.is_empty() {
            return Ok(Some(unknown_override(key)));
        }
        let notice = format!(
            "-D {key}: sphinx-ultra does not know the configuration values of {}; the override is \
             ignored",
            unknown.join(", ")
        );
        if !self.override_notices.contains(&notice) {
            self.override_notices.push(notice);
        }
        Ok(None)
    }

    /// A dotted `-D name.entry=value`, as Sphinx's `Config.__init__`
    /// applies it (`SP/sphinx/config.py:309-312`):
    /// `raw_config.setdefault(name, {})[entry] = value`, the value the
    /// string as given, which `convert_overrides` never sees. The entry goes
    /// into the dict `conf.py` assigned or an earlier such override made,
    /// which [`Self::conf_values`] holds as Sphinx's `raw_config` does (and
    /// the `.buildinfo` hash reads); with neither, into a new dict, which
    /// replaces the default. Under a whole override of the name, which wins
    /// Sphinx's read, into the raw value beneath it
    /// ([`Self::raw_under_overrides`]). Sphinx warns about no dotted
    /// override, whatever the name: one it does not know is a raw entry it
    /// never reads.
    ///
    /// The typed field follows where this crate holds the dict:
    /// `html_context`, `numfig_format` (which `init_numfig_format` merges
    /// over its defaults at `config-inited`), `source_suffix` and
    /// `smartquotes_excludes` ([`Self::override_smartquotes_excludes`]).
    /// A `conf.py` value that is no dict is [`Self::entry_override_crash`]'s.
    fn override_entry(&mut self, name: &str, entry: &str, value: &str) {
        use serde_json::{Map, Value};
        // A whole override of `name` wins Sphinx's read and the hash: the
        // entry goes into the raw value beneath it, which nothing reads.
        if let Some(raw) = self.raw_under_overrides.get_mut(name) {
            if let Value::Object(raw) = raw.get_or_insert_with(|| Value::Object(Map::new())) {
                raw.insert(entry.to_string(), Value::String(value.to_string()));
            }
            return;
        }
        let started = self.set_conf_entry(name, entry, PyLiteral::Str(value.to_string()));
        match name {
            "html_context" => {
                self.html_context
                    .insert(entry.to_string(), Value::String(value.to_string()));
            }
            "numfig_format" => {
                self.numfig_format
                    .insert(entry.to_string(), value.to_string());
            }
            "source_suffix" => {
                if started {
                    self.source_suffix = SourceSuffix(Vec::new());
                }
                // `get_filetype` reads a false file type as
                // `'restructuredtext'`.
                let filetype = if value.is_empty() {
                    RESTRUCTUREDTEXT
                } else {
                    value
                };
                insert_suffix(&mut self.source_suffix.0, entry, filetype);
            }
            "smartquotes_excludes" => self.override_smartquotes_excludes(entry, value, started),
            _ => {}
        }
    }

    /// `raw_config.setdefault(name, {})[entry] = value` over
    /// [`Self::conf_values`] and [`Self::conf_literals`]: whether it made
    /// the dict. A value that is no dict stays as it is.
    fn set_conf_entry(&mut self, name: &str, entry: &str, value: PyLiteral) -> bool {
        use serde_json::{Map, Value};
        let started = !self.conf_values.contains_key(name);
        let held = self
            .conf_values
            .entry(name.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        let Value::Object(raw) = held else {
            return started;
        };
        raw.insert(entry.to_string(), value.to_json());
        if let Some(name) = registered_name(name) {
            self.conf_types.insert(name.to_string(), "dict");
        }
        let Some(key) = self.literal_key(name) else {
            return started;
        };
        // `copyright`'s literal is not the dict a new `project_copyright`
        // starts.
        let mut literal = match self.conf_literals.remove(key) {
            Some(literal @ PyLiteral::Dict(_)) if !started => literal,
            _ => literal_of_json(&self.conf_values[name]),
        };
        if let PyLiteral::Dict(items) = &mut literal {
            match items.iter_mut().find(|(held, _)| held == entry) {
                Some((_, held)) => *held = value,
                None => items.push((entry.to_string(), value)),
            }
        }
        self.conf_literals.insert(key.to_string(), literal);
        started
    }

    /// The key of [`Self::conf_literals`] that holds the value
    /// [`Self::conf_values`] has under `name`, if one does: the name of any
    /// value Sphinx registers, with an extension or without; `copyright` for
    /// `project_copyright`, and for `copyright` unless `project_copyright`
    /// is set, whose value wins in Sphinx whatever sets either
    /// (`Config.__setattr__`, `SP/sphinx/config.py:434-439`; probe
    /// `config_probe.out`, section 1).
    pub(crate) fn literal_key(&self, name: &str) -> Option<&'static str> {
        match name {
            "project_copyright" => Some("copyright"),
            "copyright" if self.conf_values.contains_key("project_copyright") => None,
            _ => registered_name(name),
        }
    }

    /// A `-D smartquotes_excludes.<entry>=<value>` override's typed half
    /// ([`Self::override_entry`]): the value is the string as given, so it
    /// is not split, and `in` searches it ([`ExcludedNames::Text`]). When
    /// `conf.py` set no dict (`started`), the override's new dict replaces
    /// the default, so the default's other key is gone and excludes nothing.
    /// An entry the transform never reads makes the dict all the same.
    fn override_smartquotes_excludes(&mut self, entry: &str, value: &str, started: bool) {
        if started {
            self.smartquotes_excludes = SmartquotesExcludes::empty();
        }
        let names = ExcludedNames::Text(value.to_string());
        match entry {
            "languages" => self.smartquotes_excludes.languages = names,
            "builders" => self.smartquotes_excludes.builders = names,
            _ => {}
        }
    }

    /// The `TypeError` Sphinx's `Config.__init__` raises for a dotted `-D
    /// name.entry` when `conf.py` bound `name` to a value that is no dict
    /// (`raw_config.setdefault(name, {})[entry] = value`,
    /// `SP/sphinx/config.py:309-312`): a list's `__setitem__` wants an
    /// index, any other type has none (probe `S/t19b8b/out/dotted.out`).
    /// The literal's type is its JSON form's, but for a tuple of a
    /// discovery key ([`Self::discovery_types`]) and a tuple or an int
    /// outside `i64` of a key [`Self::conf_literals`] holds; a tuple of a
    /// name Sphinx does not register reads as a list.
    fn entry_override_crash(&self, name: &str) -> Option<crate::rst::SphinxCrash> {
        // Not a whole override's value, which Sphinx keeps apart: the raw
        // value beneath it ([`Self::raw_under_overrides`]).
        let (value, literal) = match self.raw_under_overrides.get(name) {
            Some(raw) => (raw.as_ref()?, None),
            None => (
                self.conf_values.get(name)?,
                self.literal_key(name)
                    .and_then(|key| self.conf_literals.get(key)),
            ),
        };
        let type_name = match (literal, self.discovery_types.get(name)) {
            (Some(PyLiteral::Tuple(_)), _) | (_, Some(&"tuple")) => "tuple",
            (Some(PyLiteral::BigInt(_)), _) => "int",
            _ => crate::python_config::python_type_name(value),
        };
        let message = match type_name {
            "dict" => return None,
            "list" => "list indices must be integers or slices, not str".to_string(),
            other => format!("'{other}' object does not support item assignment"),
        };
        Some(crate::rst::SphinxCrash::python(
            "TypeError",
            message,
            crate::rst::LogLocation::None,
        ))
    }

    /// The crash Sphinx's `Config.__init__` meets as it applies the dotted
    /// `-D` overrides, in their order, before it reads anything else
    /// ([`Self::entry_override_crash`]): it ends the build before
    /// `conf.py`'s `setup()` and before any record. An earlier dotted
    /// override only ever makes a new dict, so the first one over a value
    /// that is no dict is the one that crashes. Ask before applying them.
    pub fn override_crash(
        &self,
        overrides: &[(String, String)],
    ) -> Option<crate::rst::SphinxCrash> {
        overrides.iter().find_map(|(key, _)| {
            let (name, _) = key.split_once('.')?;
            self.entry_override_crash(name)
        })
    }

    /// Where Sphinx logs its refusal of a whole `-D <name>=<value>`
    /// (`cannot override dictionary config setting ...`, `invalid number
    /// ...`, `cannot override config setting ...`, [`Self::apply_override`]):
    /// the setting's place in the order Sphinx registers its values in,
    /// those of an extension after every built-in one; `None` for a name
    /// Sphinx does not register. `convert_overrides` raises it
    /// (`SP/sphinx/config.py:354-399`), and `Config.__getattr__` logs it at
    /// the value's first read (`:446-460`). That read is `repr(config)`,
    /// which the `config-inited` event logs as it is emitted, reading every
    /// setting in registration order: after the unknown-override warnings
    /// and before the first handler's record (probes
    /// `S/t19b8b/out/pos2_*.out`).
    pub fn whole_dict_override_rank(&self, key: &str) -> Option<usize> {
        registered(key, &self.extensions).map(|(rank, _)| rank)
    }

    /// Coerce a CLI string to the JSON type currently occupying the slot.
    fn coerce_override_value(
        current: &serde_json::Value,
        key: &str,
        value: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::Value;
        Ok(match current {
            Value::Bool(_) => match value {
                "1" | "true" | "True" => Value::Bool(true),
                "0" | "false" | "False" => Value::Bool(false),
                other => anyhow::bail!("invalid boolean for -D {}={}", key, other),
            },
            Value::Number(_) => value
                .parse::<i64>()
                .map(Value::from)
                .or_else(|_| value.parse::<f64>().map(Value::from))
                .map_err(|_| anyhow::anyhow!("invalid number for -D {}={}", key, value))?,
            // `convert_overrides` gives a list setting `value.split(',')`
            // (`config.py:383-384`): no item trimmed, none dropped, so `-D
            // include_patterns=` is `['']` and `_build, drafts` excludes
            // `' drafts'` (probes `S/t19b8b/out/list_*.out`).
            Value::Array(_) => Value::Array(
                value
                    .split(',')
                    .map(|item| Value::String(item.to_string()))
                    .collect(),
            ),
            // Null slots are Option<...> fields: prefer a number if the value
            // parses as one (parallel_jobs, intersphinx_timeout), otherwise
            // store the string. A wrong numeric guess is retried as a string
            // by the caller, so trying the fractional form costs nothing and
            // is the only way to reach an `Option<f64>` setting.
            Value::Null => value
                .parse::<i64>()
                .map(Value::from)
                .or_else(|_| value.parse::<f64>().map(Value::from))
                .unwrap_or_else(|_| Value::String(value.to_string())),
            _ => Value::String(value.to_string()),
        })
    }

    /// Move every field serde skips ([`TRANSIENT_FIELDS`]) from `from`
    /// into `self`: what a `-D` override's round trip through JSON
    /// ([`Self::apply_override`]) would drop, so that a library caller that
    /// applies overrides and builds sees the same configuration as the CLI.
    fn carry_transient_fields(&mut self, from: &mut Self) {
        self.source_suffix_error = from.source_suffix_error.take();
        self.conf_types = std::mem::take(&mut from.conf_types);
        self.unevaluable = std::mem::take(&mut from.unevaluable);
        self.config_crashes = std::mem::take(&mut from.config_crashes);
        self.discovery_types = std::mem::take(&mut from.discovery_types);
        self.decoration_crashes = std::mem::take(&mut from.decoration_crashes);
        self.raw_under_overrides = std::mem::take(&mut from.raw_under_overrides);
        self.native_table_keys = std::mem::take(&mut from.native_table_keys);
        self.unevaluated_html_keys = std::mem::take(&mut from.unevaluated_html_keys);
        self.epub_copyright_set = from.epub_copyright_set;
        self.epub_css_files_setting = from.epub_css_files_setting;
        self.override_notices = std::mem::take(&mut from.override_notices);
    }

    /// A whole `-D` override's value, put in [`Self::conf_values`] for the
    /// `.buildinfo` hash, which reads it over `conf.py`'s as Sphinx's
    /// `Config.__getattr__` does; the raw value it replaces there, kept
    /// the first time, goes to [`Self::raw_under_overrides`].
    /// [`Self::conf_literals`] follows.
    fn set_override_conf_value(&mut self, key: &str, value: serde_json::Value) {
        self.set_override_literal(key, literal_of_json(&value));
    }

    /// [`Self::set_override_conf_value`] of a value of any Python type.
    fn set_override_literal(&mut self, key: &str, value: PyLiteral) {
        let raw = self.set_conf_literal(key, value);
        self.raw_under_overrides
            .entry(key.to_string())
            .or_insert(raw);
    }

    /// Sets a value in [`Self::conf_values`] and, for one Sphinx registers,
    /// in [`Self::conf_literals`], where [`Self::literal_key`] names a place
    /// for it, and its type in [`Self::conf_types`]; gives the value
    /// `conf_values` held.
    pub(crate) fn set_conf_literal(
        &mut self,
        name: &str,
        literal: PyLiteral,
    ) -> Option<serde_json::Value> {
        if registered_name(name).is_some() {
            let type_name = config_type(name, literal.type_name());
            self.conf_types.insert(name.to_string(), type_name);
        }
        let held = self.conf_values.insert(name.to_string(), literal.to_json());
        if let Some(key) = self.literal_key(name) {
            self.conf_literals.insert(key.to_string(), literal);
        }
        held
    }

    /// The NOTICE lines of the configuration, without their prefix, the
    /// `-D` and `-A` options applied: the `conf.py` values this crate cannot
    /// evaluate, the ones it does not support, the keys of its own tables
    /// nothing reads, and the overrides it cannot place
    /// ([`Self::override_notices`]). They go to stderr, outside the warning
    /// stream.
    /// `native` words the first for the native subcommand, which takes no
    /// `-D` ([`Self::check_evaluated`]).
    pub fn html_notices(&self, native: bool) -> Vec<String> {
        let mut notices = html_config::notices(self, native);
        notices.extend(self.override_notices.iter().cloned());
        notices
    }

    #[allow(dead_code)]
    pub fn save_to_file<P: AsRef<std::path::Path>>(&self, path: P) -> Result<()> {
        let content = if path.as_ref().extension().and_then(|s| s.to_str()) == Some("yaml")
            || path.as_ref().extension().and_then(|s| s.to_str()) == Some("yml")
        {
            serde_yaml::to_string(self)?
        } else {
            serde_json::to_string_pretty(self)?
        };
        std::fs::write(path, content)?;
        Ok(())
    }
}

/// `name` when Sphinx registers a value of that name, in every build or with
/// an extension.
pub(crate) fn registered_name(name: &str) -> Option<&'static str> {
    static NAMES: std::sync::LazyLock<std::collections::HashSet<&'static str>> =
        std::sync::LazyLock::new(|| REGISTRY.iter().map(|row| row.name).collect());
    NAMES.get(name).copied()
}

/// The type Sphinx's `Config` holds `name` with when a configuration file
/// gives it a value of type `type_name`: a `language` that is `None` is made
/// `'en'` first (`SP/sphinx/config.py:573-582`).
pub(crate) fn config_type(name: &str, type_name: &'static str) -> &'static str {
    match (name, type_name) {
        ("language", "NoneType") => "str",
        _ => type_name,
    }
}

/// The message of the `TypeError` that `re` raises on a value of type
/// `type_name` where a pattern for a `str` reads one.
fn no_text(type_name: &str) -> String {
    match type_name {
        "bytes" => "cannot use a string pattern on a bytes-like object".to_string(),
        _ => format!("expected string or bytes-like object, got '{type_name}'"),
    }
}

/// The message of the `TypeError` of `hash(value)`, if it raises one.
fn unhashable(value: &PyLiteral) -> Option<String> {
    match value {
        PyLiteral::List(_) | PyLiteral::Dict(_) => {
            Some(format!("unhashable type: '{}'", value.type_name()))
        }
        PyLiteral::Tuple(items) => items.iter().find_map(unhashable),
        _ => None,
    }
}

/// `ENUM.match` (`SP/sphinx/config.py:88-91`) of `value`, whose Python type
/// is `type_name`: whether it, or each of its items, is a candidate, or the
/// message of the exception it raises. A `bytes` holds ints.
fn enum_matches(
    candidates: &[EnumItem],
    value: &PyLiteral,
    type_name: &str,
) -> std::result::Result<bool, String> {
    // `1 == True` in Python, and so for their hashes.
    let is_candidate = |item: &PyLiteral| {
        candidates.iter().any(|candidate| match (candidate, item) {
            (EnumItem::Str(candidate), PyLiteral::Str(text)) => candidate == text,
            (EnumItem::Bool(candidate), PyLiteral::Bool(item)) => candidate == item,
            (EnumItem::Bool(candidate), PyLiteral::Int(item)) => i64::from(*candidate) == *item,
            (EnumItem::Bool(candidate), PyLiteral::Float(item)) => {
                f64::from(u8::from(*candidate)) == *item
            }
            (EnumItem::None, PyLiteral::None) => true,
            _ => false,
        })
    };
    let all = |items: &mut dyn Iterator<Item = PyLiteral>| {
        for item in items {
            if let Some(cause) = unhashable(&item) {
                return Err(cause);
            }
            if !is_candidate(&item) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    match value {
        PyLiteral::Str(text) if type_name == "bytes" => all(&mut text
            .chars()
            .map(|byte| PyLiteral::Int(u32::from(byte).into()))),
        PyLiteral::Str(_) | PyLiteral::Bool(_) | PyLiteral::None => Ok(is_candidate(value)),
        PyLiteral::List(items) | PyLiteral::Tuple(items) => all(&mut items.iter().cloned()),
        PyLiteral::Dict(items) => {
            all(&mut items.iter().map(|(key, _)| PyLiteral::Str(key.clone())))
        }
        PyLiteral::Int(_) | PyLiteral::BigInt(_) | PyLiteral::Float(_) => {
            Err(format!("'{type_name}' object is not iterable"))
        }
    }
}

/// Sphinx's record of a value outside its `ENUM`, which prints the `str()`
/// of the value; a `bytes`' is its `repr()`.
fn outside_enum(name: &str, candidates: &[EnumItem], value: &PyLiteral, type_name: &str) -> String {
    let candidates: Vec<String> = candidates
        .iter()
        .map(|candidate| {
            py_repr(&match candidate {
                EnumItem::Str(text) => PyLiteral::Str(text.to_string()),
                EnumItem::Bool(value) => PyLiteral::Bool(*value),
                EnumItem::None => PyLiteral::None,
            })
        })
        .collect();
    let given = match value {
        PyLiteral::Str(text) if type_name == "bytes" => {
            let repr = crate::utils::py_repr_str(text);
            let repr = repr.chars().map(|c| match c {
                c if c.is_ascii() => c.to_string(),
                c => format!("\\x{:02x}", u32::from(c)),
            });
            format!("b{}", repr.collect::<String>())
        }
        value => py_str(value),
    };
    format!(
        "The config value `{name}` has to be a one of frozenset({{{}}}), but `{given}` is given.",
        candidates.join(", ")
    )
}

/// Sphinx's warning about a `-D` of a setting it does not know.
fn unknown_override(key: &str) -> String {
    format!("unknown config value '{key}' in override, ignoring")
}

/// Sphinx's warning about a whole `-D` of a setting whose default is a dict.
fn dict_override(key: &str) -> String {
    format!(
        "cannot override dictionary config setting '{key}', ignoring (use '{key}.key=value' to \
         set individual elements)"
    )
}

/// `Config.convert_overrides` (`SP/sphinx/config.py:354-399`): the value a
/// whole `-D <name>=<value>` gives a registered setting, or the record of
/// one Sphinx ignores. An error is the `ConfigError` of a bool that is
/// neither `0` nor `1`.
fn convert_override(row: &ConfVal, value: &str) -> Result<std::result::Result<PyLiteral, String>> {
    let text = || PyLiteral::Str(value.to_string());
    let name = row.name;
    let types = match row.valid {
        ValidTypes::Any => return Ok(Ok(text())),
        ValidTypes::Enum(candidates) => {
            let holds = |item| candidates.contains(&EnumItem::Bool(item));
            return Ok(Ok(match value {
                "0" if holds(false) => PyLiteral::Bool(false),
                "1" if holds(true) => PyLiteral::Bool(true),
                _ => text(),
            }));
        }
        ValidTypes::Types(types) => types,
    };
    if row.default == ConfDefault::Value(PyType::Bool) || types.contains(&PyType::Bool) {
        return match value {
            "0" => Ok(Ok(PyLiteral::Bool(false))),
            "1" => Ok(Ok(PyLiteral::Bool(true))),
            _ if types.len() > 1 => Ok(Ok(text())),
            _ => anyhow::bail!("'{name}' must be '0' or '1', got '{value}'"),
        };
    }
    Ok(match row.default {
        ConfDefault::Value(PyType::Dict) => Err(dict_override(name)),
        ConfDefault::Value(PyType::List) => Ok(PyLiteral::List(
            (value
                .split(',')
                .map(|item| PyLiteral::Str(item.to_string())))
            .collect(),
        )),
        ConfDefault::Value(PyType::Int) => match html_define_literal(value) {
            PyLiteral::Str(_) => Err(format!(
                "invalid number {} for config value '{name}', ignoring",
                crate::utils::py_repr_str(value)
            )),
            number => Ok(number),
        },
        ConfDefault::Value(PyType::Str | PyType::NoneType)
        | ConfDefault::Alias(_)
        | ConfDefault::Computed(_) => Ok(text()),
        ConfDefault::Value(_) | ConfDefault::Other => Err(format!(
            "cannot override config setting '{name}' with unsupported type, ignoring"
        )),
    })
}

/// The value of an `-A name=value` ([`BuildConfig::html_define_value`]),
/// and of a `-D` of a setting whose default is an int: a `str` where
/// Python's `int()` reads no number.
fn html_define_literal(value: &str) -> PyLiteral {
    let Ok((negative, digits)) = crate::pyformat::int(value) else {
        return PyLiteral::Str(value.to_string());
    };
    let canonical = format!("{}{digits}", if negative { "-" } else { "" });
    canonical
        .parse()
        .map_or(PyLiteral::BigInt(canonical), PyLiteral::Int)
}

/// A JSON value as a Python literal: an array is a list, an object a dict in
/// the object's order (the sorted one), an integer outside `i64` a
/// [`PyLiteral::BigInt`].
pub(crate) fn literal_of_json(value: &serde_json::Value) -> PyLiteral {
    use serde_json::Value;
    match value {
        Value::Null => PyLiteral::None,
        Value::Bool(value) => PyLiteral::Bool(*value),
        Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(value), _) => PyLiteral::Int(value),
            (None, Some(value)) if number.is_f64() => PyLiteral::Float(value),
            _ => PyLiteral::BigInt(number.to_string()),
        },
        Value::String(text) => PyLiteral::Str(text.clone()),
        Value::Array(items) => PyLiteral::List(items.iter().map(literal_of_json).collect()),
        Value::Object(entries) => PyLiteral::Dict(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), literal_of_json(value)))
                .collect(),
        ),
    }
}

/// A value of a YAML file as a Python literal; `None` for one JSON cannot
/// hold (a non-finite float, a tagged value, a key that is no scalar). A
/// number or a bool that is a key is its text, as in the typed fields.
fn literal_of_yaml(value: &serde_yaml::Value) -> Option<PyLiteral> {
    use serde_yaml::Value;
    Some(match value {
        Value::Null => PyLiteral::None,
        Value::Bool(value) => PyLiteral::Bool(*value),
        Value::Number(number) => match (number.as_i64(), number.as_u64(), number.as_f64()) {
            (Some(value), _, _) => PyLiteral::Int(value),
            (None, Some(value), _) => PyLiteral::BigInt(value.to_string()),
            (None, None, Some(value)) if value.is_finite() => PyLiteral::Float(value),
            _ => return None,
        },
        Value::String(text) => PyLiteral::Str(text.clone()),
        Value::Sequence(items) => {
            PyLiteral::List(items.iter().map(literal_of_yaml).collect::<Option<_>>()?)
        }
        Value::Mapping(entries) => PyLiteral::Dict(
            entries
                .iter()
                .map(|(key, value)| {
                    let key = match key {
                        Value::String(key) => key.clone(),
                        Value::Number(key) => key.to_string(),
                        Value::Bool(key) => key.to_string(),
                        _ => return None,
                    };
                    Some((key, literal_of_yaml(value)?))
                })
                .collect::<Option<_>>()?,
        ),
        Value::Tagged(_) => return None,
    })
}

/// The `project` of a YAML or JSON file, the default one for a null.
fn project_or_default<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    let project = Option::<String>::deserialize(deserializer)?;
    Ok(project.unwrap_or_else(|| BuildConfig::default().project))
}

/// Whether a number or a bool a configuration file gives `name`, a value of
/// [`html_config::CLASSIFICATION`], is its text: where Sphinx's default is
/// a `str`. `html_use_opensearch` is the exception, whose typed field is a
/// bool: `false` turns it off.
fn file_scalar_is_text(name: &str) -> bool {
    matches!(html_config::default_of(name), Some(PyLiteral::Str(_)))
        && name != "html_use_opensearch"
}

/// The source text of each number and bool of the YAML mapping `file`, read
/// from `content`, that [`file_scalar_is_text`] names: `1.10`, where the
/// number is `1.1`.
struct ScalarTexts<'a>(&'a serde_yaml::Mapping);

impl ScalarTexts<'_> {
    fn of(file: &serde_yaml::Value, content: &str) -> HashMap<String, String> {
        use serde::de::DeserializeSeed;
        let texts = file
            .as_mapping()
            .map(|file| ScalarTexts(file).deserialize(serde_yaml::Deserializer::from_str(content)));
        texts.and_then(Result::ok).unwrap_or_default()
    }
}

impl<'de> serde::de::DeserializeSeed<'de> for ScalarTexts<'_> {
    type Value = HashMap<String, String>;

    fn deserialize<D: serde::Deserializer<'de>>(self, yaml: D) -> Result<Self::Value, D::Error> {
        yaml.deserialize_map(self)
    }
}

impl<'de> serde::de::Visitor<'de> for ScalarTexts<'_> {
    type Value = HashMap<String, String>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a mapping")
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut texts = HashMap::new();
        while let Some(key) = map.next_key::<serde_yaml::Value>()? {
            let scalar = self
                .0
                .get(&key)
                .is_some_and(|value| value.is_number() || value.is_bool());
            match key.as_str() {
                Some(name) if scalar && file_scalar_is_text(name) => {
                    texts.insert(name.to_string(), map.next_value()?);
                }
                _ => {
                    map.next_value::<serde::de::IgnoredAny>()?;
                }
            }
        }
        Ok(texts)
    }
}

/// `literal`, a value of a YAML file, with each number and bool the typed
/// field read as a `str` as that text: `version: 1.10` is `1.10`, not
/// `1.1`.
fn as_typed(literal: PyLiteral, typed: Option<&serde_json::Value>) -> PyLiteral {
    use serde_json::Value;
    match (literal, typed) {
        (
            PyLiteral::Int(_) | PyLiteral::BigInt(_) | PyLiteral::Float(_) | PyLiteral::Bool(_),
            Some(Value::String(text)),
        ) => PyLiteral::Str(text.clone()),
        (PyLiteral::List(items), Some(Value::Array(typed))) => PyLiteral::List(
            items
                .into_iter()
                .enumerate()
                .map(|(index, item)| as_typed(item, typed.get(index)))
                .collect(),
        ),
        (literal, _) => literal,
    }
}

/// Asserts that `conf_literals`, `conf_values` and the typed `html_context`
/// hold one value for every key of `conf_literals`, a registered name, and
/// `conf_types` its type, if any.
#[cfg(test)]
pub(crate) fn assert_in_step(config: &BuildConfig) {
    for (key, literal) in &config.conf_literals {
        assert!(registered_name(key).is_some(), "{key}");
        let name = match key.as_str() {
            "copyright" if config.conf_values.contains_key("project_copyright") => {
                "project_copyright"
            }
            key => key,
        };
        assert_eq!(literal.to_json(), config.conf_values[name], "{key}");
        if let Some(type_name) = config.conf_types.get(name) {
            assert_eq!(*type_name, config_type(name, literal.type_name()), "{key}");
        }
    }
    if let Some(literal @ PyLiteral::Dict(_)) = config.conf_literals.get("html_context") {
        assert_eq!(
            literal.to_json(),
            serde_json::to_value(&config.html_context).unwrap()
        );
    }
}

/// Short names for the literals a test expects.
#[cfg(test)]
pub(crate) mod test_literals {
    use super::PyLiteral;

    pub(crate) fn d<const N: usize>(items: [(&str, PyLiteral); N]) -> PyLiteral {
        PyLiteral::Dict(items.map(|(key, value)| (key.to_string(), value)).into())
    }

    pub(crate) fn l<const N: usize>(items: [PyLiteral; N]) -> PyLiteral {
        PyLiteral::List(items.into())
    }

    pub(crate) fn t<const N: usize>(items: [PyLiteral; N]) -> PyLiteral {
        PyLiteral::Tuple(items.into())
    }

    pub(crate) fn s(text: &str) -> PyLiteral {
        PyLiteral::Str(text.to_string())
    }

    pub(crate) fn i(value: i64) -> PyLiteral {
        PyLiteral::Int(value)
    }

    pub(crate) fn big(digits: &str) -> PyLiteral {
        PyLiteral::BigInt(digits.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    #[test]
    fn minimal_yaml_loads_with_defaults() {
        let temp_dir = TempDir::new().unwrap();
        let p = temp_dir.path().join("sphinx-ultra.yaml");
        fs::write(&p, "project: 'Tiny'\n").unwrap();

        let config = BuildConfig::from_file(&p).unwrap();
        assert_eq!(config.project, "Tiny");
        assert_eq!(config.max_cache_size_mb, 500); // default filled in
        assert_eq!(config.include_patterns, vec!["**".to_string()]);
    }

    #[test]
    fn from_file_routes_conf_py() {
        let temp_dir = TempDir::new().unwrap();
        let p = temp_dir.path().join("conf.py");
        fs::write(&p, "project = 'PyProject'\n").unwrap();

        let config = BuildConfig::from_file(&p).unwrap();
        assert_eq!(config.project, "PyProject");
    }

    #[test]
    fn shipped_yaml_examples_load() {
        for rel in ["sphinx-ultra.yaml", "examples/basic/sphinx-ultra.yaml"] {
            let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
            BuildConfig::from_file(&p).unwrap_or_else(|e| panic!("{rel} failed to load: {e}"));
        }
    }

    #[test]
    fn test_auto_detect_conf_py() {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        fs::write(root.join("conf.py"), "project = 'Test Project'\n").unwrap();

        let config = BuildConfig::auto_detect(root).unwrap();
        assert_eq!(config.project, "Test Project");
    }

    #[test]
    fn test_auto_detect_yaml() {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        let yaml_content = r#"
project: 'YAML Project'
output:
  html_theme: 'alabaster'
"#;
        fs::write(root.join("sphinx-ultra.yaml"), yaml_content).unwrap();

        let config = BuildConfig::auto_detect(root).unwrap();
        assert_eq!(config.project, "YAML Project");
    }

    #[test]
    fn test_auto_detect_default() {
        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        // No config files
        let config = BuildConfig::auto_detect(root).unwrap();
        assert_eq!(config, BuildConfig::default());
    }

    /// The registry [`crate::confval_registry`] holds, by the counts and the
    /// places of its rows in Sphinx 9.1.0 (`S5b/plan5b2/probes/p01_registry.out`,
    /// `p01_registry_ext.out`).
    #[test]
    fn the_registry_holds_sphinxs_values() {
        use crate::confval_registry::REGISTRY;
        let built_in: Vec<_> = REGISTRY
            .iter()
            .filter(|row| row.extension.is_none())
            .collect();
        assert_eq!(built_in.len(), 237);
        assert_eq!(built_in[0].name, "project");
        assert_eq!(built_in[59].name, "option_emphasise_placeholders");
        assert_eq!(built_in[60].name, "epub_basename");
        assert_eq!(built_in[236].name, "qthelp_theme_options");
        let names: std::collections::HashSet<_> = built_in.iter().map(|row| row.name).collect();
        assert_eq!(names.len(), 237);
        assert!(REGISTRY[237..].iter().all(|row| row.extension.is_some()));
        let count =
            |kind: fn(&ValidTypes) -> bool| built_in.iter().filter(|row| kind(&row.valid)).count();
        assert_eq!(count(|valid| matches!(valid, ValidTypes::Enum(_))), 6);
        assert_eq!(count(|valid| matches!(valid, ValidTypes::Any)), 1);
        assert_eq!(KNOWN_EXTENSIONS.len(), 20);

        let rank = |name: &str, extensions: &[&str]| {
            let extensions: Vec<_> = extensions.iter().map(|name| name.to_string()).collect();
            registered(name, &extensions).map(|(rank, _)| rank)
        };
        assert_eq!(rank("intersphinx_mapping", &[]), None);
        assert_eq!(
            rank("intersphinx_mapping", &["sphinx.ext.intersphinx"]),
            Some(237)
        );
        let (_, engine) = registered("latex_engine", &[]).unwrap();
        let engines = ["pdflatex", "xelatex", "lualatex", "platex", "uplatex"];
        let ValidTypes::Enum(candidates) = engine.valid else {
            panic!("{engine:?}");
        };
        assert_eq!(candidates, engines.map(EnumItem::Str));

        // `sphinx.ext.napoleon` loads `sphinx.ext.autodoc`: a value both
        // register counts once.
        let autodoc = rank("autodoc_member_order", &["sphinx.ext.autodoc"]);
        assert_eq!(autodoc, Some(238));
        let both = ["sphinx.ext.napoleon", "sphinx.ext.autodoc"];
        assert_eq!(rank("autodoc_member_order", &both), autodoc);
        assert_eq!(rank("napoleon_google_docstring", &both), Some(252));
    }

    /// A whole `-D name=value` of each of the 237 values Sphinx registers
    /// without an extension, for six texts, beside Sphinx 9.1.0's
    /// `convert_overrides`.
    #[test]
    fn overrides_convert_as_in_sphinx() {
        // The names a typed branch converts by its own rule, in the
        // registry's order.
        const OWN_RULE: [&str; 8] = [
            // Two bools that still take `true` and `false`, and word their
            // refusal themselves (`coerce_override_value`).
            "show_warning_types",
            "nitpicky",
            // Lists of pairs, which refuse the list of `str` a `-D` gives.
            "nitpick_ignore",
            "nitpick_ignore_regex",
            // A text that is no number is an error, not a record.
            "numfig_secnum_depth",
            // Unset whatever the text, with no entry in `conf_values`
            // (`apply_whole_override`).
            "maximum_signature_line_length",
            // As the two bools above.
            "tls_verify",
            // As `maximum_signature_line_length`.
            "python_maximum_signature_line_length",
        ];
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/confval_units.json")).unwrap();
        let rows = fixture["overrides"].as_array().unwrap();
        assert_eq!(rows.len(), 237 * 6);
        let mut mismatches = Vec::new();
        for row in rows {
            let text = |key: &str| row[key].as_str();
            let (name, value) = (text("name").unwrap(), text("value").unwrap());
            let mut config = BuildConfig::default();
            let same = match config.apply_override(name, value) {
                Err(error) => text("error") == Some(error.to_string().as_str()),
                Ok(Some(record)) => {
                    text("record") == Some(record.as_str())
                        && !config.conf_values.contains_key(name)
                }
                Ok(None) => {
                    !row["converted"].is_null()
                        && config.conf_values.get(name) == Some(&row["converted"])
                }
            };
            if !same {
                mismatches.push(name);
                if !OWN_RULE.contains(&name) {
                    eprintln!("{row}: {:?}", config.conf_values.get(name));
                }
            }
        }
        mismatches.dedup();
        assert_eq!(mismatches, OWN_RULE);
    }

    /// A `-D` of a name the registry does not hold is Sphinx's record while
    /// the registry knows every extension, and a NOTICE otherwise.
    #[test]
    fn an_unknown_override_depends_on_the_extensions() {
        let over = |extensions: &[&str], name: &str, value: &str| {
            let mut config = BuildConfig {
                extensions: extensions.iter().map(|name| name.to_string()).collect(),
                ..BuildConfig::default()
            };
            let record = config.apply_override(name, value).unwrap();
            (config, record)
        };
        let unknown = |name: &str| {
            Some(format!(
                "unknown config value '{name}' in override, ignoring"
            ))
        };
        for (extensions, name, value, record) in [
            (&[][..], "nosuch", "1", unknown("nosuch")),
            (&["sphinx.ext.autodoc"], "nosuch", "1", unknown("nosuch")),
            (
                &[],
                "autodoc_member_order",
                "bysource",
                unknown("autodoc_member_order"),
            ),
            (
                &["sphinx.ext.autodoc"],
                "autodoc_member_order",
                "bysource",
                None,
            ),
        ] {
            let (config, given) = over(extensions, name, value);
            assert_eq!(given, record, "{extensions:?} {name}");
            assert_eq!(config.conf_values.contains_key(name), record.is_none());
            assert!(config.override_notices.is_empty(), "{extensions:?} {name}");
        }

        let (mut config, record) = over(&["sphinx_needs"], "needs_id_required", "1");
        assert_eq!(record, None);
        assert!(config.conf_values.is_empty());
        let notice = "-D needs_id_required: sphinx-ultra does not know the configuration values \
                      of sphinx_needs; the override is ignored";
        assert_eq!(config.override_notices, [notice]);
        assert_eq!(
            config.html_notices(false).last().map(String::as_str),
            Some(notice)
        );
        // Once per name, as Sphinx keeps one value of a repeated `-D`.
        assert_eq!(
            config.apply_override("needs_id_required", "0").unwrap(),
            None
        );
        assert_eq!(config.override_notices, [notice]);

        let extensions = ["sphinx_needs", "sphinx.ext.autodoc", "myst_parser"];
        let (config, record) = over(&extensions, "nosuch", "1");
        assert_eq!(record, None);
        assert_eq!(
            config.override_notices,
            [
                "-D nosuch: sphinx-ultra does not know the configuration values of \
              sphinx_needs, myst_parser; the override is ignored"
            ]
        );
    }

    /// `check_confval_types` over every row of the fixture's `checks` the
    /// check is reached in: each registered value given each kind of
    /// literal, then the named rows. The rows another handler of Sphinx's
    /// ends first are that handler's.
    ///
    /// `rst_prolog = b'x'` and `rst_epilog = b'x'` are left out: a true
    /// `bytes` there is a configuration error here, raised before the check
    /// ([`BuildConfig::check_evaluated`]), so its type is not held.
    #[test]
    fn the_type_check_matches_sphinx() {
        const LEFT_OUT: [&str; 2] = ["rst_prolog = b'x'\n", "rst_epilog = b'x'\n"];
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/confval_units.json")).unwrap();
        let rows = fixture["checks"].as_array().unwrap();
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("conf.py");
        let (mut compared, mut ended, mut left_out) = (0, 0, 0);
        let mut mismatches = Vec::new();
        for row in rows {
            let conf = row["conf"].as_str().unwrap();
            if !row["ended_before"].is_null() {
                ended += 1;
                continue;
            }
            if LEFT_OUT.contains(&conf) {
                left_out += 1;
                continue;
            }
            fs::write(&path, conf).unwrap();
            let mut config = BuildConfig::from_conf_py(&path).unwrap();
            for given in row["overrides"].as_array().unwrap() {
                let (name, value) = (given[0].as_str().unwrap(), given[1].as_str().unwrap());
                assert_eq!(config.apply_override(name, value).unwrap(), None, "{row}");
            }
            config.html_config_inited(dir.path(), &dir.path().join("out"));
            html_config::correct_copyright_year(&mut config, None, &crate::pydate::SystemClock);
            let check = config.check_confval_types();
            let records: Vec<&str> = (row["records"].as_array().unwrap().iter())
                .map(|record| record.as_str().unwrap())
                .collect();
            let crash = row["raises"].as_str().map(type_check_crash);
            if check.records != records || check.crash != crash {
                mismatches.push(format!("{row}: {check:?}"));
            }
            compared += 1;
        }
        assert_eq!(mismatches, [""; 0]);
        assert_eq!((compared, ended, left_out), (3429, 144, LEFT_OUT.len()));
    }

    /// Values the fixture has no row of, as Sphinx 9.1.0 takes them
    /// (`S5b/t43/b/named.out`): what an `ENUM` holds and cannot hash, what
    /// the function of a default then raises, and a `numfig_format` of pairs.
    #[test]
    fn the_type_check_reads_items_as_python_does() {
        let author = "The config value `author' has type `int'; expected `str'.";
        let engine = "The config value `latex_engine` has to be a one of frozenset({'pdflatex', \
                      'xelatex', 'lualatex', 'platex', 'uplatex'}), but `('x', {})` is given.";
        let progress = "The config value `translation_progress_classes` has to be a one of \
                        frozenset({True, False, 'translated', 'untranslated'}), but `[2]` is \
                        given.";
        for (conf, records, cause) in [
            ("latex_engine = ['xelatex']\n", &[][..], Some("list")),
            ("latex_engine = ('xelatex', {})\n", &[], Some("dict")),
            (
                "latex_engine = ('x', {})\nauthor = 5\n",
                &[author, engine],
                Some("dict"),
            ),
            ("latex_engine = ('xelatex',)\n", &[], None),
            ("latex_engine = b''\n", &[], None),
            ("translation_progress_classes = [1]\n", &[], None),
            ("translation_progress_classes = [2]\n", &[progress], None),
            ("numfig_format = [('figure', 'F %s')]\n", &[], None),
        ] {
            let mut config = configured(conf);
            let dir = Path::new("no-such-directory");
            config.html_config_inited(dir, dir);
            let check = config.check_confval_types();
            let crash = cause.map(|kind| type_check_crash(&format!("unhashable type: '{kind}'")));
            assert_eq!(check.records, records, "{conf}");
            assert_eq!(check.crash, crash, "{conf}");
        }
    }

    /// A value two loaded modules register is checked once: Sphinx 9.1.0's
    /// one record (`S5b/t43/b/named.out`).
    #[test]
    fn a_value_of_two_extensions_is_checked_once() {
        let config = configured(
            "extensions = ['sphinx.ext.autodoc', 'sphinx.ext.napoleon']\n\
             autodoc_mock_imports = 'x'\n",
        );
        assert_eq!(
            config.check_confval_types().records,
            ["The config value `autodoc_mock_imports' has type `str'; expected `list' or `tuple'."]
        );
    }

    /// Only a literal assigned at the top level gives a name its type: a
    /// statement that may bind it again takes the type away until the next
    /// one, and the build keeps the value it held.
    #[test]
    fn a_name_that_may_be_bound_again_has_no_type() {
        let typed = |conf: &str| configured(conf).conf_types.get("html_title").copied();
        assert_eq!(typed(""), None);
        assert_eq!(typed("html_title = 5\n"), Some("int"));
        for rest in [
            "html_title += 1\n",
            "del html_title\n",
            "html_title, a = 'x', 'y'\n",
            "from os import sep as html_title\n",
            "from os import *\n",
            "html_title = str(1)\n",
            "if a:\n    html_title = 'x'\n",
            "if a: html_title = 'x'\n",
            "globals()['html_title'] = 'x'\n",
            "def f():\n    global html_title\n    html_title = 'x'\n",
        ] {
            let conf = format!("html_title = 5\n{rest}");
            assert_eq!(typed(&conf), None, "{conf}");
            assert_eq!(
                configured(&conf).check_confval_types().records,
                [""; 0],
                "{conf}"
            );
            let known = (!rest.starts_with("def")).then_some("float");
            assert_eq!(typed(&format!("{conf}html_title = 1.5\n")), known, "{conf}");
        }
        // A local variable is another name.
        let conf = "html_title = 5\ndef f():\n    html_title = 'x'\n";
        assert_eq!(typed(conf), Some("int"));
        // What a literal's text names reaches no namespace; the same word in
        // code does.
        for rest in [
            "exclude_patterns = ['_build', 'modules.rst']\n",
            "a = b = 'how to compile'\n",
            "a: str = 'exec'\n",
            "def f():\n    a = {'eval': ['vars']}\n",
        ] {
            let conf = format!("html_title = 5\n{rest}");
            assert_eq!(typed(&conf), Some("int"), "{conf}");
        }
        for rest in [
            "exec(\"html_title = 'x'\")\n",
            "a = exec(\"html_title = 'x'\")\n",
            "a = ['b', exec(\"html_title = 'x'\")]\n",
            "a = f'{exec(\"html_title = 1\")}'\n",
        ] {
            let conf = format!("html_title = 5\n{rest}");
            assert_eq!(typed(&conf), None, "{conf}");
        }
        // Sphinx 9.1.0: `S5b/t43/review/reach_literal.out`.
        let conf = "templates_path = '_templates'\nexclude_patterns = ['_build', 'modules.rst']\n";
        assert_eq!(
            configured(conf).check_confval_types().records,
            ["The config value `templates_path' has type `str'; expected `list'."]
        );
        // An override gives a type whatever `conf.py` does, that of Sphinx's
        // conversion, and a refused one leaves `conf.py`'s.
        let mut config = configured(
            "html_title = str(1)\nepub_tocdepth = 'x'\nextensions = ['sphinx.ext.intersphinx']\n",
        );
        assert!(config
            .apply_override("epub_tocdepth", "x")
            .unwrap()
            .is_some());
        for (key, value) in [("html_title", "T"), ("intersphinx_timeout", "5")] {
            assert_eq!(config.apply_override(key, value).unwrap(), None);
        }
        for (key, value) in [
            ("latex_documents", "x"),
            ("epub_exclude_files", "a,b"),
            ("man_show_urls", "1"),
            ("epub_tocdup", "0"),
            ("linkcheck_retries", "99999999999999999999"),
            ("html_context.a", "1"),
            ("maximum_signature_line_length", "1"),
        ] {
            assert_eq!(config.apply_override(key, value).unwrap(), None);
        }
        let types: Vec<_> = config
            .conf_types
            .iter()
            .map(|(k, t)| (k.as_str(), *t))
            .collect();
        assert_eq!(
            types,
            [
                ("epub_exclude_files", "list"),
                ("epub_tocdepth", "str"),
                ("epub_tocdup", "bool"),
                ("html_context", "dict"),
                ("html_title", "str"),
                ("intersphinx_timeout", "str"),
                ("latex_documents", "str"),
                ("linkcheck_retries", "int"),
                ("man_show_urls", "bool"),
                ("maximum_signature_line_length", "str"),
            ]
        );
        assert_eq!(config.validate_confval_types().len(), 4);
    }

    /// What a statement's string literals say is data: only its code reaches
    /// the module's namespace, an f-string's fields among it. Whether Sphinx
    /// 9.1.0 prints the record is `S5b/t43/b/reach.out`; where it does not,
    /// the statement binds `html_title` again (or, for `getattr` of
    /// `__builtins__`, raises).
    #[test]
    fn a_word_in_a_string_reaches_no_namespace() {
        let record = "The config value `html_title' has type `int'; expected `str'.";
        let code = "code = \"html_title = 'a'\"\n";
        let mut wrong = Vec::new();
        for (before, after, recorded) in [
            ("", "x = 'exec'\n__builtins__[x](code)\n", false),
            ("import sys\n", "sys.path.insert(0, 'a/modules')\n", true),
            (
                "import os, sys\n",
                "sys.path.insert(0, os.path.abspath('../modules'))\n",
                true,
            ),
            (
                "",
                "html_context = {}\nhtml_context['k'] = 'modules.rst'\n",
                true,
            ),
            ("", "x = 1\na = f'modules {x}'\n", true),
            ("", "x = 1\na = f'{{eval}} {x}'\n", true),
            ("", "def f():\n    print('exec')\n", true),
            ("", "exec(\"html_title = 'a'\")\n", false),
            ("", "eval(\"globals().update(html_title='a')\")\n", false),
            (
                "",
                "getattr(__builtins__, 'exec')(\"html_title = 'a'\")\n",
                false,
            ),
            ("", "f\"{globals().update(html_title='a')}\"\n", false),
            ("", "exec(code)\n", false),
            ("", "f'{exec(code)}'\n", false),
            ("", "x = 1\nf\"{x:'>{exec(code) or 3}}\"\n", false),
            ("", "f'{f\"{exec(code)}\"}'\n", false),
            // An attribute looked up by a name in a string.
            (
                "import builtins as b\n",
                "getattr(b, 'exec')(code)\n",
                false,
            ),
            (
                "import builtins as b, operator\n",
                "operator.attrgetter('exec')(b)(code)\n",
                false,
            ),
            (
                "import builtins as b, operator\n",
                "operator.methodcaller('exec', code)(b)\n",
                false,
            ),
            (
                "import builtins as b\n",
                "b.__getattribute__('exec')(code)\n",
                false,
            ),
        ] {
            let conf = format!("{before}html_title = 5\n{code}{after}");
            let expected: &[&str] = if recorded { &[record] } else { &[] };
            if configured(&conf).check_confval_types().records != expected {
                wrong.push(after);
            }
        }
        assert_eq!(wrong, [""; 0]);

        // Nor does it make a plain dict's item one of the configuration.
        let conf = "import sys\nhtml_context = {}\nsys.path.insert(0, 'modules')\n\
                    html_context['rst_prolog'] = 'x'\n";
        assert!(configured(conf).check_evaluated(false).is_ok());
    }

    /// A name bound to what reaches the module's namespace reaches it too,
    /// from then on. Sphinx 9.1.0 prints no record where a row has `false`
    /// (`S5b/t43/b/taint.out`): `html_title` is bound again. The one
    /// exception is `s.modules[__name__]`, which is the module `builtins` in
    /// a `conf.py`: Sphinx prints the record, and this crate does not.
    #[test]
    fn a_name_bound_to_a_reach_is_a_reach() {
        let record = "The config value `html_title' has type `int'; expected `str'.";
        let names = "code = \"html_title = 'a'\"\nk = 'html_' + 'title'\nn = 'exec'\n";
        let mut wrong = Vec::new();
        for (before, after, recorded) in [
            ("def f(): pass\n", "f.__globals__[k] = 'a'\n", false),
            ("import builtins as b\n", "getattr(b, n)(code)\n", false),
            ("import os, builtins as b\n", "getattr(b, n)(code)\n", false),
            ("from builtins import exec as e\n", "e(code)\n", false),
            ("g = globals\n", "g()['html_title'] = 'a'\n", false),
            (
                "import sys as s\n",
                "s.modules[__name__].html_title = 'a'\n",
                false,
            ),
            ("import os as o\n", "o.path.join('a', 'b')\n", true),
            (
                "import os as o\ng = globals\n",
                "o.path.join('a', 'b')\n",
                true,
            ),
            (
                "import os, sys, builtins\n",
                "sys.path.insert(0, 'a')\n",
                true,
            ),
            (
                "import sys\nsys.modules['x'] = None\n",
                "sys.path.insert(0, 'a')\n",
                true,
            ),
            (
                "",
                "def linkcode_resolve(domain, info): return getattr(info, 'module', None)\n",
                true,
            ),
            (
                "",
                "def linkcode_resolve(domain, info):\n    obj = getattr(info, 'module', None)\n    \
                 return obj\n",
                true,
            ),
            // Every way to bind a name.
            ("g = globals\n", "g()[k] = 'a'\n", false),
            ("g = h = globals\n", "h()[k] = 'a'\n", false),
            ("g, h = 1, globals\n", "h()[k] = 'a'\n", false),
            ("g = [1]\ng += [globals]\n", "g[1]()[k] = 'a'\n", false),
            ("g = {}\ng['x'] = globals\n", "g['x']()[k] = 'a'\n", false),
            ("g = globals\nh = g\n", "h()[k] = 'a'\n", false),
            ("if 1: g = globals\n", "g()[k] = 'a'\n", false),
            ("for g in [globals]: pass\n", "g()[k] = 'a'\n", false),
            (
                "with nullcontext(globals) as g:\n    pass\n",
                "g()[k] = 'a'\n",
                false,
            ),
            ("(g := globals)\n", "g()[k] = 'a'\n", false),
            ("g = lambda: globals()\n", "g()[k] = 'a'\n", false),
            ("def g(): return globals()\n", "g()[k] = 'a'\n", false),
            ("def g():\n    return globals()\n", "g()[k] = 'a'\n", false),
            ("class g: h = globals\n", "g.h()[k] = 'a'\n", false),
            // A body that names what is bound after it.
            (
                "def f():\n    g()[k] = 'a'\ng = globals\n",
                "f()\n",
                false,
            ),
            ("def f(): g()[k] = 'a'\ng = globals\n", "f()\n", false),
            (
                "f = lambda: g().update({k: 'a'})\ng = globals\n",
                "f()\n",
                false,
            ),
            // One bound in the one-line body of a header that holds the reach.
            // What `g()['html_title']` names takes the type away by itself.
            (
                "for h in [globals]: g = h\n",
                "g()['html_title'] = 'a'\n",
                false,
            ),
            ("for h in [globals]: g = h\n", "g()[k] = 'a'\n", false),
            (
                "with nullcontext(globals) as h: g = h\n",
                "g()[k] = 'a'\n",
                false,
            ),
            ("if (h := globals): g = h\n", "g()[k] = 'a'\n", false),
            (
                "for h in [globals]: i = h; g = i; j = 1\n",
                "g()[k] = 'a'\n",
                false,
            ),
            ("if 'x' not in globals(): x = 1\n", "y = x\n", true),
            // A string that another look-up resolves (`S5b/t43/b/lookup.out`).
            (
                "import importlib\nm = importlib.import_module('builtins')\n",
                "getattr(m, 'ex' + 'ec')(code)\n",
                false,
            ),
            (
                "import pydoc\n",
                "pydoc.locate('builtins.exec')(code)\n",
                false,
            ),
            (
                "import pkgutil\n",
                "pkgutil.resolve_name('builtins:exec')(code)\n",
                false,
            ),
            (
                "from sphinx.util import import_object\n",
                "import_object('builtins.exec')(code)\n",
                false,
            ),
            (
                "import sys\n",
                "sys._getframe().f_globals['__builtins__']['exec'](code)\n",
                false,
            ),
            (
                "import sys, operator\nd = sys._getframe().f_builtins\n",
                "operator.itemgetter('exec')(d)(code)\n",
                false,
            ),
            // An object no statement binds to a reach, looked up by name.
            (
                "import sys\n",
                "getattr(getattr(sys, 'modules')['builtins'], 'ex' + 'ec')(code)\n",
                false,
            ),
        ] {
            let conf = format!("{before}{names}html_title = 5\n{after}");
            let expected: &[&str] = if recorded { &[record] } else { &[] };
            if configured(&conf).check_confval_types().records != expected {
                wrong.push((before, after));
            }
        }
        assert_eq!(wrong, [("", ""); 0]);
    }

    /// The value of a whole `-D` is the view's, over `conf.py`'s of any name.
    #[test]
    fn an_override_replaces_the_literal_of_every_registered_name() {
        let mut config = configured("html_title = 'x'\n");
        assert_eq!(config.apply_override("html_title", "T").unwrap(), None);
        let view = html_config::HtmlConfig::new(&config, Path::new("conf"));
        assert_eq!(view.html_title, "T");
        assert_in_step(&config);
    }

    /// The `ExtensionError` of a `check_confval_types` that raises `cause`.
    fn type_check_crash(cause: &str) -> crate::rst::SphinxCrash {
        crate::rst::SphinxCrash::extension_error(
            "Extension error (sphinx.config)",
            "check_confval_types",
            "config-inited",
            cause,
        )
    }

    /// The fields of [`BuildConfig`] serde skips, in declaration order:
    /// what [`BuildConfig::carry_transient_fields`] carries across a `-D`
    /// override's round trip.
    const TRANSIENT_FIELDS: [&str; 12] = [
        "source_suffix_error",
        "conf_types",
        "unevaluable",
        "config_crashes",
        "discovery_types",
        "decoration_crashes",
        "raw_under_overrides",
        "native_table_keys",
        "unevaluated_html_keys",
        "epub_copyright_set",
        "epub_css_files_setting",
        "override_notices",
    ];

    /// An override's round trip through JSON keeps every field serde
    /// skips, so that a library caller that applies `-D` overrides and
    /// builds without the CLI sees what the CLI does. The fields serde
    /// skips are those `Debug` prints and JSON leaves out: a new one fails
    /// here until it is listed and carried.
    #[test]
    fn an_override_carries_every_transient_field() {
        let default = BuildConfig::default();
        let json = serde_json::to_value(&default).unwrap();
        let debug = format!("{default:#?}");
        let skipped: Vec<&str> = debug
            .lines()
            .filter_map(|line| line.strip_prefix("    "))
            .filter(|line| !line.starts_with(' '))
            .filter_map(|line| line.split_once(": ").map(|(name, _)| name))
            .filter(|name| json.get(name).is_none())
            .collect();
        assert_eq!(skipped, TRANSIENT_FIELDS);

        let temp_dir = TempDir::new().unwrap();
        let conf = temp_dir.path().join("conf.py");
        fs::write(
            &conf,
            "rst_prolog = f'{x}'\nrst_epilog = 1\nsource_suffix = 1\n\
             exclude_patterns = ('_build',)\nhtml_logo = f'{x}'\n\
             epub_copyright = 'E'\nepub_css_files = []\n\
             def setup(app):\n    del app.config.rst_prolog\n",
        )
        .unwrap();
        let mut config = BuildConfig::from_conf_py(&conf).unwrap();
        // Only a YAML or JSON file sets it.
        config.native_table_keys = vec!["theme.name".to_string()];
        config.extensions = vec!["sphinx_needs".to_string()];
        assert_eq!(config.apply_override("needs_x", "1").unwrap(), None);
        assert_eq!(config.apply_override("html_title", "T").unwrap(), None);
        let transient = |config: &BuildConfig| {
            [
                format!("{:?}", config.source_suffix_error),
                format!("{:?}", config.conf_types.get("html_title")),
                format!("{:?}", config.unevaluable),
                format!("{:?}", config.config_crashes),
                format!("{:?}", config.discovery_types),
                format!("{:?}", config.decoration_crashes),
                format!("{:?}", config.raw_under_overrides.get("html_title")),
                format!("{:?}", config.native_table_keys),
                format!("{:?}", config.unevaluated_html_keys),
                format!("{:?}", config.epub_copyright_set),
                format!("{:?}", config.epub_css_files_setting),
                format!("{:?}", config.override_notices),
            ]
        };
        let before = transient(&config);
        for (field, (set, unset)) in TRANSIENT_FIELDS
            .iter()
            .zip(before.iter().zip(transient(&default)))
        {
            assert_ne!(*set, unset, "{field} is set");
        }
        assert_eq!(config.apply_override("project", "Other").unwrap(), None);
        assert_eq!(config.project, "Other");
        assert_eq!(transient(&config), before);
    }

    /// The top-level keys of a YAML or JSON file that carry the name of a
    /// configuration value of Sphinx's configure the HTML view as `conf.py`
    /// does; the keys of the native tables are listed, not mapped.
    #[test]
    fn a_config_file_fills_conf_values() {
        use test_literals::{d, i, s};
        let temp_dir = TempDir::new().unwrap();
        let load = |name: &str, content: &str| {
            let path = temp_dir.path().join(name);
            fs::write(&path, content).unwrap();
            let config = BuildConfig::from_file(&path).unwrap();
            assert_in_step(&config);
            config
        };
        let yaml = load(
            "a.yaml",
            "project: Native\nhtml_title: Native Title\nhtml_context:\n  zeta: 1\n  alpha: 2\n\
             output:\n  html_theme: sphinx_rtd_theme\ntheme:\n  name: x\n",
        );
        let json = load(
            "a.json",
            r#"{"project": "Native", "html_title": "Native Title",
                "html_context": {"zeta": 1, "alpha": 2},
                "output": {"html_theme": "sphinx_rtd_theme"}, "theme": {"name": "x"}}"#,
        );
        for config in [&yaml, &json] {
            assert_eq!(config.conf_values["project"], "Native");
            assert_eq!(config.conf_values["html_title"], "Native Title");
            assert_eq!(
                config.native_table_keys,
                ["output.html_theme", "theme.name"]
            );
            assert!(!config.conf_values.contains_key("output"));
            // Typed defaults the file does not set stay out.
            assert_eq!(config.conf_values.len(), 3);
        }
        assert_eq!(
            yaml.conf_literals["html_context"],
            d([("zeta", i(1)), ("alpha", i(2))])
        );
        // `serde_json` sorts an object's keys.
        assert_eq!(
            json.conf_literals["html_context"],
            d([("alpha", i(2)), ("zeta", i(1))])
        );

        // `project_copyright` wins in either order, as in `conf.py`.
        for content in [
            "copyright: A\nproject_copyright: P\n",
            "project_copyright: P\ncopyright: A\n",
        ] {
            let config = load("b.yaml", content);
            assert_eq!(config.conf_literals["copyright"], s("P"), "{content}");
        }
        // `master_doc` is `root_doc`, whose typed field the build reads.
        let config = load("b.yaml", "root_doc: a\nmaster_doc: contents\n");
        assert_eq!(config.root_doc.as_deref(), Some("contents"));
        // A plain scalar where the setting is a `str` is its text.
        let config = load(
            "b.yaml",
            "version: 1.10\nproject: 2024\nhtml_static_path: [2024]\nhtml_permalinks: false\n",
        );
        assert_eq!(config.version.as_deref(), Some("1.10"));
        assert_eq!(config.conf_values["version"], "1.10");
        assert_eq!(config.conf_values["project"], "2024");
        assert_eq!(
            config.conf_values["html_static_path"],
            serde_json::json!(["2024"])
        );
        assert_eq!(config.conf_values["html_permalinks"], false);
        // An int outside `i64` is its digits in both maps and in the typed
        // field; a value JSON cannot hold is skipped.
        let config = load(
            "b.yaml",
            "html_context: {n: 18446744073709551615, 1: a}\nhtml_theme_options: {w: .nan}\n",
        );
        assert_eq!(
            config.conf_values["html_context"],
            serde_json::json!({"n": "18446744073709551615", "1": "a"})
        );
        assert!(!config.conf_values.contains_key("html_theme_options"));
        assert!(!config.conf_literals.contains_key("html_theme_options"));
    }

    /// An `-A`, and a dotted `-D`, over the `html_context` of a YAML file
    /// adds to the file's entries in the two maps and in the typed field.
    #[test]
    fn a_define_adds_to_the_html_context_of_a_config_file() {
        use test_literals::{d, i, s};
        let temp_dir = TempDir::new().unwrap();
        let path = temp_dir.path().join("a.yaml");
        fs::write(&path, "html_context:\n  zeta: 1\n  alpha: [x]\n").unwrap();
        let mut config = BuildConfig::from_file(&path).unwrap();
        config.define_html_context("beta", "007");
        config.apply_override("html_context.zeta", "z").unwrap();
        assert_eq!(
            config.conf_literals["html_context"],
            d([
                ("zeta", s("z")),
                ("alpha", test_literals::l([s("x")])),
                ("beta", i(7)),
            ])
        );
        let json = serde_json::json!({"zeta": "z", "alpha": ["x"], "beta": 7});
        assert_eq!(config.conf_values["html_context"], json);
        assert_eq!(serde_json::to_value(&config.html_context).unwrap(), json);
        assert_in_step(&config);
    }

    /// `convert_overrides` (`SP/sphinx/config.py:354-399`) over a value of
    /// the HTML classification no typed field holds in Sphinx's shape.
    #[test]
    fn the_table_keys_take_sphinxs_override_grammar() {
        use serde_json::json;
        for (key, value, stored) in [
            ("html_permalinks", "0", json!(false)),
            ("html_permalinks", "1", json!(true)),
            (
                "html_use_opensearch",
                "https://example.org",
                json!("https://example.org"),
            ),
            ("html_style", "mine.css", json!("mine.css")),
            ("project_copyright", "P", json!("P")),
            ("html_domain_indices", "0", json!(false)),
            ("html_domain_indices", "py-modindex", json!("py-modindex")),
            ("html_domain_indices", "", json!("")),
            ("html_secnumber_suffix", " - ", json!(" - ")),
            ("html4_writer", "1", json!(true)),
            ("mathjax3_config", "x", json!("x")),
            ("mathjax2_config", "x", json!("x")),
            ("mathjax_inline", "$, $", json!(["$", " $"])),
            ("html_theme_path", "a,b", json!(["a", "b"])),
            ("author", "A", json!("A")),
            ("html_compact_lists", "0", json!(false)),
        ] {
            let mut config = BuildConfig::default();
            assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
            assert_eq!(config.conf_values[key], stored, "{key}={value}");
            assert_in_step(&config);
        }
        let mut config = BuildConfig::default();
        config.apply_override("project_copyright", "P").unwrap();
        assert_eq!(config.conf_literals["copyright"], test_literals::s("P"));
        for value in ["x", "true", ""] {
            let error = config
                .apply_override("html_permalinks", value)
                .unwrap_err()
                .to_string();
            assert_eq!(
                error,
                format!("'html_permalinks' must be '0' or '1', got '{value}'")
            );
        }
        // Sphinx registers no `pygments_dark_style`, a theme's setting.
        for key in ["totally_unknown_key", "pygments_dark_style"] {
            assert_eq!(
                config.apply_override(key, "1").unwrap(),
                Some(format!(
                    "unknown config value '{key}' in override, ignoring"
                ))
            );
            assert!(!config.conf_values.contains_key(key));
        }
    }

    /// The overrides change the transient state Sphinx would: a `-D
    /// source_suffix` replaces a `conf.py` binding of the name this crate
    /// could not evaluate, but not one of an attribute of that name
    /// ([`crate::python_config::Unevaluable::overridable`]), and an
    /// override of a discovery key, a list, drops the literal's type and
    /// its type warning. One code path for the CLI and a library caller.
    #[test]
    fn overrides_replace_what_conf_py_bound() {
        let temp_dir = TempDir::new().unwrap();
        let conf = temp_dir.path().join("conf.py");
        let read = |content: &str| {
            fs::write(&conf, content).unwrap();
            BuildConfig::from_conf_py(&conf).unwrap()
        };

        let mut config = read("source_suffix = f'{x}'\n");
        assert!(config.check_evaluated(false).is_err());
        assert_eq!(
            config.apply_override("source_suffix", ".txt").unwrap(),
            None
        );
        assert!(config.check_evaluated(false).is_ok());

        let mut config =
            read("source_suffix = ['.rst']\ndef setup(app):\n    app.config.source_suffix = x\n");
        assert!(config.check_evaluated(false).is_err());
        assert_eq!(
            config.apply_override("source_suffix", ".txt").unwrap(),
            None
        );
        assert!(config.check_evaluated(false).is_err());

        let mut config = read("exclude_patterns = ('_build',)\ntemplates_path = 'x'\n");
        assert_eq!(
            config.apply_override("exclude_patterns", "drafts").unwrap(),
            None
        );
        assert_eq!(
            config.discovery_types,
            std::collections::BTreeMap::from([("templates_path", "str")])
        );
        assert_eq!(
            config.check_confval_types().records,
            ["The config value `templates_path' has type `str'; expected `list'."]
        );
    }

    #[test]
    fn override_string_bool_number_and_list() {
        let mut config = BuildConfig::default();
        config.apply_override("project", "Custom").unwrap();
        assert_eq!(config.project, "Custom");

        config.apply_override("fail_on_warning", "1").unwrap();
        assert!(config.fail_on_warning);
        config.apply_override("fail_on_warning", "False").unwrap();
        assert!(!config.fail_on_warning);

        config.apply_override("max_cache_size_mb", "64").unwrap();
        assert_eq!(config.max_cache_size_mb, 64);

        config
            .apply_override("exclude_patterns", "drafts/**,_scratch")
            .unwrap();
        assert_eq!(
            config.exclude_patterns,
            vec!["drafts/**".to_string(), "_scratch".to_string()]
        );
    }

    /// Sphinx's `Config.__init__` files every dotted `-D name.entry=value`
    /// as `raw_config.setdefault(name, {})[entry] = value`, split at the
    /// first dot, the value the string given, with no warning
    /// (`SP/sphinx/config.py:309-312`): the entry joins the raw
    /// configuration, the typed field following where this crate holds the
    /// dict. This crate's own sections are out of reach: Sphinx files
    /// `output.minify_html` under a raw `output` it never reads. Probed
    /// (`S/t19b8b/out/dotted.out`, `out/dotted_*.out`).
    #[test]
    fn a_dotted_override_files_an_entry_as_sphinx_does() {
        use serde_json::json;
        let mut config = BuildConfig::default();
        for (key, value) in [
            ("output.minify_html", "true"),
            ("theme.name", "furo"),
            ("html_theme_options.x", "1"),
            ("html_theme_options.y", "2"),
            ("numfig_format.a.b", "x"),
            ("foo.bar", "1"),
            (".x", "1"),
        ] {
            assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
        }
        assert!(!config.output.minify_html);
        assert_eq!(config.theme.name, BuildConfig::default().theme.name);
        assert_eq!(
            config.conf_values["output"],
            json!({ "minify_html": "true" })
        );
        assert_eq!(config.conf_values["theme"], json!({ "name": "furo" }));
        assert_eq!(
            config.conf_values["html_theme_options"],
            json!({ "x": "1", "y": "2" })
        );
        assert_eq!(config.conf_values["foo"], json!({ "bar": "1" }));
        assert_eq!(config.conf_values[""], json!({ "x": "1" }));
        assert_eq!(config.numfig_format["a.b"], "x");
        assert_eq!(config.numfig_format["figure"], "Fig. %s");

        // Into the dict conf.py assigned.
        let mut config = BuildConfig::default();
        config
            .conf_values
            .insert("html_theme_options".to_string(), json!({ "y": 2 }));
        config
            .numfig_format
            .insert("figure".to_string(), "F %s".to_string());
        config
            .conf_values
            .insert("numfig_format".to_string(), json!({ "figure": "F %s" }));
        for (key, value) in [
            ("html_theme_options.x", "1"),
            ("numfig_format.table", "T %s"),
        ] {
            assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
        }
        assert_eq!(
            config.conf_values["html_theme_options"],
            json!({ "y": 2, "x": "1" })
        );
        assert_eq!(
            config.numfig_format,
            [
                ("code-block", "Listing %s"),
                ("figure", "F %s"),
                ("section", "Section %s"),
                ("table", "T %s"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
        );
    }

    /// `-D source_suffix..md=markdown` adds `.md` to a `conf.py` dict, and
    /// with no `conf.py` value makes the dict that replaces the default:
    /// `{'.md': 'markdown'}` alone, whose root document `index.md` Sphinx
    /// then cannot find. Probed (`S/t19b8b/out/dotted_suffix_*.out`).
    #[test]
    fn a_dotted_source_suffix_override_adds_one_suffix() {
        let suffixes = |config: &BuildConfig| {
            config
                .source_suffix
                .0
                .iter()
                .map(|(suffix, filetype)| format!("{suffix}={filetype}"))
                .collect::<Vec<_>>()
        };
        let mut unset = BuildConfig::default();
        assert_eq!(
            unset
                .apply_override("source_suffix..md", "markdown")
                .unwrap(),
            None
        );
        assert_eq!(suffixes(&unset), [".md=markdown"]);
        assert_eq!(unset.source_suffix.first(), ".md");

        let mut dict = BuildConfig::default();
        dict.conf_values.insert(
            "source_suffix".to_string(),
            serde_json::json!({ ".rst": "restructuredtext" }),
        );
        for (key, value) in [
            ("source_suffix..md", "markdown"),
            ("source_suffix..txt", ""),
        ] {
            assert_eq!(dict.apply_override(key, value).unwrap(), None, "{key}");
        }
        assert_eq!(
            suffixes(&dict),
            [
                ".rst=restructuredtext",
                ".md=markdown",
                ".txt=restructuredtext"
            ]
        );
    }

    /// A dotted `-D` over a `conf.py` value that is no dict is the
    /// `TypeError` Sphinx 9.1.0's `Config.__init__` raises, before any
    /// record: `'<type>' object does not support item assignment`, or a
    /// list's own message. The first dotted override in command-line order
    /// that meets one is the crash. Probed (`S/t19b8b/out/dotted.out`,
    /// `out/dotted_float_conf.out`).
    #[test]
    fn a_dotted_override_over_a_value_that_is_no_dict_crashes() {
        use serde_json::json;
        let crash = |name: &str, value: serde_json::Value, tuple: bool| {
            let mut config = BuildConfig::default();
            config.conf_values.insert(name.to_string(), value);
            if tuple {
                config.discovery_types.insert("exclude_patterns", "tuple");
            }
            let overrides = [
                ("project".to_string(), "x".to_string()),
                (format!("{name}.x"), "1".to_string()),
            ];
            let crash = config
                .override_crash(&overrides)
                .map(|crash| crash.to_string());
            let error = config
                .apply_override(&overrides[1].0, "1")
                .map_err(|error| error.to_string());
            // `apply_override` alone, as a library caller would use it,
            // refuses the override with the same text.
            assert_eq!(error, crash.clone().map_or(Ok(None), Err), "{name}");
            crash
        };
        let item = |type_name: &str| {
            Some(format!(
                "TypeError: '{type_name}' object does not support item assignment"
            ))
        };
        assert_eq!(
            crash("source_suffix", json!([".rst"]), false),
            Some("TypeError: list indices must be integers or slices, not str".to_string())
        );
        assert_eq!(crash("source_suffix", json!(".rst"), false), item("str"));
        assert_eq!(
            crash("exclude_patterns", json!(["_build"]), true),
            item("tuple")
        );
        assert_eq!(crash("html_logo", json!(null), false), item("NoneType"));
        assert_eq!(crash("numfig_secnum_depth", json!(1), false), item("int"));
        assert_eq!(crash("foo", json!(1.5), false), item("float"));
        assert_eq!(crash("smartquotes", json!(true), false), item("bool"));
        assert_eq!(crash("source_suffix", json!({ ".rst": "x" }), false), None);

        let mut config = BuildConfig::default();
        config
            .conf_values
            .insert("exclude_patterns".to_string(), json!(["_build"]));
        config.conf_values.insert("project".to_string(), json!("P"));
        let overrides = |keys: &[&str]| {
            keys.iter()
                .map(|key| (key.to_string(), "1".to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            config.override_crash(&overrides(&["html_theme_options.x", "foo.y"])),
            None
        );
        assert_eq!(
            config
                .override_crash(&overrides(&["foo.y", "project.x", "exclude_patterns.x"]))
                .map(|crash| crash.to_string()),
            item("str")
        );
    }

    /// Sphinx keeps a whole `-D` apart from the raw configuration a dotted
    /// one goes into (`self._overrides`, `SP/sphinx/config.py:303-312`):
    /// after a whole override, a dotted one of the same name crashes on
    /// `conf.py`'s value alone, files its entry beneath the whole value, and
    /// leaves the whole value to the hash and the typed field (probe
    /// `S/t19b8b/fix1/probe.fix.out`).
    #[test]
    fn a_dotted_override_after_a_whole_one_reads_conf_py_alone() {
        use serde_json::json;
        let mut config = BuildConfig::default();
        assert_eq!(config.apply_override("html_title", "T").unwrap(), None);
        assert_eq!(config.apply_override("html_title.y", "1").unwrap(), None);
        assert_eq!(config.html_title.as_deref(), Some("T"));
        assert_eq!(config.conf_values.get("html_title"), Some(&json!("T")));
        assert_eq!(
            config.raw_under_overrides.get("html_title"),
            Some(&Some(json!({ "y": "1" })))
        );

        assert_eq!(
            config.apply_override("source_suffix", ".txt").unwrap(),
            None
        );
        assert_eq!(
            config
                .apply_override("source_suffix..md", "markdown")
                .unwrap(),
            None
        );
        assert_eq!(config.source_suffix, SourceSuffix::from_override(".txt"));

        let mut config = BuildConfig::default();
        config
            .conf_values
            .insert("html_title".to_string(), json!("X"));
        assert_eq!(config.apply_override("html_title", "T").unwrap(), None);
        assert_eq!(
            config
                .apply_override("html_title.y", "1")
                .map_err(|error| error.to_string()),
            Err("TypeError: 'str' object does not support item assignment".to_string())
        );
    }

    #[test]
    fn override_html_theme_alias_syncs_both_copies() {
        let mut config = BuildConfig::default();
        config.apply_override("html_theme", "furo").unwrap();
        assert_eq!(config.output.html_theme, "furo");
        assert_eq!(config.theme.name, "furo");
    }

    #[test]
    fn override_templates_path_syncs_template_dirs() {
        let mut config = BuildConfig::default();
        config
            .apply_override("templates_path", "_mytemplates")
            .unwrap();
        assert_eq!(config.templates_path, vec![PathBuf::from("_mytemplates")]);
        assert_eq!(config.template_dirs, vec![PathBuf::from("_mytemplates")]);
    }

    /// `-D master_doc` and `-D root_doc` set the one root Sphinx reads as
    /// `master_doc` first: an override of `master_doc` wins whatever came
    /// before or after it, and one of `root_doc` yields to a `master_doc`
    /// that conf.py or an override set (probe
    /// `scratchpad/t17c-fix3/p2_root_alias.py`).
    #[test]
    fn master_doc_and_root_doc_overrides_set_one_root() {
        let root_after = |conf_master: Option<&str>, overrides: &[(&str, &str)]| {
            let mut config = BuildConfig::default();
            if let Some(master) = conf_master {
                config.root_doc = Some(master.to_string());
                config
                    .conf_values
                    .insert("master_doc".to_string(), serde_json::json!(master));
            }
            for (key, value) in overrides {
                assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
            }
            config.root_doc
        };
        let root = |name: &str| Some(name.to_string());
        assert_eq!(root_after(None, &[("master_doc", "c")]), root("c"));
        assert_eq!(root_after(None, &[("root_doc", "d")]), root("d"));
        assert_eq!(
            root_after(None, &[("master_doc", "c"), ("root_doc", "d")]),
            root("c")
        );
        assert_eq!(
            root_after(None, &[("root_doc", "d"), ("master_doc", "c")]),
            root("c")
        );
        assert_eq!(root_after(Some("a"), &[("root_doc", "d")]), root("a"));
        assert_eq!(root_after(Some("a"), &[("master_doc", "c")]), root("c"));
    }

    #[test]
    fn override_unknown_key_is_ignored_not_error() {
        let mut config = BuildConfig::default();
        let before = config.clone();
        let warning = config.apply_override("totally_unknown_key", "1").unwrap();
        assert_eq!(config, before);
        assert!(warning.unwrap().contains("unknown config value"));

        // So is a section of this crate's own, whole, as Sphinx says of a
        // name it does not know (`S/t19b8b/out/pos_plain_output.out`).
        let warning = config.apply_override("output", "x").unwrap();
        assert_eq!(config, before);
        assert_eq!(
            warning.as_deref(),
            Some("unknown config value 'output' in override, ignoring")
        );
    }

    #[test]
    fn override_option_number_field() {
        let mut config = BuildConfig::default();
        assert!(config
            .apply_override("parallel_jobs", "3")
            .unwrap()
            .is_none());
        assert_eq!(config.parallel_jobs, Some(3));
    }

    #[test]
    fn override_bad_bool_is_an_error() {
        let mut config = BuildConfig::default();
        assert!(config.apply_override("nitpicky", "maybe").is_err());
    }

    #[test]
    fn override_numeric_value_for_unset_string_option_stays_a_string() {
        // sphinx-build sets html_title="2024"; the numeric guess for the
        // Null slot must fall back to a string instead of failing the build.
        let mut config = BuildConfig::default();
        assert!(config
            .apply_override("html_title", "2024")
            .unwrap()
            .is_none());
        assert_eq!(config.html_title, Some("2024".to_string()));
    }

    #[test]
    fn override_dict_member_and_whole_dict() {
        let mut config = BuildConfig::default();

        // -D html_context.banner=on inserts into the map (sphinx-build syntax)
        assert!(config
            .apply_override("html_context.banner", "on")
            .unwrap()
            .is_none());
        assert_eq!(
            config.html_context.get("banner"),
            Some(&serde_json::Value::String("on".to_string()))
        );

        // A whole-dict override warns and is ignored, in Sphinx's words,
        // for every setting whose default is a dict, whether this crate
        // types it or not (`S/t19b8b/out/pos2_*.out`).
        let before = config.clone();
        for key in ["html_context", "html_theme_options", "numfig_format"] {
            assert_eq!(
                config.apply_override(key, "x").unwrap(),
                Some(format!(
                    "cannot override dictionary config setting '{key}', ignoring \
                     (use '{key}.key=value' to set individual elements)"
                )),
                "{key}"
            );
            assert_eq!(config, before, "{key}");
        }
        // In the settings' registration order; `intersphinx_mapping` once
        // the extension registers it, after the built-in ones.
        assert_eq!(config.whole_dict_override_rank("project"), Some(0));
        assert_eq!(config.whole_dict_override_rank("numfig_format"), Some(47));
        assert_eq!(config.whole_dict_override_rank("html_context"), Some(118));
        config.extensions = Vec::new();
        assert_eq!(config.whole_dict_override_rank("intersphinx_mapping"), None);
        assert_eq!(config.whole_dict_override_rank("nosuch"), None);
        config.extensions = vec!["sphinx.ext.intersphinx".to_string()];
        assert_eq!(
            config.whole_dict_override_rank("intersphinx_mapping"),
            Some(237)
        );
    }

    /// `convert_overrides` gives a list setting `value.split(',')`
    /// (`SP/sphinx/config.py:383-384`): no item trimmed, no empty one
    /// dropped (`S/t19b8b/out/list_*.out`).
    #[test]
    fn a_list_override_is_split_at_every_comma() {
        let mut config = BuildConfig::default();
        let strings = |items: &[&str]| {
            items
                .iter()
                .map(|item| item.to_string())
                .collect::<Vec<_>>()
        };
        config.apply_override("include_patterns", "").unwrap();
        assert_eq!(config.include_patterns, strings(&[""]));
        config
            .apply_override("exclude_patterns", "_build, drafts")
            .unwrap();
        assert_eq!(config.exclude_patterns, strings(&["_build", " drafts"]));
        config
            .apply_override("exclude_patterns", "drafts.rst,")
            .unwrap();
        assert_eq!(config.exclude_patterns, strings(&["drafts.rst", ""]));
        config
            .apply_override("suppress_warnings", "ref.ref, toc.not_readable")
            .unwrap();
        assert_eq!(
            config.suppress_warnings,
            strings(&["ref.ref", " toc.not_readable"])
        );
    }

    /// Sphinx's `Config.__init__` puts a dotted `-D name.key=value` into
    /// the raw configuration as given (`config.py:309-312`): the key is
    /// everything after the first dot, and the value is the `str` typed,
    /// never a number, over whatever `conf.py` put under that key, with no
    /// warning. The values are `app.config.html_context` as Sphinx 9.1.0
    /// holds it after these overrides (probed).
    #[test]
    fn a_dotted_html_context_override_keeps_the_text_given() {
        for text in ["0.00001", "1e-7", "1e16", "inf", "007"] {
            let mut config = BuildConfig::default();
            assert_eq!(
                config.apply_override("html_context.x", text).unwrap(),
                None,
                "{text}"
            );
            assert_eq!(
                serde_json::to_value(&config.html_context).unwrap(),
                serde_json::json!({ "x": text }),
                "{text}"
            );
        }

        // `conf.py`'s `html_context = {'x': 1, 'y': True, 'z': [1, 2],
        // 'w': {'v': 1}}`.
        let mut config = BuildConfig {
            html_context: serde_json::from_value(serde_json::json!({
                "x": 1, "y": true, "z": [1, 2], "w": { "v": 1 }
            }))
            .unwrap(),
            ..BuildConfig::default()
        };
        for (key, value) in [
            ("html_context.x", "2"),
            ("html_context.y", "yes"),
            ("html_context.z", "a,b"),
            ("html_context.w", "u"),
            ("html_context.a.b", "c"),
        ] {
            assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
        }
        assert_eq!(
            serde_json::to_value(&config.html_context).unwrap(),
            serde_json::json!({ "x": "2", "y": "yes", "z": "a,b", "w": "u", "a.b": "c" })
        );
    }

    #[test]
    fn intersphinx_and_http_defaults_match_sphinx() {
        let config = BuildConfig::default();
        assert!(config.intersphinx_mapping.is_empty());
        assert_eq!(
            config.intersphinx_disabled_reftypes,
            vec!["std:doc".to_string()],
            "the one default entry is what stops a bare `:doc:` resolving externally"
        );
        assert_eq!(config.intersphinx_resolve_self, "");
        assert_eq!(config.intersphinx_cache_limit, 5);
        assert_eq!(config.intersphinx_timeout, None);
        assert!(config.tls_verify);
        assert_eq!(config.tls_cacerts, None);
        assert_eq!(config.user_agent, None);
    }

    /// Sphinx validates `intersphinx_mapping` at `config-inited` only with
    /// `sphinx.ext.intersphinx` loaded — after the `-D` overrides, so
    /// `-D extensions=sphinx.ext.intersphinx` loads it (`config.py:316-321`)
    /// — and aborts with `ConfigError` after logging each rejected entry.
    /// Without the extension the mapping is an ordinary variable: nothing
    /// is validated and no inventory loads. A mapping that no `conf.py`
    /// wrote (a YAML or JSON configuration's typed value) stands.
    #[test]
    fn intersphinx_mapping_needs_the_extension() {
        let temp_dir = TempDir::new().unwrap();
        let p = temp_dir.path().join("conf.py");
        let duplicated =
            "intersphinx_mapping = {'a': ('https://x/', None), 'b': ('https://x/', None)}\n";
        fs::write(&p, duplicated).unwrap();
        let mut config = BuildConfig::from_file(&p).expect("loading does not validate it");
        assert!(!config.intersphinx_enabled());
        config.init_intersphinx_mapping().expect("not validated");
        assert!(config.intersphinx_mapping.is_empty());

        let mut config = BuildConfig::from_file(&p).unwrap();
        assert_eq!(
            config
                .apply_override("extensions", "sphinx.ext.intersphinx")
                .unwrap(),
            None
        );
        assert!(config.intersphinx_enabled());
        let err = config
            .init_intersphinx_mapping()
            .expect_err("a duplicate target URI must abort");
        assert_eq!(
            err.to_string(),
            "Invalid `intersphinx_mapping` configuration (1 error)."
        );
        assert_eq!(
            err.errors,
            [
                "Invalid target URI value `'https://x/'` in intersphinx_mapping['b'][0]. \
              Target URIs must be unique (other instance in intersphinx_mapping['a'])."
            ]
        );

        fs::write(
            &p,
            "extensions = ['sphinx.ext.intersphinx']\n\
             intersphinx_mapping = {'a': ('https://x/', None)}\n",
        )
        .unwrap();
        let mut config = BuildConfig::from_file(&p).unwrap();
        config.init_intersphinx_mapping().unwrap();
        assert_eq!(
            config.intersphinx_mapping["a"],
            ("https://x/".to_string(), vec![None])
        );
        // Without the extension, even a valid mapping loads nothing.
        config.extensions.clear();
        config.init_intersphinx_mapping().unwrap();
        assert!(config.intersphinx_mapping.is_empty());

        let mut typed = BuildConfig {
            extensions: vec!["sphinx.ext.intersphinx".to_string()],
            ..BuildConfig::default()
        };
        typed
            .intersphinx_mapping
            .insert("t".to_string(), ("https://t/".to_string(), vec![None]));
        typed.init_intersphinx_mapping().unwrap();
        assert_eq!(typed.intersphinx_mapping.len(), 1);
    }

    /// `primary_domain` and `highlight_language` are read-side keys with
    /// Sphinx's defaults (`config.py:257`, `:268`). Their `-D` value is the
    /// string `convert_overrides` returns for a `str` default, `'None'`
    /// included; the parse reads them, and the extension list, through
    /// [`crate::rst::ReadConfig`].
    #[test]
    fn read_config_keys_take_sphinxs_defaults_and_overrides() {
        // Sphinx's own `extensions` default is empty; this crate's default
        // configuration lists three extensions, intersphinx among them.
        assert!(crate::rst::ReadConfig::from(&BuildConfig::default()).intersphinx);
        let mut config = BuildConfig {
            extensions: Vec::new(),
            ..BuildConfig::default()
        };
        assert_eq!(config.primary_domain.as_deref(), Some("py"));
        assert_eq!(config.highlight_language, "default");
        assert_eq!(
            crate::rst::ReadConfig::from(&config),
            crate::rst::ReadConfig::default()
        );

        assert_eq!(config.apply_override("primary_domain", "js").unwrap(), None);
        assert_eq!(
            config
                .apply_override("highlight_language", "python3")
                .unwrap(),
            None
        );
        assert_eq!(
            config
                .apply_override("extensions", "sphinx.ext.intersphinx")
                .unwrap(),
            None
        );
        assert_eq!(
            crate::rst::ReadConfig::from(&config),
            crate::rst::ReadConfig {
                primary_domain: Some("js".to_string()),
                highlight_language: "python3".to_string(),
                intersphinx: true,
                ..crate::rst::ReadConfig::default()
            }
        );
        assert_eq!(
            config.conf_values.get("highlight_language"),
            Some(&serde_json::Value::String("python3".to_string()))
        );

        assert_eq!(
            config.apply_override("primary_domain", "None").unwrap(),
            None
        );
        assert_eq!(config.primary_domain.as_deref(), Some("None"));
        let mut unset = BuildConfig {
            primary_domain: None,
            ..BuildConfig::default()
        };
        assert_eq!(unset.apply_override("primary_domain", "c").unwrap(), None);
        assert_eq!(unset.primary_domain.as_deref(), Some("c"));
    }

    /// `-A name=value` is an int where Python's `int()` reads the value,
    /// the `str` as given otherwise, and the `str` of an int's canonical
    /// digits outside `i64`
    /// ([`BuildConfig::html_define_value`]; oracle: Sphinx 9.1.0's
    /// `.buildinfo` hashes, S/t19b8a/a_hash_probe.sphinx.out).
    #[test]
    fn html_defines_read_through_int() {
        use serde_json::json;
        for (value, expected) in [
            ("007", json!(7)),
            ("1_000", json!(1000)),
            (" 12 ", json!(12)),
            ("+5", json!(5)),
            ("-5", json!(-5)),
            ("-0", json!(0)),
            ("\u{661}\u{662}", json!(12)),
            ("-9223372036854775808", json!(i64::MIN)),
            ("18446744073709551615", json!("18446744073709551615")),
            ("00099999999999999999999", json!("99999999999999999999")),
            (
                "-99_999_999_999_999_999_999",
                json!("-99999999999999999999"),
            ),
            ("1.5", json!("1.5")),
            ("1__0", json!("1__0")),
            ("abc", json!("abc")),
            ("", json!("")),
        ] {
            assert_eq!(BuildConfig::html_define_value(value), expected, "{value:?}");
        }
    }

    /// `-D rst_prolog=...` and `-D rst_epilog=...` are the string as given
    /// (`convert_overrides`: a `str` key, `config.py:395-396`), even one
    /// that spells a number, and reach the parse through
    /// [`crate::rst::ReadConfig`]. `check_confval_types` then reads the
    /// override, a `str`: a mistyped `conf.py` value is not reported.
    #[test]
    fn prolog_and_epilog_take_overrides() {
        let mut config = BuildConfig::default();
        config.set_conf_literal("rst_epilog", PyLiteral::Int(1));
        config.decoration_crashes = vec![("rst_epilog".to_string(), "int".to_string())];
        config.unevaluable = vec![crate::python_config::Unevaluable {
            key: "rst_prolog",
            line: 3,
            reason: "unsupported expression".to_string(),
            file: "conf.py".to_string(),
            overridable: true,
        }];
        for (key, value) in [("rst_prolog", ".. |a| replace:: A"), ("rst_epilog", "1")] {
            assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
        }
        assert_eq!(config.validate_confval_types(), Vec::<String>::new());
        // Sphinx reads the override, never what conf.py bound the key to:
        // neither the binding this crate could not evaluate nor the value
        // its reader crashes on.
        assert!(config.check_evaluated(false).is_ok());
        assert_eq!(config.decoration_crashes, Vec::new());
        assert_eq!(
            crate::rst::ReadConfig::from(&config),
            crate::rst::ReadConfig {
                rst_prolog: Some(".. |a| replace:: A".to_string()),
                rst_epilog: Some("1".to_string()),
                ..crate::rst::ReadConfig::from(&BuildConfig::default())
            }
        );
        assert_eq!(
            config.conf_values.get("rst_epilog"),
            Some(&serde_json::Value::String("1".to_string()))
        );
    }

    /// An override of one key leaves the other's unevaluable binding and
    /// crash in place, and an unrelated override keeps both
    /// ([`BuildConfig::check_evaluated`],
    /// [`crate::rst::ReadConfig::decoration_crash`], the prolog's first).
    #[test]
    fn an_override_replaces_only_its_own_key() {
        let binding = |key| crate::python_config::Unevaluable {
            key,
            line: 2,
            reason: "an import".to_string(),
            file: "conf.py".to_string(),
            overridable: true,
        };
        let mut config = BuildConfig {
            unevaluable: vec![binding("rst_epilog")],
            decoration_crashes: vec![
                ("rst_prolog".to_string(), "list".to_string()),
                ("rst_epilog".to_string(), "dict".to_string()),
            ],
            ..BuildConfig::default()
        };
        assert_eq!(
            crate::rst::ReadConfig::from(&config)
                .decoration_crash
                .as_deref(),
            Some("list")
        );
        for (key, value) in [("project", "P"), ("rst_prolog", "x")] {
            assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
        }
        assert_eq!(
            config.check_evaluated(false).unwrap_err().to_string(),
            "cannot evaluate rst_epilog (conf.py, line 2: an import): sphinx-ultra reads \
             conf.py without running it, so rst_prolog and rst_epilog must be string literals; \
             set it with -D rst_epilog=... to build without editing conf.py"
        );
        assert_eq!(
            crate::rst::ReadConfig::from(&config)
                .decoration_crash
                .as_deref(),
            Some("dict")
        );
    }

    /// An override of a key keeps the key's bindings no override
    /// replaces, of an attribute or an item of that name
    /// ([`crate::python_config::Unevaluable::overridable`]), and the
    /// configuration error reports such a binding before any other,
    /// whatever its line: no override builds while one stands, so its
    /// message offers none, and no message that offers one is shown
    /// while one stands.
    #[test]
    fn an_override_keeps_a_binding_sphinx_reads_over_it() {
        let binding = |key, line, overridable| crate::python_config::Unevaluable {
            key,
            line,
            reason: if overridable {
                "unsupported expression".to_string()
            } else {
                "an assignment to an attribute of that name".to_string()
            },
            file: "conf.py".to_string(),
            overridable,
        };
        let mut config = BuildConfig {
            unevaluable: vec![
                binding("rst_prolog", 1, true),
                binding("rst_epilog", 2, true),
                binding("rst_prolog", 5, false),
            ],
            ..BuildConfig::default()
        };
        let attribute = "cannot evaluate rst_prolog (conf.py, line 5: an assignment to an \
                         attribute of that name): sphinx-ultra reads conf.py without running \
                         it, so rst_prolog and rst_epilog must be string literals; conf.py \
                         changes an attribute or item of that name, which a -D rst_prolog=... \
                         override does not replace, so edit conf.py";
        assert_eq!(
            config.check_evaluated(false).unwrap_err().to_string(),
            attribute
        );
        assert_eq!(config.apply_override("rst_prolog", "x").unwrap(), None);
        let left: Vec<(&str, usize)> = config
            .unevaluable
            .iter()
            .map(|binding| (binding.key, binding.line))
            .collect();
        assert_eq!(left, [("rst_epilog", 2), ("rst_prolog", 5)]);
        assert_eq!(
            config.check_evaluated(false).unwrap_err().to_string(),
            attribute
        );
        assert_eq!(config.apply_override("rst_epilog", "y").unwrap(), None);
        assert_eq!(
            config.check_evaluated(false).unwrap_err().to_string(),
            attribute
        );
    }

    /// The read-side keys of wave 5a T17a take a `-D` override as Sphinx's
    /// `convert_overrides` gives it: the string for a `str`- or
    /// `None`-defaulted key, the bool grammar `0`/`1` for the math domain's
    /// two bools (any other value a `ConfigError`). They reach the parse
    /// through [`crate::rst::ReadConfig`] and the resolution through
    /// [`crate::env::math::MathConfig`].
    #[test]
    fn role_and_math_keys_take_overrides() {
        let mut config = BuildConfig::default();
        for (key, value) in [
            ("default_role", "obj"),
            ("manpages_url", "https://man/{path}"),
            ("math_number_all", "1"),
            ("math_eqref_format", "({number})"),
            ("math_numfig", "0"),
            ("math_numsep", "-"),
        ] {
            assert_eq!(config.apply_override(key, value).unwrap(), None, "{key}");
        }
        assert_eq!(
            crate::rst::ReadConfig::from(&config),
            crate::rst::ReadConfig {
                default_role: Some("obj".to_string()),
                manpages_url: Some("https://man/{path}".to_string()),
                math_number_all: true,
                ..crate::rst::ReadConfig::from(&BuildConfig::default())
            }
        );
        assert_eq!(
            crate::env::math::MathConfig::from(&config),
            crate::env::math::MathConfig {
                numfig: false,
                numsep: "-".to_string(),
                eqref_format: Some("({number})".to_string()),
            }
        );
        for key in ["math_number_all", "math_numfig"] {
            let error = BuildConfig::default()
                .apply_override(key, "true")
                .unwrap_err()
                .to_string();
            assert_eq!(error, format!("'{key}' must be '0' or '1', got 'true'"));
        }
    }

    /// `check_primary_domain` (`config-inited`, 800, `config.py:854-858`):
    /// a `primary_domain` no domain is registered under warns, after the
    /// type checks; an unset or empty one does not (probed on Sphinx
    /// 9.1.0: `primary_domain = 'nope'` prints
    /// `WARNING: primary_domain 'nope' not found, ignored.`).
    #[test]
    fn an_unknown_primary_domain_warns_at_config_inited() {
        let warnings = |primary_domain: Option<&str>| {
            BuildConfig {
                primary_domain: primary_domain.map(str::to_string),
                ..BuildConfig::default()
            }
            .validate()
        };
        assert_eq!(
            warnings(Some("nope")),
            ["primary_domain 'nope' not found, ignored."]
        );
        assert_eq!(
            warnings(Some("None")),
            ["primary_domain 'None' not found, ignored."]
        );
        for domain in [
            "py",
            "std",
            "c",
            "cpp",
            "js",
            "rst",
            "math",
            "index",
            "citation",
            "changeset",
        ] {
            assert!(warnings(Some(domain)).is_empty(), "{domain}");
        }
        assert!(warnings(None).is_empty());
        assert!(warnings(Some("")).is_empty());

        let mut config = BuildConfig {
            primary_domain: Some("nope".to_string()),
            ..BuildConfig::default()
        };
        for (key, value) in [
            ("toc_object_entries_show_parents", "bogus"),
            ("maximum_signature_line_length", "5"),
        ] {
            assert_eq!(config.apply_override(key, value).unwrap(), None);
        }
        let warnings = config.validate();
        assert_eq!(warnings.len(), 3);
        assert_eq!(warnings[2], "primary_domain 'nope' not found, ignored.");
    }

    #[test]
    fn intersphinx_scalars_are_overridable_from_the_command_line() {
        let mut config = BuildConfig::default();
        assert!(config
            .apply_override("intersphinx_cache_limit", "-1")
            .unwrap()
            .is_none());
        assert_eq!(config.intersphinx_cache_limit, -1);

        assert!(config
            .apply_override("intersphinx_disabled_reftypes", "std:doc,std:label")
            .unwrap()
            .is_none());
        assert_eq!(
            config.intersphinx_disabled_reftypes,
            vec!["std:doc".to_string(), "std:label".to_string()]
        );

        assert!(config.apply_override("tls_verify", "0").unwrap().is_none());
        assert!(!config.tls_verify);

        // An unset `Option<f64>`: the slot carries no type information, so
        // the fractional form has to be guessed at.
        assert!(config
            .apply_override("intersphinx_timeout", "2.5")
            .unwrap()
            .is_none());
        assert_eq!(config.intersphinx_timeout, Some(2.5));
        assert!(config
            .apply_override("intersphinx_timeout", "5")
            .unwrap()
            .is_none());
        assert_eq!(config.intersphinx_timeout, Some(5.0));
    }

    /// `suppress_warnings` (default `[]`) and `show_warning_types` (default
    /// `True`), `config.py:262-263`. `-D` splits a list on commas, as
    /// Sphinx's `convert_overrides` does, and takes `0`/`1` for a bool.
    #[test]
    fn warning_stream_keys_default_like_sphinx_and_take_overrides() {
        let mut config = BuildConfig::default();
        assert!(config.suppress_warnings.is_empty());
        assert!(config.show_warning_types);

        assert!(config
            .apply_override("suppress_warnings", "toc.not_included,ref.*")
            .unwrap()
            .is_none());
        assert_eq!(config.suppress_warnings, ["toc.not_included", "ref.*"]);
        assert!(config
            .apply_override("show_warning_types", "0")
            .unwrap()
            .is_none());
        assert!(!config.show_warning_types);
    }

    /// `keep_warnings` (`config.py:261`: default `False`, type `bool` only).
    /// Its `-D` value is Sphinx's bool grammar: `convert_overrides` takes
    /// `'0'` and `'1'` and raises `ConfigError` for anything else
    /// (`config.py:366-374`), `true` included, with the message Sphinx
    /// prints. The override reaches `conf_values` like any other.
    #[test]
    fn keep_warnings_takes_sphinxs_bool_grammar() {
        let mut config = BuildConfig::default();
        assert!(!config.keep_warnings);

        assert!(config
            .apply_override("keep_warnings", "1")
            .unwrap()
            .is_none());
        assert!(config.keep_warnings);
        assert_eq!(
            config.conf_values.get("keep_warnings"),
            Some(&serde_json::Value::Bool(true))
        );
        assert!(config
            .apply_override("keep_warnings", "0")
            .unwrap()
            .is_none());
        assert!(!config.keep_warnings);

        for value in ["true", "True", "false", "yes", ""] {
            let error = config
                .apply_override("keep_warnings", value)
                .expect_err(value);
            assert_eq!(
                error.to_string(),
                format!("'keep_warnings' must be '0' or '1', got '{value}'")
            );
            assert!(!config.keep_warnings, "{value}: the setting is unchanged");
        }
    }

    /// The smart-quotes keys (`config.py:289-295`) default like Sphinx's,
    /// and take `-D` as Sphinx does: `smartquotes` only as `0` or `1`, any
    /// other value (`False` included) a fatal `ConfigError` with Sphinx's
    /// message; `smartquotes_action` as a string; `smartquotes_excludes`
    /// one key at a time, never as a whole dict, each value the string as
    /// given, never split on commas. With no `conf.py` dict, the first
    /// dotted override starts an empty one, so the default's other key is
    /// gone; a later override adds to that dict, which `conf_values` holds,
    /// as Sphinx's `raw_config` does.
    //
    // oracle (Sphinx 9.1.0, `-b html` builds, wave 5a T16b fix round 1,
    //   scratch `t16bf/probe_excludes.out`): with `language = 'ja'` and no
    //   conf.py dict, `-D smartquotes_excludes.builders=man` educates
    //   (`「Hi」 – it’s`), `-D smartquotes_excludes.foo=x` too, with no
    //   warning, and `.languages=ja` with `.builders=man`, in either order,
    //   does not; `-D smartquotes_excludes=x` warns and is ignored.
    #[test]
    fn smartquotes_keys_take_sphinxs_override_grammar() {
        let mut config = BuildConfig::default();
        assert!(config.smartquotes);
        assert_eq!(config.smartquotes_action, "qDe");
        let names = |values: &[&str]| {
            ExcludedNames::Names(values.iter().map(|value| value.to_string()).collect())
        };
        let text = |value: &str| ExcludedNames::Text(value.to_string());
        assert_eq!(
            config.smartquotes_excludes,
            SmartquotesExcludes {
                languages: names(&["ja", "zh_CN", "zh_TW"]),
                builders: names(&["man", "text"]),
                not_a_dict: None,
            }
        );

        assert!(config.apply_override("smartquotes", "0").unwrap().is_none());
        assert!(!config.smartquotes);
        assert_eq!(
            config.conf_values.get("smartquotes"),
            Some(&serde_json::Value::Bool(false))
        );
        assert!(config.apply_override("smartquotes", "1").unwrap().is_none());
        assert!(config.smartquotes);
        for value in ["False", "false", "true", "no", ""] {
            let error = config
                .apply_override("smartquotes", value)
                .expect_err(value);
            assert_eq!(
                error.to_string(),
                format!("'smartquotes' must be '0' or '1', got '{value}'")
            );
            assert!(config.smartquotes, "{value}: the setting is unchanged");
        }

        assert!(config
            .apply_override("smartquotes_action", "qBe")
            .unwrap()
            .is_none());
        assert_eq!(config.smartquotes_action, "qBe");

        // No conf.py dict: the override starts `{}`.
        assert!(config
            .apply_override("smartquotes_excludes.builders", "html,dummy")
            .unwrap()
            .is_none());
        assert_eq!(
            config.smartquotes_excludes,
            SmartquotesExcludes {
                languages: ExcludedNames::default(),
                builders: text("html,dummy"),
                not_a_dict: None,
            }
        );
        assert_eq!(
            config.conf_values.get("smartquotes_excludes"),
            Some(&serde_json::json!({"builders": "html,dummy"}))
        );
        // The dict it made takes the next one.
        assert!(config
            .apply_override("smartquotes_excludes.languages", "en_GB")
            .unwrap()
            .is_none());
        assert_eq!(
            config.smartquotes_excludes,
            SmartquotesExcludes {
                languages: text("en_GB"),
                builders: text("html,dummy"),
                not_a_dict: None,
            }
        );
        assert_eq!(
            config.conf_values.get("smartquotes_excludes"),
            Some(&serde_json::json!({"builders": "html,dummy", "languages": "en_GB"}))
        );
        let ignored = config
            .apply_override("smartquotes_excludes", "html")
            .unwrap();
        assert_eq!(
            ignored.as_deref(),
            Some(
                "cannot override dictionary config setting 'smartquotes_excludes', ignoring \
                 (use 'smartquotes_excludes.key=value' to set individual elements)"
            ),
            "a whole dict is not overridden"
        );
        assert_eq!(config.smartquotes_excludes.builders, text("html,dummy"));

        // A key the transform never reads makes the dict all the same, and
        // is no unknown key.
        let mut config = BuildConfig::default();
        assert!(config
            .apply_override("smartquotes_excludes.foo", "x")
            .unwrap()
            .is_none());
        assert_eq!(config.smartquotes_excludes, SmartquotesExcludes::empty());
        assert_eq!(
            config.conf_values.get("smartquotes_excludes"),
            Some(&serde_json::json!({"foo": "x"}))
        );
    }

    /// `trim_doctest_flags` (`config.py:267`: default `True`, type `bool`
    /// only) takes the same bool grammar on `-D` as `keep_warnings`, and
    /// its override reaches `conf_values`.
    #[test]
    fn trim_doctest_flags_takes_sphinxs_bool_grammar() {
        let mut config = BuildConfig::default();
        assert!(config.trim_doctest_flags);

        assert!(config
            .apply_override("trim_doctest_flags", "0")
            .unwrap()
            .is_none());
        assert!(!config.trim_doctest_flags);
        assert_eq!(
            config.conf_values.get("trim_doctest_flags"),
            Some(&serde_json::Value::Bool(false))
        );
        assert!(config
            .apply_override("trim_doctest_flags", "1")
            .unwrap()
            .is_none());
        assert!(config.trim_doctest_flags);

        for value in ["false", "False", "true", "no", ""] {
            let error = config
                .apply_override("trim_doctest_flags", value)
                .expect_err(value);
            assert_eq!(
                error.to_string(),
                format!("'trim_doctest_flags' must be '0' or '1', got '{value}'")
            );
            assert!(
                config.trim_doctest_flags,
                "{value}: the setting is unchanged"
            );
        }
    }

    /// `today` (`config.py:227`, default `''`) and `today_fmt` (`:229`,
    /// default `None`) are strings, which a `-D` override sets verbatim
    /// (`convert_overrides`: a `str` or `None` default returns the value,
    /// `config.py:393-394`), a number-looking one included. The override
    /// reaches `conf_values` like any other.
    #[test]
    fn today_and_today_fmt_take_string_overrides() {
        let mut config = BuildConfig::default();
        assert_eq!(
            (config.today.as_str(), config.today_fmt.as_deref()),
            ("", None)
        );
        for (key, value) in [
            ("today", "April 1, 2026"),
            ("today", "2026"),
            ("today_fmt", "%B %-d, %Y"),
            ("today_fmt", "2026"),
        ] {
            assert!(
                config.apply_override(key, value).unwrap().is_none(),
                "{key}={value}"
            );
            let set = match key {
                "today" => Some(config.today.as_str()),
                _ => config.today_fmt.as_deref(),
            };
            assert_eq!(set, Some(value), "{key}={value}");
            assert_eq!(
                config.conf_values.get(key),
                Some(&serde_json::Value::String(value.to_string())),
                "{key}={value}"
            );
        }
    }

    #[test]
    fn numfig_defaults_match_sphinx() {
        let config = BuildConfig::default();
        assert!(!config.numfig);
        assert_eq!(config.numfig_secnum_depth, 1);
        assert_eq!(config.numfig_format["section"], "Section %s");
        assert_eq!(config.numfig_format["figure"], "Fig. %s");
        assert_eq!(config.numfig_format["table"], "Table %s");
        assert_eq!(config.numfig_format["code-block"], "Listing %s");
    }

    /// Probe D of the task-2 brief dumped `app.config` for all eleven keys
    /// under sphinx 9.1.0; these are those values.
    #[test]
    fn object_signature_and_py_domain_defaults_match_sphinx() {
        let config = BuildConfig::default();
        assert_eq!(config.maximum_signature_line_length, None);
        assert_eq!(config.python_maximum_signature_line_length, None);
        assert!(config.python_trailing_comma_in_multi_line_signatures);
        assert!(!config.python_display_short_literal_types);
        assert!(!config.python_use_unqualified_type_names);
        assert!(config.toc_object_entries);
        assert_eq!(config.toc_object_entries_show_parents, "domain");
        assert!(config.add_function_parentheses);
        assert!(config.add_module_names);
        assert!(!config.strip_signature_backslash);
        assert!(config.modindex_common_prefix.is_empty());
    }

    /// Sphinx's `convert_overrides` has no `int` branch for a key whose
    /// default is `None` (`config.py:354-399` ends in `isinstance(default,
    /// str) or default is None: return value`), so `-D` hands
    /// `check_confval_types` the raw STRING and it warns — for `20`, `0`,
    /// `abc` and `None` alike. Probed on the pinned toolchain (panel fix
    /// round B, [18]): the warning fires with no py directive in the
    /// project, `-W` exits 1, and with a `.. py:function::` present sphinx
    /// then crashes (`TypeError: '>' not supported between instances of
    /// 'int' and 'str'`, `_object.py:304`). This crate warns byte-exactly
    /// and leaves the key UNSET, the only value it can sanely carry.
    #[test]
    fn a_none_default_int_key_overridden_from_the_command_line_warns_like_sphinx() {
        for value in ["20", "0", "abc", "None"] {
            let mut config = BuildConfig {
                maximum_signature_line_length: Some(60),
                ..Default::default()
            };
            assert!(config
                .apply_override("maximum_signature_line_length", value)
                .unwrap()
                .is_none());
            assert_eq!(
                config.maximum_signature_line_length, None,
                "{value}: never coerced, never kept as the old number"
            );
            assert!(config
                .apply_override("python_maximum_signature_line_length", value)
                .unwrap()
                .is_none());
            assert_eq!(config.python_maximum_signature_line_length, None);
            assert_eq!(
                config.validate(),
                vec![
                    "The config value `maximum_signature_line_length' has type `str'; \
                     expected `NoneType' or `int'."
                        .to_string(),
                    "The config value `python_maximum_signature_line_length' has type `str'; \
                     expected `NoneType' or `int'."
                        .to_string(),
                ],
                "{value}"
            );
        }

        // `once=True`: a key overridden twice is reported once, and a
        // later ordinary override keeps the record through the round trip.
        let mut config = BuildConfig::default();
        config
            .apply_override("maximum_signature_line_length", "1")
            .unwrap();
        config
            .apply_override("maximum_signature_line_length", "2")
            .unwrap();
        config.apply_override("nitpicky", "1").unwrap();
        assert_eq!(config.validate().len(), 1);

        // Registration order: the ENUM key (`config.py:251`) is reported
        // before `maximum_signature_line_length` (`config.py:279`).
        let mut config = BuildConfig::default();
        config
            .apply_override("maximum_signature_line_length", "20")
            .unwrap();
        config
            .apply_override("toc_object_entries_show_parents", "bogus")
            .unwrap();
        let warnings = config.validate();
        assert!(warnings[0].contains("toc_object_entries_show_parents"));
        assert!(warnings[1].contains("maximum_signature_line_length"));
    }

    /// `source_encoding` (`config.py:244`): default `'utf-8-sig'`,
    /// overridable, a non-UTF-8 value earns sphinx's deprecation text
    /// (byte-exact, probed: `deprecate_source_encoding` at config-inited
    /// priority 790, i.e. BEFORE the type checks), and a codec this crate
    /// cannot decode earns this crate's own fallback notice on top.
    #[test]
    fn source_encoding_is_a_real_key_with_sphinxs_deprecation_warning() {
        let config = BuildConfig::default();
        assert_eq!(config.source_encoding, "utf-8-sig");
        assert!(config.validate().is_empty());

        let deprecation = "Support for source encodings other than UTF-8 is deprecated and \
                           will be removed in Sphinx 10. Please comment at \
                           https://github.com/sphinx-doc/sphinx/issues/13665 if this causes \
                           a problem.";
        for quiet in ["utf-8", "UTF-8", "utf8", "utf-8-sig", "UTF-8-SIG"] {
            let mut config = BuildConfig::default();
            assert!(config
                .apply_override("source_encoding", quiet)
                .unwrap()
                .is_none());
            assert_eq!(config.source_encoding, quiet);
            assert!(config.validate().is_empty(), "{quiet}");
        }

        let mut config = BuildConfig::default();
        config.apply_override("source_encoding", "latin-1").unwrap();
        assert_eq!(config.validate(), vec![deprecation.to_string()]);

        let mut config = BuildConfig::default();
        config.apply_override("source_encoding", "cp1252").unwrap();
        config
            .apply_override("maximum_signature_line_length", "20")
            .unwrap();
        let warnings = config.validate();
        assert_eq!(warnings.len(), 3, "{warnings:#?}");
        assert_eq!(warnings[0], deprecation);
        assert_eq!(
            warnings[1],
            "source_encoding 'cp1252' is not an encoding sphinx-ultra can decode (utf-8, \
             utf-8-sig, ascii, latin-1); included files will be read as 'utf-8-sig'"
        );
        assert!(warnings[2].starts_with("The config value `maximum_signature_line_length'"));
    }

    #[test]
    fn object_signature_family_is_overridable_from_the_command_line() {
        let mut config = BuildConfig::default();

        for key in [
            "python_trailing_comma_in_multi_line_signatures",
            "python_display_short_literal_types",
            "python_use_unqualified_type_names",
            "toc_object_entries",
            "add_function_parentheses",
            "add_module_names",
            "strip_signature_backslash",
        ] {
            assert!(config.apply_override(key, "0").unwrap().is_none(), "{key}");
            assert!(config.apply_override(key, "1").unwrap().is_none(), "{key}");
        }
        assert!(config.python_trailing_comma_in_multi_line_signatures);
        assert!(config.add_function_parentheses);
        assert!(config.strip_signature_backslash);

        assert!(config
            .apply_override("toc_object_entries_show_parents", "hide")
            .unwrap()
            .is_none());
        assert_eq!(config.toc_object_entries_show_parents, "hide");

        assert!(config
            .apply_override("modindex_common_prefix", "mypkg.,other.")
            .unwrap()
            .is_none());
        assert_eq!(
            config.modindex_common_prefix,
            vec!["mypkg.".to_string(), "other.".to_string()]
        );
    }

    /// `toc_object_entries_show_parents` is `ENUM('domain', 'all', 'hide')`
    /// (`config.py:251-253`), and sphinx's `check_confval_types` only
    /// **warns** about a value outside it — the build continues with the
    /// offending value untouched (probe E, recorded in the task-2 brief).
    /// So `validate` returns warnings and never fails.
    #[test]
    fn an_out_of_enum_toc_show_parents_warns_and_is_kept() {
        for accepted in ["domain", "all", "hide"] {
            let mut config = BuildConfig::default();
            config
                .apply_override("toc_object_entries_show_parents", accepted)
                .unwrap();
            assert!(
                config.validate().is_empty(),
                "{accepted} is one of the three ENUM values"
            );
        }

        let mut config = BuildConfig::default();
        config
            .apply_override("toc_object_entries_show_parents", "bogus")
            .unwrap();
        let warnings = config.validate();
        assert_eq!(
            warnings,
            vec![
                "The config value `toc_object_entries_show_parents` has to be a one of \
                 frozenset({'domain', 'all', 'hide'}), but `bogus` is given."
                    .to_string()
            ]
        );
        assert_eq!(
            config.toc_object_entries_show_parents, "bogus",
            "sphinx keeps the rejected value rather than resetting it"
        );

        // The comparison is case-sensitive, exactly like a python set test.
        let mut config = BuildConfig::default();
        config
            .apply_override("toc_object_entries_show_parents", "Domain")
            .unwrap();
        assert_eq!(config.validate().len(), 1);
    }

    /// `check_confval_types` reports in registration order:
    /// `exclude_patterns` and `include_patterns` (`config.py:245-246`),
    /// then the enum `toc_object_entries_show_parents` (`:251`), then
    /// `templates_path` (`:259`). Sphinx 9.1.0's stream, probed (scratch
    /// tfinal/fix1/item14/enum_after_patterns.out; the frozenset's order
    /// is hash order there).
    #[test]
    fn the_enum_warning_stands_after_the_pattern_type_warnings() {
        let config = configured(
            "templates_path = ()\ntoc_object_entries_show_parents = 'bogus'\n\
             include_patterns = ()\nexclude_patterns = ()\n",
        );
        assert_eq!(
            config.validate_confval_types(),
            [
                "The config value `exclude_patterns' has type `tuple'; expected `str'.",
                "The config value `include_patterns' has type `tuple'; expected `str'.",
                "The config value `toc_object_entries_show_parents` has to be a one of \
                 frozenset({'domain', 'all', 'hide'}), but `bogus` is given.",
                "The config value `templates_path' has type `tuple'; expected `list'.",
            ]
        );
    }

    /// A number in a configuration message reads as Python prints it:
    /// `1e-07`, not serde_json's `1e-7` (Sphinx 9.1.0: `Got `1e-07' instead`,
    /// scratch tfinal/fix1/item14/suffix_1e07.out).
    #[test]
    fn a_python_literal_number_reads_as_python_prints_it() {
        assert_eq!(python_literal(&serde_json::json!(1e-07)), "1e-07");
        assert_eq!(python_literal(&serde_json::json!([5, 1.5])), "[5, 1.5]");
    }

    #[test]
    fn numfig_family_is_overridable_from_the_command_line() {
        let mut config = BuildConfig::default();

        // sphinx-build spells booleans as 0/1, and nothing else.
        assert!(config.apply_override("numfig", "1").unwrap().is_none());
        assert!(config.numfig);
        assert!(config.apply_override("numfig", "0").unwrap().is_none());
        assert!(!config.numfig);
        assert!(config.apply_override("numfig", "true").is_err());
        assert!(config.apply_override("numfig", "yes").is_err());
        assert!(!config.numfig);

        assert!(config
            .apply_override("numfig_secnum_depth", "2")
            .unwrap()
            .is_none());
        assert_eq!(config.numfig_secnum_depth, 2);

        // A dict setting is overridden key by key, which leaves the other
        // defaults in place.
        assert!(config
            .apply_override("numfig_format.figure", "Figure %s")
            .unwrap()
            .is_none());
        assert_eq!(config.numfig_format["figure"], "Figure %s");
        assert_eq!(config.numfig_format["table"], "Table %s");
    }

    fn entries(source_suffix: &SourceSuffix) -> Vec<(&str, &str)> {
        source_suffix
            .0
            .iter()
            .map(|(suffix, filetype)| (suffix.as_str(), filetype.as_str()))
            .collect()
    }

    /// `convert_source_suffix` (`config.py:636-667`) over each shape a
    /// value takes: a string is one suffix, a list or a tuple one per
    /// distinct item, a dict its entries, a false file type reading as
    /// `'restructuredtext'` (`get_filetype`); anything else is its
    /// `ConfigError`. A list item Python cannot hash is `dict.fromkeys`'s
    /// `TypeError`, and one that is no string the `TypeError` discovery
    /// raises, whichever comes first in the list. Probed on Sphinx 9.1.0
    /// (`scratchpad/t17c/p1_suffix.py`: `str_txt`, `list_txt`, `tuple`,
    /// `dict_none`, `dict_empty_filetype`, `dict_false_filetype`,
    /// `dict_md`, `dict_int_filetype`, `int_value`, `empty_list`,
    /// `list_nonstr`; `scratchpad/t17c-fix1/p5_nonstr.py`: `int_item`,
    /// `int_item_first`, `none_item`, `float_item`, `bool_item`,
    /// `list_item`, `dict_item`).
    #[test]
    fn source_suffix_normalizes_like_convert_source_suffix() {
        use serde_json::json;
        let rst = RESTRUCTUREDTEXT;
        let read = |value| SourceSuffix::from_conf_value(&value).unwrap();
        assert_eq!(entries(&read(json!(".txt"))), [(".txt", rst)]);
        assert_eq!(
            entries(&read(json!([".rst", ".txt", ".rst"]))),
            [(".rst", rst), (".txt", rst)]
        );
        assert_eq!(
            entries(&read(
                json!({".rst": null, ".txt": "", ".rest": false, ".x": 0, ".md": "markdown", ".y": 1})
            )),
            [
                (".md", "markdown"),
                (".rest", rst),
                (".rst", rst),
                (".txt", rst),
                (".x", rst),
                (".y", "1"),
            ]
        );
        assert_eq!(entries(&read(json!([]))), []);
        assert_eq!(read(json!([])).first(), "");

        let error = |value| SourceSuffix::from_conf_value(&value).unwrap_err();
        for (value, shown, type_name) in [
            (json!(5), "5", "int"),
            (json!(1.5), "1.5", "float"),
            (json!(true), "True", "bool"),
            (json!(null), "None", "NoneType"),
        ] {
            assert_eq!(
                error(value),
                SourceSuffixError::Config(format!(
                    "The config value `source_suffix' expects a dictionary, a string, or a \
                     list of strings. Got `{shown}' instead (type <class '{type_name}'>)."
                ))
            );
        }
        for (value, type_name) in [
            (json!([".rst", 1]), "int"),
            (json!([1, ".rst"]), "int"),
            (json!([".rst", null]), "NoneType"),
            (json!([".rst", 1.5]), "float"),
            (json!([".rst", true, 1]), "bool"),
        ] {
            let error = error(value);
            assert_eq!(error, SourceSuffixError::NotAString(type_name.to_string()));
            assert_eq!(
                error.to_string(),
                format!("endswith first arg must be str or a tuple of str, not {type_name}")
            );
        }
        for (value, type_name) in [
            (json!([".rst", [".txt"]]), "list"),
            (json!([".rst", 1, {"a": 1}]), "dict"),
        ] {
            let error = error(value);
            assert_eq!(error, SourceSuffixError::Unhashable(type_name.to_string()));
            assert_eq!(error.to_string(), format!("unhashable type: '{type_name}'"));
        }
    }

    /// Where each `source_suffix` Sphinx cannot use stops the build: the
    /// `ConfigError` and an unhashable item's crash at `config-inited`, an
    /// item that is no string as discovery tests file names against it
    /// (decision 13), each named as Sphinx 9.1.0's report names it (probe
    /// `scratchpad/t17c-fix1/p5_nonstr.py`).
    #[test]
    fn a_source_suffix_sphinx_cannot_use_stops_where_sphinx_does() {
        let config = |error: SourceSuffixError| BuildConfig {
            source_suffix_error: Some(error),
            ..BuildConfig::default()
        };
        let reports = |config: &BuildConfig| {
            (
                config.check_source_suffix().err().map(|e| e.to_string()),
                config.source_suffix_config_crash().map(|c| c.to_string()),
                config.source_suffix_discovery_crash().map(|c| c.report()),
            )
        };
        assert_eq!(
            reports(&config(SourceSuffixError::Config("bad".to_string()))),
            (Some("bad".to_string()), None, None)
        );
        assert_eq!(
            reports(&config(SourceSuffixError::Unhashable("list".to_string()))),
            (
                None,
                Some(
                    "sphinx.errors.ExtensionError: Handler <function convert_source_suffix at \
                     0x...> for event 'config-inited' threw an exception (exception: \
                     unhashable type: 'list')"
                        .to_string()
                ),
                None
            )
        );
        assert_eq!(
            reports(&config(SourceSuffixError::NotAString("int".to_string()))),
            (
                None,
                None,
                Some(
                    "\n\n    TypeError: endswith first arg must be str or a tuple of str, not int\n\n\
                     Sphinx 9.1.0 crashes on this input; sphinx-ultra stops the build as it \
                     does.\n"
                        .to_string()
                )
            )
        );
        // `-D source_suffix` replaces the value, and with it what it fails.
        let mut overridden = config(SourceSuffixError::NotAString("int".to_string()));
        overridden.apply_override("source_suffix", ".rst").unwrap();
        assert_eq!(reports(&overridden), (None, None, None));
    }

    /// The order of the suffixes is data: the first is what `doc2path`
    /// appends, and a file's docname drops the first its name ends with
    /// (`Project.path2doc`, `SP/sphinx/project.py:94-112`), the name only:
    /// a suffix with no dot leaves the dot (`index.`), an empty one drops
    /// nothing, and a name that is all suffix is no document. Probed on
    /// Sphinx 9.1.0 (`scratchpad/t17c/p1_suffix.py`, `nodot`).
    #[test]
    fn source_suffix_order_decides_the_first_suffix_and_the_docname() {
        use serde_json::json;
        let read = |value| SourceSuffix::from_conf_value(&value).unwrap();
        let ordered =
            read(json!({".rst": null, ".txt": null})).in_order(&[".txt".into(), ".rst".into()]);
        assert_eq!(ordered.suffixes().collect::<Vec<_>>(), [".txt", ".rst"]);
        assert_eq!(ordered.first(), ".txt");

        assert_eq!(
            read(json!([".txt", ".rst.txt"])).docname("sub/page.rst.txt"),
            Some("sub/page.rst".to_string())
        );
        assert_eq!(
            read(json!([".rst.txt", ".txt"])).docname("sub/page.rst.txt"),
            Some("sub/page".to_string())
        );
        assert_eq!(
            read(json!(["rst"])).docname("index.rst"),
            Some("index.".to_string())
        );
        assert_eq!(
            SourceSuffix::from_override("").docname("a/b.c"),
            Some("a/b.c".to_string())
        );
        assert_eq!(SourceSuffix::default().docname("README.md"), None);
        assert_eq!(
            SourceSuffix::default().docname("sub/.rst"),
            Some("sub/".to_string())
        );
        assert_eq!(SourceSuffix::default().docname(".rst"), None);
    }

    /// `-D source_suffix=<text>` is the one suffix `<text>`, commas and
    /// all, as Sphinx's `convert_overrides` passes an `Any` option's text
    /// (`config.py:354-358`), whatever `conf.py` said: a value Sphinx could
    /// not read no longer stands, nor does a file type this crate cannot
    /// read, which is no error before discovery finds a document of it.
    /// Probed on Sphinx 9.1.0 (`scratchpad/t17c/p1_suffix.py`, `D_rst_txt`,
    /// `dict_md`, `dict_md_D`, `dict_md_no_md_files`).
    #[test]
    fn a_source_suffix_override_is_one_suffix_and_replaces_conf_py() {
        let mut config = BuildConfig {
            source_suffix_error: Some(SourceSuffixError::Config("unreadable".to_string())),
            ..BuildConfig::default()
        };
        assert_eq!(
            config.check_source_suffix().unwrap_err().to_string(),
            "unreadable"
        );
        assert!(config
            .apply_override("source_suffix", ".rst,.txt")
            .unwrap()
            .is_none());
        assert_eq!(
            entries(&config.source_suffix),
            [(".rst,.txt", RESTRUCTUREDTEXT)]
        );
        assert!(config.check_source_suffix().is_ok());
        assert_eq!(
            config.conf_values["source_suffix"],
            serde_json::json!(".rst,.txt")
        );

        let mut config = BuildConfig {
            source_suffix: SourceSuffix::from_conf_value(
                &serde_json::json!({".rst": "restructuredtext", ".md": "markdown"}),
            )
            .unwrap()
            .in_order(&[".rst".into(), ".md".into()]),
            ..BuildConfig::default()
        };
        assert!(config.check_source_suffix().is_ok());
        assert_eq!(
            config.source_suffix.filetype("/src/readme.md"),
            Some((".md", "markdown"))
        );
        assert_eq!(
            config.source_suffix.filetype("/src/index.rst"),
            Some((".rst", RESTRUCTUREDTEXT))
        );
        assert_eq!(config.source_suffix.filetype("/src/conf.py"), None);
        config.apply_override("source_suffix", ".rst").unwrap();
        assert_eq!(config.source_suffix.filetype("/src/readme.md"), None);
    }

    /// The suffixes keep their order wherever the configuration goes: an
    /// override of another key carries the whole configuration through
    /// JSON, whose objects keep their keys sorted, as the cache fingerprint
    /// does; a YAML configuration names them in the forms `conf.py` takes,
    /// in its own order. An unreadable `conf.py` value's error survives an
    /// override of another key.
    #[test]
    fn source_suffix_keeps_its_order_through_overrides_and_config_files() {
        let mut config = BuildConfig {
            source_suffix: SourceSuffix::from_conf_value(&serde_json::json!([".txt", ".rst"]))
                .unwrap(),
            source_suffix_error: Some(SourceSuffixError::NotAString("int".to_string())),
            ..BuildConfig::default()
        };
        assert!(config.apply_override("project", "P").unwrap().is_none());
        assert_eq!(
            config.source_suffix.suffixes().collect::<Vec<_>>(),
            [".txt", ".rst"]
        );
        assert_eq!(
            config.source_suffix_error,
            Some(SourceSuffixError::NotAString("int".to_string()))
        );
        assert_eq!(
            serde_json::to_value(&config.source_suffix).unwrap(),
            serde_json::json!([[".txt", "restructuredtext"], [".rst", "restructuredtext"]])
        );

        let temp_dir = TempDir::new().unwrap();
        let p = temp_dir.path().join("sphinx-ultra.yaml");
        for (yaml, expected) in [
            ("source_suffix: .txt\n", vec![(".txt", RESTRUCTUREDTEXT)]),
            (
                "source_suffix: ['.txt', '.rst']\n",
                vec![(".txt", RESTRUCTUREDTEXT), (".rst", RESTRUCTUREDTEXT)],
            ),
            (
                "source_suffix: {'.txt': null, '.md': markdown}\n",
                vec![(".txt", RESTRUCTUREDTEXT), (".md", "markdown")],
            ),
        ] {
            fs::write(&p, yaml).unwrap();
            let config = BuildConfig::from_file(&p).unwrap();
            assert_eq!(entries(&config.source_suffix), expected, "{yaml}");
        }
    }

    fn configured(conf: &str) -> BuildConfig {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("conf.py");
        fs::write(&path, conf).unwrap();
        BuildConfig::from_file(&path).unwrap()
    }

    /// `check_confval_types` over the HTML builder's and the C-like
    /// domains' values, from `conf.py`, from a `-D` over it and from a YAML
    /// file. Every record is Sphinx 9.1.0's (`S5b/t10c/types_b.after.out`),
    /// but for the order in which it prints a frozenset, which is hash
    /// order.
    #[test]
    fn html_values_of_another_type_warn_as_in_sphinx() {
        let mistyped = |key: &str, type_name: &str, expected: &str| {
            vec![format!(
                "The config value `{key}' has type `{type_name}'; expected {expected}."
            )]
        };
        let overridden = |conf: &str, key: &str, value: &str| {
            let mut config = configured(conf);
            assert_eq!(config.apply_override(key, value).unwrap(), None);
            config.validate_confval_types()
        };
        let nothing: Vec<String> = Vec::new();
        for (keys, expected, valid, others) in [
            (
                &[
                    "mathjax_config",
                    "mathjax2_config",
                    "mathjax3_config",
                    "mathjax4_config",
                ][..],
                "`NoneType' or `dict'",
                "{'a': 1}",
                &[("5", "int"), ("True", "bool")][..],
            ),
            (
                &[
                    "c_maximum_signature_line_length",
                    "cpp_maximum_signature_line_length",
                    "javascript_maximum_signature_line_length",
                ][..],
                "`NoneType' or `int'",
                "9223372036854775808",
                &[("True", "bool"), ("{'a': 1}", "dict")][..],
            ),
        ] {
            for key in keys {
                let read = |value: &str| {
                    configured(&format!("{key} = {value}\n")).validate_confval_types()
                };
                for (value, type_name) in others.iter().chain(&[
                    ("1.5", "float"),
                    ("'x'", "str"),
                    ("''", "str"),
                    ("b'x'", "bytes"),
                    ("[]", "list"),
                    ("('a',)", "tuple"),
                ]) {
                    let record = mistyped(key, type_name, expected);
                    assert_eq!(read(value), record, "{key} = {value}");
                }
                for value in ["None", valid] {
                    assert_eq!(read(value), nothing, "{key} = {value}");
                }
                let record = mistyped(key, "str", expected);
                for value in ["0", "x", ""] {
                    assert_eq!(overridden("", key, value), record, "-D {key}={value}");
                }
                let conf = format!("{key} = 1.5\n");
                assert_eq!(overridden(&conf, key, "x"), record, "{key}");
            }
        }
        let entry = |key: &str| overridden("", &format!("{key}.x"), "1");
        assert_eq!(entry("mathjax_config"), nothing);
        assert_eq!(
            entry("cpp_maximum_signature_line_length"),
            mistyped(
                "cpp_maximum_signature_line_length",
                "dict",
                "`NoneType' or `int'"
            )
        );

        // Its default is a `bool`, so an `int` passes.
        let key = "html_domain_indices";
        let expected = "`frozenset', `list', `set', or `tuple'";
        let read = |value: &str| configured(&format!("{key} = {value}\n")).validate_confval_types();
        for (value, type_name) in [
            ("'x'", "str"),
            ("None", "NoneType"),
            ("1.5", "float"),
            ("{'a': 1}", "dict"),
        ] {
            assert_eq!(read(value), mistyped(key, type_name, expected), "{value}");
        }
        for value in ["True", "0", "['a']", "('a',)", "[]"] {
            assert_eq!(read(value), nothing, "{value}");
        }
        assert_eq!(overridden("", key, "x"), mistyped(key, "str", expected));
        assert_eq!(overridden("", key, "0"), nothing);
        assert_eq!(overridden("html_domain_indices = 'x'\n", key, "1"), nothing);
        assert_eq!(entry(key), mistyped(key, "dict", expected));

        let key = "html_codeblock_linenos_style";
        let refused = |given: &str| {
            vec![format!(
                "The config value `{key}` has to be a one of frozenset({{'table', 'inline'}}), \
                 but `{given}` is given."
            )]
        };
        let read = |value: &str| configured(&format!("{key} = {value}\n")).validate_confval_types();
        for (value, given) in [
            ("'x'", "x"),
            ("''", ""),
            ("True", "True"),
            ("None", "None"),
            ("['a']", "['a']"),
            ("('a',)", "('a',)"),
            ("{'a': 1}", "{'a': 1}"),
            ("b'x'", "b'x'"),
            ("b'\\xffx'", "b'\\xffx'"),
        ] {
            assert_eq!(read(value), refused(given), "{value}");
        }
        for value in ["'table'", "'inline'", "[]", "('table',)"] {
            assert_eq!(read(value), nothing, "{value}");
        }
        assert_eq!(overridden("", key, "x"), refused("x"));
        assert_eq!(
            overridden("html_codeblock_linenos_style = 5\n", key, "table"),
            nothing
        );
        assert_eq!(entry(key), refused("{'x': '1'}"));

        // `mathjax2_config`'s default is `mathjax_config`: a value of its
        // type passes, and an `int` where it is a `bool`.
        for (first, second, records) in [
            ("5", "6", 1),
            ("'x'", "'y'", 1),
            ("True", "5", 1),
            ("5", "True", 2),
            ("5", "'x'", 2),
        ] {
            let conf = format!("mathjax_config = {first}\nmathjax2_config = {second}\n");
            let warnings = configured(&conf).validate_confval_types();
            assert_eq!(warnings.len(), records, "{conf}: {warnings:?}");
        }

        // Sphinx's order of registration, whatever the file's.
        let config = configured(
            "python_maximum_signature_line_length = 'x'\n\
             javascript_maximum_signature_line_length = 'x'\n\
             cpp_maximum_signature_line_length = 'x'\nc_maximum_signature_line_length = 'x'\n\
             mathjax4_config = 'x'\nmathjax3_config = 'x'\nmathjax2_config = 5\n\
             mathjax_config = 'x'\nhtml_codeblock_linenos_style = 'x'\n\
             html_domain_indices = 'x'\nsmartquotes = 'x'\n",
        );
        let order: Vec<String> = config
            .validate_confval_types()
            .iter()
            .map(|warning| warning.split(['`', '\'']).nth(1).unwrap().to_string())
            .collect();
        assert_eq!(
            order,
            [
                "smartquotes",
                "html_domain_indices",
                "html_codeblock_linenos_style",
                "mathjax_config",
                "mathjax2_config",
                "mathjax3_config",
                "mathjax4_config",
                "c_maximum_signature_line_length",
                "cpp_maximum_signature_line_length",
                "javascript_maximum_signature_line_length",
                "python_maximum_signature_line_length",
            ]
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sphinx-ultra.yaml");
        std::fs::write(&path, "mathjax_config: 5\nhtml_domain_indices: x\n").unwrap();
        let config = BuildConfig::from_file(&path).unwrap();
        assert_eq!(config.validate_confval_types().len(), 2);
    }

    /// Sphinx 9.1.0's behaviour: `S5b/t10c/pins_a.after.out`. The record is
    /// about what `conf.py` assigned, the crash about the value in effect.
    #[test]
    fn a_language_that_is_no_string_warns_or_crashes() {
        let crash = |config: &BuildConfig| config.language_crash().map(|crash| crash.to_string());
        let joined = |type_name: &str| {
            Some(format!(
                "TypeError: unsupported operand type(s) for /: '_StrPath' and '{type_name}'"
            ))
        };
        let mut config = configured("language = None\n");
        assert!(config.language_none_record().is_some());
        assert_eq!(crash(&config), None);
        config.apply_override("language", "de").unwrap();
        assert!(config.language_none_record().is_some());
        for conf in ["", "language = 'en'\n", "language = 5\n"] {
            assert_eq!(configured(conf).language_none_record(), None, "{conf}");
        }

        for (conf, expected) in [
            ("language = 5\n", joined("int")),
            ("language = {'a': 1}\n", joined("dict")),
            ("language = 5\nlocale_dirs = 'x'\n", joined("int")),
            ("language = 5\nlocale_dirs = ['x']\n", joined("int")),
            ("language = 5\nlocale_dirs = []\n", None),
            ("language = 0\n", None),
            ("language = 'de'\n", None),
        ] {
            assert_eq!(crash(&configured(conf)), expected, "{conf}");
        }
        // What the join does not reach crashes the type check, after the
        // record.
        for (conf, type_name) in [
            ("language = 5\nlocale_dirs = []\n", "int"),
            ("language = 0\n", "int"),
            ("language = ()\n", "tuple"),
        ] {
            let check = configured(conf).check_confval_types();
            let record =
                format!("The config value `language' has type `{type_name}'; expected `str'.");
            let cause = format!("'{type_name}' object has no attribute 'startswith'");
            assert_eq!(check.records, [record], "{conf}");
            assert_eq!(check.crash, Some(type_check_crash(&cause)), "{conf}");
        }
        let mut config = configured("language = 5\n");
        config.apply_override("language", "en").unwrap();
        assert_eq!(crash(&config), None);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sphinx-ultra.yaml");
        std::fs::write(&path, "language: null\n").unwrap();
        let config = BuildConfig::from_file(&path).unwrap();
        assert!(config.language_none_record().is_some());
    }

    /// A `project`, `version` or `release` that is no `str` is reported,
    /// then crashes Sphinx 9.1.0: `S5b/t10c/names_b.before.out` and
    /// `S5b/t10c/fix1/names_two.after.out`; a `bytes`,
    /// `S5b/plan5b2/probes/p01_confval_types.out`, C6 to C6c.
    #[test]
    fn a_name_that_is_no_string_warns_and_crashes() {
        let crash = |config: &BuildConfig| {
            let crash = config
                .project_type_crash()
                .or_else(|| config.release_or_version_type_crash());
            crash.map(|crash| crash.to_string())
        };
        let record = |key: &str, type_name: &str| {
            format!("The config value `{key}' has type `{type_name}'; expected `str'.")
        };
        let report = |key: &str, type_name: &str| {
            let cause = match type_name {
                "bytes" => "cannot use a string pattern on a bytes-like object".to_string(),
                _ => format!("expected string or bytes-like object, got '{type_name}'"),
            };
            Some(match key {
                "project" => format!(
                    "sphinx.errors.ExtensionError: Handler <function check_confval_types at \
                     0x...> for event 'config-inited' threw an exception (exception: {cause})"
                ),
                _ => format!("TypeError: {cause}"),
            })
        };
        for key in ["project", "version", "release"] {
            for (value, type_name) in [
                ("1.0", "float"),
                ("1e16", "float"),
                ("2", "int"),
                ("0", "int"),
                ("9223372036854775808", "int"),
                ("True", "bool"),
                ("False", "bool"),
                ("None", "NoneType"),
                ("['a', 1]", "list"),
                ("[]", "list"),
                ("('a',)", "tuple"),
                ("{'a': 1}", "dict"),
            ] {
                let mut config = configured(&format!("{key} = {value}\n"));
                let warnings = config.validate_confval_types();
                assert_eq!(warnings, [record(key, type_name)], "{key} = {value}");
                assert_eq!(crash(&config), report(key, type_name), "{key} = {value}");
                // The text of a `-D` replaces it.
                assert_eq!(config.apply_override(key, "1.0").unwrap(), None);
                assert_eq!(config.validate_confval_types(), [""; 0], "{key} = {value}");
                assert_eq!(crash(&config), None, "{key} = {value}");
            }
            let config = configured(&format!("{key} = b'x'\n"));
            assert_eq!(config.validate_confval_types(), [record(key, "bytes")]);
            assert_eq!(crash(&config), report(key, "bytes"));
            for value in ["'1.0'", "''", "str(5)"] {
                let config = configured(&format!("{key} = {value}\n"));
                assert_eq!(config.validate_confval_types(), [""; 0], "{key} = {value}");
                assert_eq!(crash(&config), None, "{key} = {value}");
            }
            let mut config = configured("");
            config.apply_override(&format!("{key}.x"), "1").unwrap();
            assert_eq!(config.validate_confval_types(), [record(key, "dict")]);
            assert_eq!(crash(&config), report(key, "dict"));
        }

        // Sphinx meets `project`'s crash first, then `release`'s; it reports
        // the types in its own order.
        let config = configured("release = 1\nversion = 1.5\n");
        let (version, release) = (record("version", "float"), record("release", "int"));
        assert_eq!(config.validate_confval_types(), [version, release]);
        assert_eq!(crash(&config), report("release", "int"));
        let config = configured("release = 1\nversion = 1\nproject = []\n");
        assert_eq!(config.validate_confval_types().len(), 3);
        assert_eq!(crash(&config), report("project", "list"));

        // What a later or a conditional statement may have bound is not
        // known: the value this crate holds is no reason to stop a build
        // Sphinx finishes (`S5b/t10c/fix1/uncertain.after.out`).
        for rest in [
            "release = str(release)\n",
            "with open('v') as f:\n    release = f.read()\n",
            "for release in ['1']:\n    pass\n",
            "a = release = '1'\n",
            "release, a = '1', '2'\n",
            "from os import sep as release\n",
            "from os import *\n",
            "globals()['release'] = '1'\n",
            "exec(\"release = '1'\")\n",
            "def f():\n    global release\n    release = str(1)\nf()\n",
            "del release\n",
            "try:\n    from os import sep as release\nexcept ImportError:\n    release = None\n",
        ] {
            let config = configured(&format!("release = None\n{rest}"));
            assert_eq!(config.validate_confval_types(), [""; 0], "{rest}");
            assert_eq!(crash(&config), None, "{rest}");
        }
        let conf = "def f():\n    global release\n    release = str(1)\nrelease = None\nf()\n";
        assert_eq!(crash(&configured(conf)), None);
        for conf in [
            "import os\nexec('')\nrelease = str(1)\nrelease = 5\nversion = release\n",
            "release = 5\nhtml_title = f'{release}'\ndef f():\n    release = '1'\n",
        ] {
            let config = configured(conf);
            assert_eq!(crash(&config), report("release", "int"), "{conf}");
        }

        // A chained assignment gives each name the number.
        let config = configured("a = b = version = 1.0\n");
        assert_eq!(
            config.validate_confval_types(),
            [record("version", "float")]
        );
        assert_eq!(crash(&config), report("version", "float"));
        let config = configured("release = version = 1.0\n");
        let both = [record("version", "float"), record("release", "float")];
        assert_eq!(config.validate_confval_types(), both);
        assert_eq!(crash(&config), report("release", "float"));

        // `project`'s ends the check where the EPUB builder's values start.
        let conf = "smartquotes = 'x'\nhtml_domain_indices = 'x'\nprimary_domain = 'nosuch'\n";
        let config = configured(&format!("project = 5\n{conf}"));
        let smartquotes = "The config value `smartquotes' has type `str'; expected `bool'.";
        assert_eq!(
            config.validate_confval_types(),
            [record("project", "int").as_str(), smartquotes]
        );
        let config = configured(&format!("release = 5\n{conf}"));
        assert_eq!(config.validate_confval_types().len(), 4);

        // A YAML or JSON file's typed reader takes a number as its text, or
        // refuses it.
        let dir = TempDir::new().unwrap();
        let read = |name: &str, content: &str| {
            let path = dir.path().join(name);
            fs::write(&path, content).unwrap();
            BuildConfig::from_file(&path)
        };
        let config = read("a.yaml", "project: 5\nversion: 1.10\nrelease: true\n").unwrap();
        assert_eq!(config.version.as_deref(), Some("1.10"));
        assert_eq!(config.conf_values["version"], "1.10");
        assert_eq!(config.validate_confval_types(), [""; 0]);
        assert_eq!(crash(&config), None);
        assert!(read("c.json", "{\"version\": 1.1}").is_err());
        assert!(read("c.yaml", "version: [1]\n").is_err());
    }

    /// A null `project`, `version` or `release` in a YAML or JSON
    /// configuration file is an unset one: the file reads as it does
    /// without the key. The quoted word is a text.
    #[test]
    fn a_null_name_in_a_configuration_file_is_unset() {
        let dir = TempDir::new().unwrap();
        let read = |name: &str, content: &str| {
            let path = dir.path().join(name);
            fs::write(&path, content).unwrap();
            BuildConfig::from_file(&path).unwrap_or_else(|e| panic!("{content}: {e}"))
        };
        let yaml = read("a.yaml", "html_title: T\n");
        let json = read("a.json", r#"{"html_title": "T"}"#);
        for key in ["project", "version", "release"] {
            for (name, content, absent) in [
                ("b.yaml", format!("html_title: T\n{key}:\n"), &yaml),
                ("b.yaml", format!("html_title: T\n{key}: null\n"), &yaml),
                ("b.yaml", format!("html_title: T\n{key}: Null\n"), &yaml),
                ("b.yaml", format!("html_title: T\n{key}: NULL\n"), &yaml),
                ("b.yaml", format!("html_title: T\n{key}: ~\n"), &yaml),
                (
                    "b.json",
                    format!(r#"{{"html_title": "T", "{key}": null}}"#),
                    &json,
                ),
            ] {
                let config = read(name, &content);
                assert_eq!(&config, absent, "{content}");
                assert_eq!(config.validate_confval_types(), [""; 0], "{content}");
                assert!(config.project_type_crash().is_none(), "{content}");
                assert!(
                    config.release_or_version_type_crash().is_none(),
                    "{content}"
                );
            }
            for (name, content) in [
                ("c.yaml", format!("{key}: 'null'\n")),
                ("c.json", format!(r#"{{"{key}": "null"}}"#)),
            ] {
                let config = read(name, &content);
                assert_eq!(config.conf_values[key], "null", "{content}");
            }
        }
    }

    /// So is a null of any other value: the maps hold nothing for it, and the
    /// HTML view and the hash read Sphinx's default. Only `language: null`
    /// stays, for its record
    /// (`a_language_that_is_no_string_warns_or_crashes`).
    #[test]
    fn a_null_in_a_configuration_file_is_unset_for_every_key() {
        let dir = TempDir::new().unwrap();
        let read = |name: &str, content: &str| {
            let path = dir.path().join(name);
            fs::write(&path, content).unwrap();
            BuildConfig::from_file(&path).unwrap_or_else(|e| panic!("{content}: {e}"))
        };
        let hash = |config: &BuildConfig| {
            crate::builder::sphinx_build_info_contents(config, &config.tags).unwrap()
        };
        let default = BuildConfig::default();
        for (key, in_json) in [
            ("copyright", true),
            ("project_copyright", true),
            ("html_title", true),
            ("html_baseurl", true),
            ("html_static_path", false),
            ("html_domain_indices", true),
            ("html_sidebars", true),
            ("html_theme_options", true),
            ("html_context", false),
            ("html_use_index", true),
            ("html_copy_source", true),
            ("html_permalinks", true),
            ("mathjax3_config", true),
            ("html4_writer", true),
            ("master_doc", true),
        ] {
            let mut files = vec![("a.yaml", format!("{key}:\n"))];
            // The typed reader refuses a JSON null for these two.
            if in_json {
                files.push(("a.json", format!("{{\"{key}\": null}}")));
            }
            for (name, content) in files {
                let mut config = read(name, &content);
                assert!(config.conf_values.is_empty(), "{content}");
                assert!(config.conf_literals.is_empty(), "{content}");
                assert_eq!(hash(&config), hash(&default), "{content}");
                let view =
                    |config| format!("{:?}", html_config::HtmlConfig::new(config, dir.path()));
                assert_eq!(view(&config), view(&default), "{content}");
                config.define_html_context("a", "1");
                assert_in_step(&config);
                let inited = config.html_config_inited(dir.path(), &dir.path().join("out"));
                assert_eq!(inited.records, [""; 0], "{content}");
                assert!(
                    inited.error.is_none() && inited.crash.is_none(),
                    "{content}"
                );
                assert_eq!(config.validate_confval_types(), [""; 0], "{content}");
            }
        }
        let config = read("a.yaml", "language:\n");
        assert_eq!(config.conf_values["language"], serde_json::Value::Null);
    }

    /// A number or a bool a configuration file gives a value whose default
    /// is a `str` is its text, whether a typed field holds the value or not.
    #[test]
    fn a_scalar_in_a_configuration_file_is_text_where_the_default_is_a_str() {
        use serde_json::json;
        use test_literals::s;
        let dir = TempDir::new().unwrap();
        let read = |name: &str, content: &str| {
            let path = dir.path().join(name);
            fs::write(&path, content).unwrap();
            BuildConfig::from_file(&path).unwrap_or_else(|e| panic!("{content}: {e}"))
        };
        for (scalar, text) in [("2024", "2024"), ("1.10", "1.10"), ("true", "true")] {
            // A list between them, which has no text.
            let mut config = read(
                "a.yaml",
                &format!(
                    "project_copyright: {scalar}\nhtml_sidebars: {{'**': [a.html]}}\n\
                     html_title: {scalar}\nhtml_theme_path: [x]\nhtml_baseurl: {scalar}\n"
                ),
            );
            for key in ["project_copyright", "html_title", "html_baseurl"] {
                assert_eq!(config.conf_values[key], text, "{key}: {scalar}");
            }
            assert_eq!(config.conf_literals["copyright"], s(text));
            let inited = config.html_config_inited(dir.path(), &dir.path().join("out"));
            assert!(inited.crash.is_none(), "{scalar}");
            assert_eq!(config.validate_confval_types(), [""; 0], "{scalar}");
        }
        let config = read(
            "a.yaml",
            "project_copyright: ['2024', 5]\nhtml_baseurl: 5\n",
        );
        assert_eq!(config.conf_values["project_copyright"], json!(["2024", 5]));
        assert_eq!(config.conf_values["html_baseurl"], "5");
        let config = read(
            "a.json",
            r#"{"project_copyright": 2024, "html_baseurl": true}"#,
        );
        assert_eq!(config.conf_values["project_copyright"], "2024");
        assert_eq!(config.conf_values["html_baseurl"], "true");
        // Another default, or a typed field that is a bool, keeps the type.
        let config = read(
            "a.yaml",
            "html_permalinks: false\nhtml_use_opensearch: false\nnumfig_secnum_depth: 2\n",
        );
        assert_eq!(config.conf_values["html_permalinks"], false);
        assert_eq!(config.conf_values["html_use_opensearch"], false);
        assert_eq!(config.conf_values["numfig_secnum_depth"], 2);
    }

    /// An `-A` over an `html_context` that is no dict, which Sphinx crashes
    /// on ([`BuildConfig::override_crash`]), changes nothing.
    #[test]
    fn a_define_over_no_dict_is_stored_nowhere() {
        for value in ["[1]", "None", "'x'", "(1,)"] {
            let mut config = configured(&format!("html_context = {value}\n"));
            let before = config.clone();
            config.define_html_context("a", "1");
            assert_eq!(config, before, "{value}");
        }
    }

    /// [`BuildConfig::save_to_file`] writes what is unset as null; the file
    /// it makes of the default configuration configures a build.
    #[test]
    fn a_saved_default_configuration_reads_back_without_a_crash() {
        let dir = TempDir::new().unwrap();
        let default = BuildConfig::default();
        for name in ["saved.yaml", "saved.yml", "saved.json"] {
            let path = dir.path().join(name);
            default.save_to_file(&path).unwrap();
            let mut config = BuildConfig::from_file(&path).unwrap();
            for key in ["version", "release"] {
                assert!(!config.conf_values.contains_key(key), "{name}: {key}");
            }
            assert_eq!(config.project, default.project, "{name}");
            assert!(config.language_crash().is_none(), "{name}");
            let inited = config.html_config_inited(dir.path(), &dir.path().join("out"));
            assert!(inited.error.is_none(), "{name}: {:?}", inited.error);
            assert!(inited.crash.is_none(), "{name}");
            config.correct_copyright_year();
            assert_eq!(config.validate_confval_types(), [""; 0], "{name}");
            assert!(config.project_type_crash().is_none(), "{name}");
            config.init_intersphinx_mapping().unwrap();
            assert!(config.release_or_version_type_crash().is_none(), "{name}");
        }
    }

    /// `conf_literals` follows every kind of command-line override as
    /// `conf_values` does: the value a `-D` replaces, the entry a dotted
    /// `-D` or an `-A` adds, in the place Python's dict gives it.
    #[test]
    fn overrides_keep_the_ordered_literals_in_step() {
        use super::test_literals::{big, d, i, l, s, t};
        use Call::{A, D};
        enum Call {
            /// `-D key=value`.
            D(&'static str, &'static str),
            /// `-A name=value`.
            A(&'static str, &'static str),
        }
        let digits = "18446744073709551615";
        for (conf, calls, key, expected) in [
            (
                "html_theme_options = {'b': 1, 'a': 2}\n",
                &[
                    D("html_theme_options.page_width", "1200px"),
                    D("html_theme_options.b", "9"),
                ][..],
                "html_theme_options",
                d([("b", s("9")), ("a", i(2)), ("page_width", s("1200px"))]),
            ),
            (
                "",
                &[D("html_context.flag", "1")],
                "html_context",
                d([("flag", s("1"))]),
            ),
            (
                "",
                &[D("mathjax3_config.tex", "1")],
                "mathjax3_config",
                d([("tex", s("1"))]),
            ),
            (
                "copyright = ('x', 'y')\n",
                &[D("copyright", "2024, Z")],
                "copyright",
                s("2024, Z"),
            ),
            (
                "html_css_files = [('a.css', {'media': 'print'})]\n",
                &[D("html_css_files", "a.css,b.css")],
                "html_css_files",
                l([s("a.css"), s("b.css")]),
            ),
            (
                "html_context = {'s': 1, 't': 2}\n",
                &[A("s", "x y"), A("n", "007")],
                "html_context",
                d([("s", s("x y")), ("t", i(2)), ("n", i(7))]),
            ),
            (
                "",
                &[A("big", digits)],
                "html_context",
                d([("big", big(digits))]),
            ),
            (
                "html_context = {'t': (1,)}\n",
                &[A("big", digits), D("html_context.big", digits)],
                "html_context",
                d([("t", t([i(1)])), ("big", s(digits))]),
            ),
            // A dict with a `bytes` has no literal until an entry is added.
            (
                "html_context = {'a': b'x'}\n",
                &[A("n", "1")],
                "html_context",
                d([("a", s("x")), ("n", i(1))]),
            ),
            // An entry filed beneath a whole override touches neither map.
            (
                "copyright = {'a': 1}\n",
                &[D("copyright", "Z"), D("copyright.b", "1")],
                "copyright",
                s("Z"),
            ),
            // `project_copyright` wins over `copyright`, an override of it
            // included.
            (
                "project_copyright = ('p',)\n",
                &[D("copyright", "Z")],
                "copyright",
                t([s("p")]),
            ),
            (
                "project_copyright = ('p',)\n",
                &[D("copyright.b", "1")],
                "copyright",
                t([s("p")]),
            ),
            (
                "copyright = {'a': 1}\n",
                &[D("project_copyright.b", "1")],
                "copyright",
                d([("b", s("1"))]),
            ),
        ] {
            let mut config = configured(conf);
            for call in calls {
                match call {
                    D(key, value) => assert_eq!(config.apply_override(key, value).unwrap(), None),
                    A(name, value) => config.define_html_context(name, value),
                }
            }
            assert_eq!(config.conf_literals[key], expected, "{conf}");
            assert_in_step(&config);

            // The field is part of the serialized configuration, which the
            // round trip of a whole `-D` goes through.
            let json = serde_json::to_value(&config).unwrap();
            let read: BuildConfig = serde_json::from_value(json).unwrap();
            assert_eq!(read.conf_literals, config.conf_literals, "{conf}");
        }

        // `-D project_copyright` is not a setting `apply_override` knows
        // yet; its value replaces both names' where it is stored.
        let mut config = configured("copyright = 'A'\nproject_copyright = ('p',)\n");
        config.set_override_conf_value("project_copyright", serde_json::json!("Z"));
        assert_eq!(config.conf_literals["copyright"], s("Z"));
        assert_in_step(&config);
    }

    /// A dotted `-D`, and an `-A`, over an ordered key that holds a tuple or
    /// an int outside `i64` name the Python type in Sphinx's `TypeError`,
    /// which their JSON form does not tell (Sphinx 9.1.0; probe
    /// `t10a/entry_crash_types.out`).
    #[test]
    fn an_entry_override_names_the_type_of_an_ordered_literal() {
        let (tuple, int, text) = (Some("tuple"), Some("int"), Some("str"));
        for (conf, key, type_name) in [
            ("html_context = (1,)\n", "html_context.a", tuple),
            ("html_context = ()\n", "html_context.a", tuple),
            (
                "html_context = 9223372036854775808\n",
                "html_context.a",
                int,
            ),
            (
                "html_context = -9223372036854775809\n",
                "html_context.a",
                int,
            ),
            ("html_context = {'n': (1,)}\n", "html_context.a", None),
            ("copyright = ('x', 'y')\n", "copyright.a", tuple),
            ("copyright = 9223372036854775808\n", "copyright.a", int),
            ("html_css_files = ('x', 'y')\n", "html_css_files.a", tuple),
            (
                "mathjax3_config = 9223372036854775808\n",
                "mathjax3_config.a",
                int,
            ),
            // The value of the name the override gives, not the one
            // `project_copyright` gives `copyright`.
            (
                "copyright = 'x'\nproject_copyright = ('p',)\n",
                "copyright.a",
                text,
            ),
            (
                "copyright = 'x'\nproject_copyright = ('p',)\n",
                "project_copyright.a",
                tuple,
            ),
        ] {
            let overrides = [(key.to_string(), "b".to_string())];
            let expected = type_name.map(|type_name| {
                format!("TypeError: '{type_name}' object does not support item assignment")
            });
            assert_eq!(
                configured(conf)
                    .override_crash(&overrides)
                    .map(|crash| crash.to_string()),
                expected,
                "{conf} {key}"
            );
        }
    }

    #[test]
    fn literal_of_json_keeps_the_numbers_apart() {
        use super::test_literals::{big, d, i, l, s};
        use serde_json::json;
        assert_eq!(
            literal_of_json(&json!({"b": [null, true, -1, 1.5], "a": u64::MAX, "c": "x"})),
            d([
                ("a", big("18446744073709551615")),
                (
                    "b",
                    l([
                        PyLiteral::None,
                        PyLiteral::Bool(true),
                        i(-1),
                        PyLiteral::Float(1.5)
                    ])
                ),
                ("c", s("x")),
            ])
        );
    }
}
