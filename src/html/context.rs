//! What every template of a build sees: Sphinx's `builder.globalcontext`
//! (`SP/sphinx/builders/html/__init__.py:425-558`).

#[cfg(test)]
use std::path::{Path, PathBuf};

use minijinja::Value;

use super::assets::AssetLists;
#[cfg(test)]
use super::assets::{asset_lists, CssFile, JsFile};
#[cfg(test)]
use super::config::{config_inited, correct_copyright_year};
use super::config::{Copyright, HtmlConfig};
#[cfg(test)]
use super::jinja::capture::{self, CapturedCase};
#[cfg(test)]
use super::jinja::globals::py_str_value;
use super::jinja::globals::{to_value, tuple_value};
use super::pytext::PyLiteral;
#[cfg(test)]
use super::theme::load_theme;
#[cfg(test)]
use crate::config::BuildConfig;
use crate::diagnostics::{Category, Diagnostic, Location, Severity};
#[cfg(test)]
use crate::pydate::FixedClock;
use crate::pydate::{format_date, BabelRejects, Clock};
use crate::read::BuildDate;
use crate::rst::{LogLocation, SphinxCrash};
use crate::utils::py_repr_str;

/// The names a template sees. A Python dict: a key set again keeps its
/// position.
#[derive(Debug, Clone)]
pub(crate) struct Context(Vec<(String, Value)>);

impl Context {
    pub(crate) fn new() -> Context {
        Context(Vec::new())
    }

    pub(crate) fn set(&mut self, key: &str, value: Value) {
        match self.0.iter_mut().find(|(known, _)| known == key) {
            Some((_, known)) => *known = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    #[allow(dead_code)] // 5b-T16b
    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        let (_, value) = self.0.iter().find(|(known, _)| known == key)?;
        Some(value)
    }

    #[allow(dead_code)] // 5b-T16b
    pub(crate) fn update(&mut self, other: &Context) {
        for (key, value) in &other.0 {
            self.set(key, value.clone());
        }
    }

    #[allow(dead_code)] // 5b-T16b
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(key, _)| key.as_str())
    }

    /// The context a template is rendered with, in the same order.
    pub(crate) fn to_value(&self) -> Value {
        let items = self.0.iter();
        items
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect()
    }
}

/// An index of a domain that has content
/// (`SP/sphinx/builders/html/__init__.py:443-468`).
#[derive(Debug, Clone)]
pub(crate) struct DomainIndexLink {
    /// `<domain>-<index>`, the name of its page.
    pub(crate) name: String,
    pub(crate) localname: String,
    /// The text of its link; an index without one has no link.
    pub(crate) shortname: Option<String>,
}

/// What [`global_context`] is made of.
pub(crate) struct GlobalInputs<'a> {
    pub(crate) config: &'a HtmlConfig,
    /// The options of the theme under `html_theme_options`.
    pub(crate) theme_options: &'a [(String, PyLiteral)],
    pub(crate) assets: &'a AssetLists,
    pub(crate) last_updated: Option<String>,
    pub(crate) domain_indices: &'a [DomainIndexLink],
}

/// `builder.globalcontext` (`SP/sphinx/builders/html/__init__.py:518-558`):
/// the builder's 33 names in Sphinx's order, a `theme_<option>` per option
/// of the theme, then `html_context`, which may set any of them again but
/// `css_files` and `script_files` (a documented divergence).
pub(crate) fn global_context(inputs: &GlobalInputs<'_>) -> Context {
    let GlobalInputs {
        config,
        theme_options,
        assets,
        last_updated,
        domain_indices,
    } = inputs;
    let text = |text: &str| Value::from(text);
    let strings = |items: &[String]| -> Vec<Value> { items.iter().map(|i| text(i)).collect() };

    let mut context = Context::new();
    let mut set = |key: &str, value: Value| context.set(key, value);
    set("embedded", false.into());
    set("project", text(&config.project));
    set("release", config.release.replace(['\r', '\n'], "").into());
    set("version", text(&config.version));
    set("last_updated", last_updated.clone().into());
    set(
        "copyright",
        match &config.copyright {
            Copyright::Str(line) => text(line),
            Copyright::Tuple(lines) => tuple_value(strings(lines)),
        },
    );
    set("master_doc", text(&config.root_doc));
    set("root_doc", text(&config.root_doc));
    set("use_opensearch", text(""));
    set("docstitle", to_value(&config.docstitle));
    set("shorttitle", to_value(&config.shorttitle));
    set("show_copyright", config.html_show_copyright.into());
    let show_search_summary = config.html_show_search_summary;
    set("show_search_summary", show_search_summary.into());
    set("show_sphinx", config.html_show_sphinx.into());
    set("has_source", to_value(&config.has_source));
    set("show_source", config.html_show_sourcelink.into());
    set("sourcelink_suffix", text(&config.html_sourcelink_suffix));
    set("file_suffix", text(".html"));
    set("link_suffix", text(".html"));
    let script_files = assets.script_files.iter().cloned();
    set(
        "script_files",
        script_files.map(Value::from_object).collect(),
    );
    // `convert_locale_to_language_tag`.
    set("language", config.language.replace('_', "-").into());
    let css_files = assets.css_files.iter().cloned();
    set("css_files", css_files.map(Value::from_object).collect());
    set("sphinx_version", text("9.1.0"));
    let version = |[major, minor, micro]: [i64; 3]| {
        tuple_value(vec![
            major.into(),
            minor.into(),
            micro.into(),
            text("final"),
            0.into(),
        ])
    };
    set("sphinx_version_tuple", version([9, 1, 0]));
    set("docutils_version_info", version([0, 22, 4]));
    set("styles", strings(&assets.styles).into());
    set("rellinks", rellinks(config, domain_indices).into());
    set("builder", text("html"));
    set("parents", Vec::<Value>::new().into());
    set("logo_url", text(static_name(config.html_logo.as_deref())));
    set("logo_alt", format!("Logo of {}", config.project).into());
    let favicon = static_name(config.html_favicon.as_deref());
    set("favicon_url", text(favicon));
    set("html5_doctype", true.into());

    for (option, value) in *theme_options {
        set(&format!("theme_{option}"), to_value(value));
    }
    for (key, value) in &config.html_context {
        // Not supported: `config::notices` says that they are ignored.
        if !matches!(key.as_str(), "css_files" | "script_files") {
            set(key, to_value(value));
        }
    }
    context
}

/// The links to the indices: page, title, access key and text of each
/// (`SP/sphinx/builders/html/__init__.py:494-505`).
fn rellinks(config: &HtmlConfig, domain_indices: &[DomainIndexLink]) -> Vec<Value> {
    let link = |fields: [&str; 4]| tuple_value(fields.into_iter().map(Value::from).collect());
    let general = config
        .html_use_index
        .then(|| link(["genindex", "General Index", "I", "index"]));
    let of_domains = domain_indices.iter().filter_map(|index| {
        let shortname = index.shortname.as_deref()?;
        Some(link([&index.name, &index.localname, "", shortname]))
    });
    general.into_iter().chain(of_domains).collect()
}

/// The name in `_static` of the logo or the favicon, or its URL
/// (`SP/sphinx/builders/html/__init__.py:482-490`); empty without one.
fn static_name(file: Option<&str>) -> &str {
    let file = file.unwrap_or_default();
    if file.contains("://") {
        return file;
    }
    file.rsplit('/').next().unwrap_or_default()
}

/// What `format_date` crashes Sphinx with, and the record it logs before.
#[derive(Debug)]
pub(crate) struct DateCrash {
    pub(crate) record: Option<Diagnostic>,
    pub(crate) crash: SphinxCrash,
}

/// The date of `last_updated` (`SP/sphinx/builders/html/__init__.py:470-480`)
/// as `format_date` prints it (`SP/sphinx/util/i18n.py:263-286`); `None`
/// when `html_last_updated_fmt` is not set. `epoch` is `SOURCE_DATE_EPOCH`
/// where that is set: it is a UTC date, whatever
/// `html_last_updated_use_utc` says. The crashes are those of `|today|`.
#[allow(clippy::result_large_err)] // one call per build
pub(crate) fn last_updated(
    config: &HtmlConfig,
    epoch: Option<BuildDate>,
    clock: &dyn Clock,
) -> Result<Option<String>, DateCrash> {
    let Some(format) = &config.html_last_updated_fmt else {
        return Ok(None);
    };
    let format = match format.as_str() {
        "" => "%b %d, %Y",
        format => format,
    };
    let value_error = |message| SphinxCrash::python("ValueError", message, LogLocation::None);
    let date = match epoch {
        Some(BuildDate::Date(date)) => date.fixed_offset(),
        // Raised before the format is read.
        Some(BuildDate::OutOfRange(year)) => {
            return Err(DateCrash {
                record: None,
                crash: value_error(format!("year {year} is out of range")),
            });
        }
        None if config.html_last_updated_use_utc => clock.now().to_utc().fixed_offset(),
        None => clock.now(),
    };
    match format_date(format, date) {
        Ok(text) => Ok(Some(text)),
        Err(BabelRejects) => Err(DateCrash {
            record: Some(Diagnostic {
                location: Location::None,
                severity: Severity::Warning,
                message: format!("Invalid Babel locale: {}.", py_repr_str(&config.language)),
                category: Category::from_parts(Some("i18n"), Some("babel")),
            }),
            crash: value_error("Invalid length for field: 'WW'".to_string()),
        }),
    }
}

/// The configuration of `dir`, whose `conf.py` it reads, after the steps of
/// `configure` that rewrite HTML values: in 2030, under the
/// `SOURCE_DATE_EPOCH` of the captured builds.
#[cfg(test)]
fn configured(dir: &Path) -> BuildConfig {
    let now = "2030-06-01T12:00:00+00:00";
    let clock = FixedClock(chrono::DateTime::parse_from_rfc3339(now).unwrap());
    let mut config = BuildConfig::from_conf_py(dir.join("conf.py")).unwrap();
    let end = config_inited(&mut config, dir, &dir.join("_out"), &clock);
    if let Some(error) = end.error {
        panic!("{}: {error}", dir.display());
    }
    if let Some(crash) = end.crash {
        panic!("{}: {}", dir.display(), crash.message);
    }
    correct_copyright_year(&mut config, Some("1700000000"), &clock);
    config
}

/// The configuration of a directory with this `conf.py` and these files,
/// each at a path written with `/`.
#[cfg(test)]
pub(crate) fn test_config(
    conf_py: &str,
    files: &[(&str, &[u8])],
) -> (tempfile::TempDir, BuildConfig) {
    let dir = tempfile::tempdir().unwrap();
    for (path, content) in files.iter().chain([&("conf.py", conf_py.as_bytes())]) {
        let path = dir.path().join(path.split('/').collect::<PathBuf>());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let config = configured(dir.path());
    (dir, config)
}

/// The configuration of a captured case, and its source directory.
#[cfg(test)]
pub(crate) fn captured_case_config(case: &str) -> (BuildConfig, PathBuf) {
    let dir = capture::source_dir(case);
    (configured(&dir), dir)
}

/// The global context of a captured case. The indices of its domains are
/// the captured ones.
#[cfg(test)]
pub(crate) fn captured_global_context(case: &CapturedCase) -> Context {
    let (config, dir) = captured_case_config(&case.case);
    let config = HtmlConfig::new(&config, &dir);
    let Some(theme) = load_theme(&config.html_theme) else {
        panic!("{}: no theme {}", case.case, config.html_theme);
    };
    let epoch = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    let clock = FixedClock(epoch.fixed_offset());
    let mut captured = case.global["items"].as_array().unwrap().iter();
    let rellinks = captured.find(|item| item[0] == "rellinks").unwrap();
    let rellinks = rellinks[1].as_array().unwrap().iter();
    let domain_indices: Vec<DomainIndexLink> = rellinks
        .map(|link| [0, 1, 3].map(|field| link["items"][field].as_str().unwrap().to_string()))
        .filter(|[name, ..]| name != "genindex")
        .map(|[name, localname, shortname]| DomainIndexLink {
            name,
            localname,
            shortname: Some(shortname),
        })
        .collect();
    global_context(&GlobalInputs {
        config: &config,
        theme_options: &theme.get_options(&config.html_theme_options).0,
        assets: &asset_lists(&config, &theme),
        last_updated: last_updated(&config, Some(BuildDate::Date(epoch)), &clock).unwrap(),
        domain_indices: &domain_indices,
    })
}

/// Where a context differs from a captured global one: the keys and their
/// order, the type and the text of each value, the fields of each asset.
#[cfg(test)]
pub(crate) fn context_mismatches(actual: &Context, expected: &serde_json::Value) -> Vec<String> {
    let decode = |value: &serde_json::Value| {
        capture::decode(value, &|name| {
            panic!("a callable in a global context: {name}")
        })
    };
    let differs = |actual: &Value, expected: &Value| {
        actual.kind() != expected.kind() || py_str_value(actual) != py_str_value(expected)
    };
    let mut mismatches = Vec::new();
    let mut check = |key: &str, actual: &Value, expected: &Value| {
        if differs(actual, expected) {
            mismatches.push(format!(
                "{key}: {} {}, Sphinx: {} {}",
                actual.kind(),
                py_str_value(actual),
                expected.kind(),
                py_str_value(expected)
            ));
        }
    };

    let items = expected["items"].as_array().unwrap();
    let keys: Value = actual.keys().collect();
    let expected_keys: Value = items.iter().map(|item| item[0].as_str()).collect();
    check("the keys", &keys, &expected_keys);
    for item in items {
        let key = item[0].as_str().unwrap();
        let Some(actual) = actual.get(key) else {
            continue; // the keys differ
        };
        if !["css_files", "script_files"].contains(&key) {
            check(key, actual, &decode(&item[1]));
            continue;
        }
        let actual: Vec<Value> = actual.try_iter().unwrap().collect();
        let expected = item[1].as_array().unwrap();
        check(
            &format!("the number of {key}"),
            &actual.len().into(),
            &expected.len().into(),
        );
        for (at, (actual, expected)) in actual.iter().zip(expected).enumerate() {
            let kind = if actual.downcast_object_ref::<CssFile>().is_some() {
                "css"
            } else if actual.downcast_object_ref::<JsFile>().is_some() {
                "js"
            } else {
                "no asset"
            };
            let expected_kind = expected["__py__"].as_str().unwrap();
            check(&format!("{key}[{at}]"), &kind.into(), &expected_kind.into());
            for field in ["filename", "priority", "attributes"] {
                let expected = match &expected[field] {
                    // A script without a file has the empty name here.
                    name if field == "filename" && name.is_null() => "".into(),
                    value => decode(value),
                };
                let actual = actual.get_attr(field).unwrap();
                check(&format!("{key}[{at}].{field}"), &actual, &expected);
            }
        }
    }
    mismatches
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use minijinja::value::ValueKind;

    use super::*;
    use crate::builder::BuilderKind;
    use crate::html::assets::crc32_hex;
    use crate::html::jinja::loader::SphinxLoader;
    use crate::html::jinja::CompatEnv;
    use crate::html::theme::Theme;
    use crate::html::uri::UriPolicy;
    use crate::vendored;

    /// 2023-11-14 22:13:20 UTC.
    fn epoch() -> BuildDate {
        BuildDate::Date(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap())
    }

    // oracle: `S5b/plan5b1/probes/ws_localtime_probe.out`; the crashes,
    // `S5b/design/revision_probe2.out` (the year) and
    // `S5b/t12a/context_values.out` (`%U`, `%W`).
    #[test]
    fn last_updated_follows_sphinx() {
        let now = "2023-11-15T07:13:20+09:00";
        let clock = FixedClock(chrono::DateTime::parse_from_rfc3339(now).unwrap());
        let utc = || Some(epoch());
        let out_of_range = |year| Some(BuildDate::OutOfRange(year));

        for (conf_py, epoch, expected) in [
            ("", utc(), None),
            ("", out_of_range(10000), None),
            ("html_last_updated_fmt = ''\n", utc(), Some("Nov 14, 2023")),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M'\n",
                utc(),
                Some("2023-11-14 22:13"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z %z'\n",
                utc(),
                Some("2023-11-14 22:13 UTC +0000"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z %z'\n\
                 html_last_updated_use_utc = True\n",
                utc(),
                Some("2023-11-14 22:13 UTC +0000"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z'\n",
                None,
                Some("2023-11-15 07:13 +0900"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z'\n\
                 html_last_updated_use_utc = True\n",
                None,
                Some("2023-11-14 22:13 UTC"),
            ),
            ("html_last_updated_fmt = ''\n", None, Some("Nov 15, 2023")),
        ] {
            let (dir, config) = test_config(conf_py, &[]);
            let config = HtmlConfig::new(&config, dir.path());
            let text = last_updated(&config, epoch, &clock).unwrap();
            assert_eq!(text.as_deref(), expected, "{conf_py} {epoch:?}");
        }

        let no_locale = |locale: &str| Diagnostic {
            location: Location::None,
            severity: Severity::Warning,
            message: format!("Invalid Babel locale: '{locale}'."),
            category: Category::from_parts(Some("i18n"), Some("babel")),
        };
        for (conf_py, epoch, record, message) in [
            (
                "html_last_updated_fmt = 'fixed text'\n",
                out_of_range(10000),
                None,
                "year 10000 is out of range",
            ),
            (
                "html_last_updated_fmt = ''\n",
                out_of_range(0),
                None,
                "year 0 is out of range",
            ),
            (
                "html_last_updated_fmt = '%W'\n",
                out_of_range(10000),
                None,
                "year 10000 is out of range",
            ),
            (
                "html_last_updated_fmt = '%Y week %W'\n",
                utc(),
                Some(no_locale("en")),
                "Invalid length for field: 'WW'",
            ),
            (
                "language = 'de'\nhtml_last_updated_fmt = '%U'\n",
                None,
                Some(no_locale("de")),
                "Invalid length for field: 'WW'",
            ),
        ] {
            let (dir, config) = test_config(conf_py, &[]);
            let config = HtmlConfig::new(&config, dir.path());
            let end = last_updated(&config, epoch, &clock).unwrap_err();
            assert_eq!(end.record, record, "{conf_py}");
            assert_eq!(end.crash.exception, "ValueError", "{conf_py}");
            assert_eq!(end.crash.message, message, "{conf_py}");
            assert_eq!(end.crash.category, None, "{conf_py}");
            assert!(!end.crash.deliberate, "{conf_py}");
            assert_eq!(end.crash.rendered_location, None, "{conf_py}");
        }
    }

    fn theme(name: &str) -> Theme {
        load_theme(name).unwrap_or_else(|| panic!("{name}"))
    }

    fn context_of(config: &BuildConfig, dir: &Path, indices: &[DomainIndexLink]) -> Context {
        let config = HtmlConfig::new(config, dir);
        let theme = theme(&config.html_theme);
        global_context(&GlobalInputs {
            config: &config,
            theme_options: &theme.get_options(&config.html_theme_options).0,
            assets: &asset_lists(&config, &theme),
            last_updated: None,
            domain_indices: indices,
        })
    }

    fn global(conf_py: &str) -> Context {
        let (dir, config) = test_config(conf_py, &[]);
        context_of(&config, dir.path(), &[])
    }

    /// The text `{{ key }}` prints.
    fn printed(context: &Context, key: &str) -> String {
        py_str_value(context.get(key).unwrap_or_else(|| panic!("no {key}")))
    }

    fn position(context: &Context, key: &str) -> Option<usize> {
        context.keys().position(|known| known == key)
    }

    #[test]
    fn context_set_keeps_the_position_of_a_key() {
        let mut context = Context::new();
        context.set("a", 1.into());
        context.set("b", 2.into());
        context.set("a", 3.into());
        assert_eq!(context.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(context.get("a"), Some(&3.into()));

        let mut other = Context::new();
        other.set("b", 9.into());
        other.set("c", 4.into());
        context.update(&other);
        assert_eq!(context.keys().collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(context.get("b"), Some(&9.into()));
        assert_eq!(context.get("d"), None);
        let keys: Vec<Value> = context.to_value().try_iter().unwrap().collect();
        assert_eq!(keys, ["a", "b", "c"].map(Value::from));
    }

    /// The names the builder sets, in Sphinx's order, with the texts they
    /// print by default; `None` for the lists of assets.
    //
    // oracle: `S5b/plan5b1/probes/review_steps_probe.out` (the names) and
    // `S5b/t12a/context_values.out` (the texts).
    const DEFAULTS: [(&str, Option<&str>); 33] = [
        ("embedded", Some("False")),
        ("project", Some("Project name not set")),
        ("release", Some("")),
        ("version", Some("")),
        ("last_updated", Some("None")),
        ("copyright", Some("")),
        ("master_doc", Some("index")),
        ("root_doc", Some("index")),
        ("use_opensearch", Some("")),
        ("docstitle", Some("Project name not set  documentation")),
        ("shorttitle", Some("Project name not set  documentation")),
        ("show_copyright", Some("True")),
        ("show_search_summary", Some("True")),
        ("show_sphinx", Some("True")),
        ("has_source", Some("True")),
        ("show_source", Some("True")),
        ("sourcelink_suffix", Some(".txt")),
        ("file_suffix", Some(".html")),
        ("link_suffix", Some(".html")),
        ("script_files", None),
        ("language", Some("en")),
        ("css_files", None),
        ("sphinx_version", Some("9.1.0")),
        ("sphinx_version_tuple", Some("(9, 1, 0, 'final', 0)")),
        ("docutils_version_info", Some("(0, 22, 4, 'final', 0)")),
        ("styles", Some("['basic.css', 'alabaster.css']")),
        (
            "rellinks",
            Some("[('genindex', 'General Index', 'I', 'index')]"),
        ),
        ("builder", Some("html")),
        ("parents", Some("[]")),
        ("logo_url", Some("")),
        ("logo_alt", Some("Logo of Project name not set")),
        ("favicon_url", Some("")),
        ("html5_doctype", Some("True")),
    ];

    // oracle: `ws_docopts_probe.out` (the release), `write_step_probe.out`
    // (`-A` and `-D`), both in `S5b/plan5b1/probes/`, and
    // `S5b/t12a/context_values.out` (the ints outside `i64`).
    #[test]
    fn global_context_named_rows() {
        let context = global("");
        let keys: Vec<&str> = context.keys().collect();
        let (builder, options) = keys.split_at(DEFAULTS.len());
        assert_eq!(builder, DEFAULTS.map(|(key, _)| key));
        assert_eq!(options.len(), 120);
        assert!(options.iter().all(|key| key.starts_with("theme_")));
        for (key, text) in DEFAULTS {
            if let Some(text) = text {
                assert_eq!(printed(&context, key), text, "{key}");
            }
        }
        assert!(context.get("last_updated").unwrap().is_none());
        for (key, count) in [("script_files", 3), ("css_files", 3)] {
            assert_eq!(context.get(key).unwrap().len(), Some(count), "{key}");
        }

        for (conf_py, key, text) in [
            ("release = '1.0\\r\\n-rc'\n", "release", "1.0-rc"),
            ("language = 'pt_BR'\n", "language", "pt-BR"),
            ("root_doc = 'contents'\n", "master_doc", "contents"),
            ("root_doc = 'contents'\n", "root_doc", "contents"),
            ("master_doc = 'm'\n", "master_doc", "m"),
            ("master_doc = 'm'\n", "root_doc", "m"),
            (
                "copyright = ('2019, First Author', '2020-2021, Second Author')\n",
                "copyright",
                "('2019, First Author', '2020-2021, Second Author')",
            ),
            (
                "html_context = {'big': 99999999999999999999}\n",
                "big",
                "99999999999999999999",
            ),
            (
                "html_context = {'bigs': [99999999999999999999, (-99999999999999999999,)]}\n",
                "bigs",
                "[99999999999999999999, (-99999999999999999999,)]",
            ),
        ] {
            assert_eq!(printed(&global(conf_py), key), text, "{conf_py} {key}");
        }

        let option = position(&context, "theme_description");
        let context = global(
            "html_context = {'theme_description': 'from context', 'project': 'P2', 'extra': 1}\n",
        );
        assert_eq!(printed(&context, "theme_description"), "from context");
        assert_eq!(position(&context, "theme_description"), option);
        assert_eq!(printed(&context, "project"), "P2");
        assert_eq!(position(&context, "project"), Some(1));
        assert_eq!(context.keys().last(), Some("extra"));

        let (dir, config) = test_config(
            "html_logo = 'img/logo.png'\nhtml_favicon = 'https://example.org/f.ico'\n",
            &[("img/logo.png", b"")],
        );
        let context = context_of(&config, dir.path(), &[]);
        assert_eq!(printed(&context, "logo_url"), "logo.png");
        assert_eq!(
            printed(&context, "favicon_url"),
            "https://example.org/f.ico"
        );

        let (dir, config) = test_config("html_use_index = False\n", &[]);
        let index = |name: &str, localname: &str, shortname: Option<&str>| DomainIndexLink {
            name: name.to_string(),
            localname: localname.to_string(),
            shortname: shortname.map(str::to_string),
        };
        let indices = [
            index("py-modindex", "Python Module Index", Some("modules")),
            index("x-index", "Index Without a Link", None),
        ];
        let context = context_of(&config, dir.path(), &indices);
        assert_eq!(
            printed(&context, "rellinks"),
            "[('py-modindex', 'Python Module Index', '', 'modules')]"
        );

        let context = global("html_theme = 'basic'\n");
        let options: Vec<&str> = context.keys().skip(DEFAULTS.len()).collect();
        assert_eq!(options.len(), 9);
        assert!(options.iter().all(|key| key.starts_with("theme_")));
        assert_eq!(options[0], "theme_nosidebar");

        let (dir, mut config) = test_config("", &[]);
        config.apply_override("html_context.flag", "1").unwrap();
        config.define_html_context("n", "007");
        let context = context_of(&config, dir.path(), &[]);
        let keys: Vec<&str> = context.keys().collect();
        assert_eq!(keys[keys.len() - 2..], ["flag", "n"]);
        assert_eq!(context.get("flag").unwrap().kind(), ValueKind::String);
        assert_eq!(printed(&context, "flag"), "1");
        assert_eq!(context.get("n").unwrap().kind(), ValueKind::Number);
        assert_eq!(printed(&context, "n"), "7");
    }

    /// `css_files` and `script_files` of `html_context` never replace the
    /// lists of assets, wherever they come from: a documented divergence.
    //
    // Sphinx's pages: `S5b/t12a/fix1/probe_keys.out`.
    #[test]
    fn html_context_does_not_replace_the_asset_lists() {
        let assets = |context: &Context| {
            let items = |key: &str| context.get(key).unwrap().try_iter().unwrap();
            let styles: Vec<String> = items("css_files")
                .map(|file| format!("{:?}", file.downcast_object_ref::<CssFile>()))
                .collect();
            let scripts: Vec<String> = items("script_files")
                .map(|file| format!("{:?}", file.downcast_object_ref::<JsFile>()))
                .collect();
            (styles, scripts)
        };
        let default = global("");
        let mut keys: Vec<&str> = default.keys().collect();
        keys.push("extra");

        let conf_py = "html_context = {'css_files': ['_static/theme_overrides.css'], \
                       'script_files': ['x.js'], 'extra': 1}\n";
        let (dir, from_conf_py) = test_config(conf_py, &[]);
        let (_, mut from_d) = test_config("", &[]);
        for name in ["css_files", "script_files", "extra"] {
            let key = format!("html_context.{name}");
            from_d.apply_override(&key, "1").unwrap();
        }
        let (_, mut from_a) = test_config("", &[]);
        for name in ["css_files", "script_files", "extra"] {
            from_a.define_html_context(name, "1");
        }
        for (route, config) in [("conf.py", from_conf_py), ("-D", from_d), ("-A", from_a)] {
            let context = context_of(&config, dir.path(), &[]);
            assert_eq!(assets(&context), assets(&default), "{route}");
            assert_eq!(context.keys().collect::<Vec<_>>(), keys, "{route}");
            assert_eq!(printed(&context, "extra"), "1", "{route}");
        }
    }

    fn templates(theme: &Theme) -> CompatEnv {
        CompatEnv::new(Arc::new(SphinxLoader::new(vec![], theme.dirs.clone())))
    }

    #[test]
    fn root_doc_links_follow_the_context_in_both_themes() {
        let mut context = global("root_doc = 'contents'\n");
        context.set("pagename", "sub/page".into());
        context.set("display_toc", true.into());
        context.set("toc", "".into());
        let pathto = |uri: &str, resource: Option<bool>| {
            let uris = UriPolicy::new(BuilderKind::Html);
            uris.pathto("sub/page", uri, resource.unwrap_or(false))
        };
        context.set("pathto", Value::from_function(pathto));
        for (name, template, link) in [
            (
                "alabaster",
                "relations.html",
                "<a href=\"../contents.html\">Documentation overview</a>",
            ),
            (
                "basic",
                "localtoc.html",
                "<h3><a href=\"../contents.html\">Table of Contents</a></h3>",
            ),
        ] {
            let env = templates(&theme(name));
            let text = env.render(template, context.to_value()).unwrap().text;
            assert!(text.contains(link), "{name}: {text}");
        }
    }

    // oracle: `S5b/plan5b1/probes/ws_docopts_probe.out`.
    #[test]
    fn show_search_summary_changes_the_documentation_options_checksum() {
        let path = "sphinx-9.1.0/themes/basic/static/documentation_options.js.jinja";
        let source = vendored::text(path).unwrap();
        let env = templates(&theme("alabaster"));
        let options = |conf_py: &str| {
            let context = global(conf_py).to_value();
            env.render_string(source, context).unwrap().text
        };
        let defaults = options("");
        assert_eq!(crc32_hex(defaults.as_bytes()), "5929fcd5");
        assert_eq!(defaults.len(), 323);
        let without = options("html_show_search_summary = False\n");
        assert_eq!(crc32_hex(without.as_bytes()), "748769dd");
        assert!(options("language = 'de'\n").contains("    LANGUAGE: 'de',"));
    }

    // oracle: `S5b/plan5b2/probes/p01_view_values.out`.
    #[test]
    fn the_global_context_holds_values_of_another_type() {
        let context = global("html_title = 5\nhtml_copy_source = 1\n");
        for (key, text) in [("docstitle", "5"), ("shorttitle", "5"), ("has_source", "1")] {
            assert_eq!(printed(&context, key), text, "{key}");
            assert_eq!(context.get(key).unwrap().kind(), ValueKind::Number, "{key}");
        }

        let env = templates(&theme("alabaster"));
        let title = "{% if docstitle %}{{ docstitle|e }}{% endif %}|{{ shorttitle|e }}";
        for (value, text) in [
            ("5", "5|5"),
            ("None", "|None"),
            ("()", "|()"),
            ("[1, 'a']", "[1, &#39;a&#39;]|[1, &#39;a&#39;]"),
        ] {
            let context = global(&format!("html_title = {value}\n")).to_value();
            let titles = env.render_string(title, context).unwrap().text;
            assert_eq!(titles, text, "{value}");
        }

        let path = "sphinx-9.1.0/themes/basic/static/documentation_options.js.jinja";
        let source = vendored::text(path).unwrap();
        for (value, text) in [
            ("1", "1"),
            ("5", "5"),
            ("0", "0"),
            ("None", "none"),
            ("'x'", "x"),
            ("''", ""),
            ("[]", "[]"),
            ("[1]", "[1]"),
            ("1.5", "1.5"),
        ] {
            let context = global(&format!("html_copy_source = {value}\n")).to_value();
            let options = env.render_string(source, context).unwrap().text;
            assert!(
                options.contains(&format!("    HAS_SOURCE: {text},\n")),
                "{options}"
            );
        }
    }

    #[test]
    fn global_context_matches_captured() {
        let cases = &capture::capture().cases;
        let oracle = cases.iter().filter(|case| case.case.starts_with("core/"));
        assert_eq!((oracle.count(), cases.len()), (16, 17));
        let mut mismatches = Vec::new();
        for case in cases {
            let context = captured_global_context(case);
            let found = context_mismatches(&context, &case.global).into_iter();
            mismatches.extend(found.map(|found| format!("{}: {found}", case.case)));
            if case.case == "core/html_projects/html_last_updated" {
                assert_eq!(printed(&context, "last_updated"), "2023-11-14 22:13");
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn context_mismatches_names_each_difference() {
        let script = JsFile {
            filename: String::new(),
            priority: 800.into(),
            attributes: vec![("body".to_string(), PyLiteral::Str("1".to_string()))],
        };
        let mut context = Context::new();
        context.set("a", 1.into());
        context.set("b", vec![Value::from("x")].into());
        context.set("script_files", vec![Value::from_object(script)].into());
        let dict = |a: &str, b: &str, asset: &str, last: &str| {
            let text = format!(
                r#"{{"__py__": "dict", "items": [["a", {a}], ["b", {b}], ["script_files", [
                    {{"__py__": "{asset}", "filename": null, "priority": 800,
                     "attributes": {{"__py__": "dict", "items": [["body", "{last}"]]}}}}]]]}}"#
            );
            serde_json::from_str(&text).unwrap()
        };
        let same: serde_json::Value = dict("1", r#"["x"]"#, "js", "1");
        assert_eq!(context_mismatches(&context, &same), [""; 0]);
        let other = dict(
            r#""1""#,
            r#"{"__py__": "tuple", "items": ["x"]}"#,
            "css",
            "2",
        );
        assert_eq!(
            context_mismatches(&context, &other),
            [
                "a: number 1, Sphinx: string 1",
                "b: sequence ['x'], Sphinx: sequence ('x',)",
                "script_files[0]: string js, Sphinx: string css",
                "script_files[0].attributes: map {'body': '1'}, Sphinx: map {'body': '2'}",
            ]
        );
        context.set("c", 1.into());
        assert_eq!(
            context_mismatches(&context, &same),
            ["the keys: sequence ['a', 'b', 'script_files', 'c'], \
              Sphinx: sequence ['a', 'b', 'script_files']"]
        );
    }
}
