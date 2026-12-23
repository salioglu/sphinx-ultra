//! The style sheets and scripts of a page: the lists Sphinx's HTML builder
//! keeps of them (`SP/sphinx/builders/html/__init__.py:211-305`), the
//! checksums of their files (`SP/sphinx/builders/html/_assets.py:111-135`)
//! and the tags `css_tag` and `js_tag` make (`:1130-1178`).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use minijinja::value::{Object, ObjectRepr};
use minijinja::Value;

use super::config::{asset_entry, HtmlConfig};
use super::jinja::globals::to_value;
use super::pytext::{html_escape_quote, py_repr, py_str, PyLiteral};
use super::theme::Theme;
use crate::utils::{py_repr_str, resolve_path};

/// The attributes of an asset in insertion order. Each is a `str` or
/// `None`, which a tag leaves out, but for a script's `body`, any hashable
/// value, and for those of `mathjax_options`, which may be of any type.
pub(crate) type Attributes = Vec<(String, PyLiteral)>;

/// The priority of an asset: an `int`, a `bool` or a `float`, kept as
/// written and compared as Python compares numbers, by their exact values.
/// A NaN, which no literal of a `conf.py` is, sorts last.
#[derive(Debug, Clone)]
pub(crate) struct Priority(PyLiteral);

impl Priority {
    /// `None` for a value that is no number.
    pub(crate) fn of(value: PyLiteral) -> Option<Priority> {
        match value {
            PyLiteral::Int(_) | PyLiteral::BigInt(_) | PyLiteral::Bool(_) | PyLiteral::Float(_) => {
                Some(Priority(value))
            }
            _ => None,
        }
    }

    /// The value as three parts compared in turn: itself when it is an
    /// infinity or a NaN, else 0; the digits of its whole part; the rest.
    fn parts(&self) -> (f64, String, f64) {
        match &self.0 {
            PyLiteral::Float(value) if !value.is_finite() => (*value, "0".to_string(), 0.0),
            // Zero is added to make `-0.0` `0.0`; `{:.0}` writes every digit.
            PyLiteral::Float(value) => (
                0.0,
                format!("{:.0}", value.trunc() + 0.0),
                value.fract() + 0.0,
            ),
            PyLiteral::Bool(value) => (0.0, i64::from(*value).to_string(), 0.0),
            value => (0.0, py_str(value), 0.0),
        }
    }
}

impl From<i64> for Priority {
    fn from(value: i64) -> Priority {
        Priority(PyLiteral::Int(value))
    }
}

impl Ord for Priority {
    fn cmp(&self, other: &Self) -> Ordering {
        let (special, whole, rest) = self.parts();
        let (other_special, other_whole, other_rest) = other.parts();
        special
            .total_cmp(&other_special)
            .then_with(|| compare_digits(&whole, &other_whole))
            .then_with(|| rest.total_cmp(&other_rest))
    }
}

impl PartialOrd for Priority {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Priority {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Priority {}

/// The order of two whole numbers in their canonical decimal digits.
fn compare_digits(one: &str, other: &str) -> Ordering {
    match (one.starts_with('-'), other.starts_with('-')) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (true, true) => (other.len(), other).cmp(&(one.len(), one)),
        (false, false) => (one.len(), one).cmp(&(other.len(), other)),
    }
}

/// Python's `==` for two values an attribute has: numbers are equal by
/// their value, in a tuple too.
fn py_eq(one: &PyLiteral, other: &PyLiteral) -> bool {
    if let (PyLiteral::Tuple(items), PyLiteral::Tuple(others)) = (one, other) {
        return items.len() == others.len()
            && items
                .iter()
                .zip(others)
                .all(|(one, other)| py_eq(one, other));
    }
    match (Priority::of(one.clone()), Priority::of(other.clone())) {
        (Some(one), Some(other)) => one == other,
        _ => one == other,
    }
}

/// A `_CascadingStyleSheet` (`SP/sphinx/builders/html/_assets.py:16-60`).
#[derive(Debug, Clone)]
pub(crate) struct CssFile {
    pub(crate) filename: String,
    pub(crate) priority: Priority,
    pub(crate) attributes: Attributes,
}

/// A `_JavaScript` (`SP/sphinx/builders/html/_assets.py:63-108`). One with
/// an empty filename has a body only.
#[derive(Debug, Clone)]
pub(crate) struct JsFile {
    pub(crate) filename: String,
    pub(crate) priority: Priority,
    pub(crate) attributes: Attributes,
}

/// What the two kinds of asset share: Sphinx's equality, under which the
/// order of the attributes does not count, the fields a template reads, and
/// the text it prints, `$class` being Python's name of the kind.
macro_rules! asset {
    ($asset:ty, $class:literal) => {
        impl PartialEq for $asset {
            fn eq(&self, other: &Self) -> bool {
                self.filename == other.filename
                    && self.priority == other.priority
                    && self.attributes.len() == other.attributes.len()
                    && self.attributes.iter().all(|(name, value)| {
                        let mut others = other.attributes.iter();
                        others.any(|(known, other)| known == name && py_eq(value, other))
                    })
            }
        }

        impl Object for $asset {
            /// Not a map: Python's class is no dict.
            fn repr(self: &Arc<Self>) -> ObjectRepr {
                ObjectRepr::Plain
            }

            fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
                match key.as_str()? {
                    "filename" => Some(Value::from(self.filename.as_str())),
                    "priority" => Some(to_value(&self.priority.0)),
                    "attributes" => Some(
                        self.attributes
                            .iter()
                            .map(|(name, value)| (name.as_str(), to_value(value)))
                            .collect(),
                    ),
                    _ => None,
                }
            }

            /// `__str__` (`SP/sphinx/builders/html/_assets.py:36-42`,
            /// `:82-90`).
            fn render(self: &Arc<Self>, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let filename = py_repr_str(&self.filename);
                let priority = py_str(&self.priority.0);
                write!(f, "{}({filename}, priority={priority}", $class)?;
                for (name, value) in &self.attributes {
                    write!(f, ", {name}={}", py_repr(value))?;
                }
                f.write_str(")")
            }
        }
    };
}

asset!(CssFile, "_CascadingStyleSheet");
asset!(JsFile, "_JavaScript");

/// The assets every page starts with, in the order they were added, and
/// the names of the theme's or `html_style`'s style sheets.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AssetLists {
    pub(crate) css_files: Vec<CssFile>,
    pub(crate) script_files: Vec<JsFile>,
    pub(crate) styles: Vec<String>,
}

/// The priority of the builder's own assets and of the theme's.
const BUILDER_PRIORITY: i64 = 200;
/// The priority of an entry of `html_css_files` or `html_js_files`.
const USER_PRIORITY: i64 = 800;

/// `init_css_files`, `init_js_files` and `_get_style_filenames`
/// (`SP/sphinx/builders/html/__init__.py:211-219`, `:246-305`). There is no
/// `pygments_dark.css`, no vendored theme having a dark style, and no
/// `translations.js`, the interface being English.
pub(crate) fn asset_lists(config: &HtmlConfig, theme: &Theme) -> AssetLists {
    let styles = match &config.html_style {
        Some(styles) => styles.clone(),
        None => theme.stylesheets.clone(),
    };

    let mut css_files = Vec::new();
    for filename in ["pygments.css"]
        .into_iter()
        .chain(styles.iter().map(String::as_str))
    {
        add_css_file(
            &mut css_files,
            filename,
            BUILDER_PRIORITY.into(),
            Vec::new(),
        );
    }
    for (filename, attributes) in config.html_css_files.iter().filter_map(asset_entry) {
        let PyLiteral::Str(filename) = filename else {
            continue;
        };
        if let Some((priority, attributes)) = user_attributes(attributes, false) {
            add_css_file(&mut css_files, &filename, priority, attributes);
        }
    }

    let mut script_files = Vec::new();
    for filename in [
        "documentation_options.js",
        "doctools.js",
        "sphinx_highlight.js",
    ] {
        add_js_file(
            &mut script_files,
            filename,
            BUILDER_PRIORITY.into(),
            Vec::new(),
        );
    }
    for (filename, attributes) in config.html_js_files.iter().filter_map(asset_entry) {
        let filename = match filename {
            PyLiteral::Str(filename) => filename,
            // `filename or ''`
            filename if !filename.is_truthy() => String::new(),
            _ => continue,
        };
        if let Some((priority, attributes)) = user_attributes(attributes, true) {
            add_js_file(&mut script_files, &filename, priority, attributes);
        }
    }

    AssetLists {
        css_files,
        script_files,
        styles,
    }
}

/// `add_css_file`: `attributes` over the two defaults, which keep their
/// place. An asset the list holds is not added again.
fn add_css_file(
    files: &mut Vec<CssFile>,
    filename: &str,
    priority: Priority,
    attributes: Attributes,
) {
    let mut merged: Attributes = [("rel", "stylesheet"), ("type", "text/css")]
        .map(|(name, value)| (name.to_string(), PyLiteral::Str(value.to_string())))
        .into();
    for (name, value) in attributes {
        match merged.iter_mut().find(|(known, _)| *known == name) {
            Some((_, known)) => *known = value,
            None => merged.push((name, value)),
        }
    }
    let file = CssFile {
        filename: static_uri(filename),
        priority,
        attributes: merged,
    };
    if !files.contains(&file) {
        files.push(file);
    }
}

/// `add_js_file`: an empty filename stays empty.
pub(crate) fn add_js_file(
    files: &mut Vec<JsFile>,
    filename: &str,
    priority: Priority,
    attributes: Attributes,
) {
    let file = JsFile {
        filename: match filename {
            "" => String::new(),
            filename => static_uri(filename),
        },
        priority,
        attributes,
    };
    if !files.contains(&file) {
        files.push(file);
    }
}

/// `posixpath.join('_static', filename)`, or `filename` when it is a URL.
fn static_uri(filename: &str) -> String {
    if filename.contains("://") || filename.starts_with('/') {
        filename.to_string()
    } else {
        format!("_static/{filename}")
    }
}

/// The priority and the attributes of a configured entry's second item, that
/// of a `script` or of a style sheet. `None` for what Sphinx accepts at
/// `config-inited` and crashes on later: no dict, a priority that is no
/// number, an attribute that is neither a `str` nor `None`, a script's
/// `body` that has no hash, and the names of `add_css_file`'s own
/// parameters.
fn user_attributes(attributes: PyLiteral, script: bool) -> Option<(Priority, Attributes)> {
    let PyLiteral::Dict(items) = attributes else {
        return None;
    };
    let mut priority = Priority::from(USER_PRIORITY);
    let mut attributes = Vec::new();
    for (name, value) in items {
        match (name.as_str(), &value) {
            ("priority", _) => priority = Priority::of(value)?,
            ("self" | "filename", _) => return None,
            (_, PyLiteral::Str(_) | PyLiteral::None) => attributes.push((name, value)),
            ("body", _) if script && is_hashable(&value) => attributes.push((name, value)),
            _ => return None,
        }
    }
    Some((priority, attributes))
}

/// Whether Python's `hash(value)` returns.
fn is_hashable(value: &PyLiteral) -> bool {
    match value {
        PyLiteral::List(_) | PyLiteral::Dict(_) => false,
        PyLiteral::Tuple(items) => items.iter().all(is_hashable),
        _ => true,
    }
}

/// `_file_checksum` for the files of one build
/// (`SP/sphinx/builders/html/_assets.py:111-135`).
pub(crate) struct Checksums {
    outdir: PathBuf,
    /// By filename: the values recorded, and those read from the disk,
    /// which Sphinx keeps for the whole build too.
    known: Mutex<HashMap<String, String>>,
}

impl Checksums {
    pub(crate) fn new(outdir: &Path) -> Checksums {
        Checksums {
            outdir: outdir.to_path_buf(),
            known: Mutex::default(),
        }
    }

    /// Notes the content written to `relpath`, a URI path in the output
    /// directory. It wins over the file on disk.
    pub(crate) fn record(&self, relpath: &str, bytes: &[u8]) {
        let checksum = crc32_hex(bytes);
        self.known().insert(relpath.to_string(), checksum);
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The checksum of a local file; `""` for a URL and for a file that is
    /// empty or missing. The error is the exception that ends Sphinx's
    /// build: the message of its `ThemeError` for a name with a `?`, or the
    /// `repr` of the `OSError` of a failed read ([`read_error`]): an empty
    /// name in `html_css_files` or `html_style` is a directory.
    pub(crate) fn of(&self, filename: &str) -> Result<String, String> {
        if filename.contains("://") {
            return Ok(String::new());
        }
        if filename.contains('?') {
            return Err(format!(
                "Local asset file paths must not contain query strings: {}",
                py_repr_str(filename)
            ));
        }
        if let Some(checksum) = self.known().get(filename) {
            return Ok(checksum.clone());
        }
        let checksum = file_checksum(&resolve_path(&self.outdir.join(filename)))?;
        // A value recorded while the file was read stays.
        let mut known = self.known();
        Ok(known
            .entry(filename.to_string())
            .or_insert(checksum)
            .clone())
    }
}

/// `_file_checksum_inner`.
fn file_checksum(file: &Path) -> Result<String, String> {
    // Asked first: Windows reports the read of a directory as another error.
    if file.is_dir() {
        return Err("IsADirectoryError(21, 'Is a directory')".to_string());
    }
    match std::fs::read(file) {
        Ok(bytes) => Ok(crc32_hex(&bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(read_error(&error)),
    }
}

/// Python's `repr` of the exception a failed read raises, for its
/// `NotADirectoryError` and its `PermissionError`, which stands for two
/// errors; this crate's text of any other.
fn read_error(error: &std::io::Error) -> String {
    const EPERM: i32 = 1;
    match (error.kind(), error.raw_os_error()) {
        (ErrorKind::NotADirectory, _) => "NotADirectoryError(20, 'Not a directory')".to_string(),
        (ErrorKind::PermissionDenied, Some(EPERM)) => {
            "PermissionError(1, 'Operation not permitted')".to_string()
        }
        (ErrorKind::PermissionDenied, _) => "PermissionError(13, 'Permission denied')".to_string(),
        _ => error.to_string(),
    }
}

/// `zlib.crc32` of the bytes without their carriage returns, as eight
/// lower-case hex digits; `""` for no bytes.
pub(crate) fn crc32_hex(bytes: &[u8]) -> String {
    let content: Vec<u8> = bytes.iter().copied().filter(|b| *b != b'\r').collect();
    if content.is_empty() {
        return String::new();
    }
    let mut crc = flate2::Crc::new();
    crc.update(&content);
    format!("{:08x}", crc.sum())
}

/// `handle_page`'s `css_tag`. `pathto` is the page's, given a URI and
/// whether it is a resource.
pub(crate) fn css_tag(
    css: &CssFile,
    pathto: &dyn Fn(&str, bool) -> String,
    checksums: &Checksums,
) -> Result<String, String> {
    let attributes = tag_attributes(css.attributes.iter())?;
    let uri = versioned_uri(&css.filename, pathto, checksums)?;
    Ok(format!(r#"<link {attributes} href="{uri}" />"#))
}

/// `handle_page`'s `js_tag`. The body is markup, and a script with a file
/// has none.
pub(crate) fn js_tag(
    js: &JsFile,
    pathto: &dyn Fn(&str, bool) -> String,
    checksums: &Checksums,
) -> Result<String, String> {
    let (body, others): (Vec<_>, Vec<_>) =
        js.attributes.iter().partition(|(name, _)| name == "body");
    let mut attributes = tag_attributes(others.into_iter())?;
    if !attributes.is_empty() {
        attributes.insert(0, ' ');
    }
    if js.filename.is_empty() {
        let body = match body.first() {
            Some((_, body)) => py_str(body),
            None => String::new(),
        };
        return Ok(format!("<script{attributes}>{body}</script>"));
    }
    // MathJax 2 reads its configuration from the query.
    let uri = if js.filename.contains("MathJax.js?") {
        pathto(&js.filename, true)
    } else {
        versioned_uri(&js.filename, pathto, checksums)?
    };
    Ok(format!(r#"<script{attributes} src="{uri}"></script>"#))
}

/// `name="value"` of each attribute that is not `None`, sorted. The error is
/// the `repr` of what `html.escape` raises for a value that is no `str`.
fn tag_attributes<'a>(
    attributes: impl Iterator<Item = &'a (String, PyLiteral)>,
) -> Result<String, String> {
    let mut printed = Vec::new();
    for (name, value) in attributes {
        match value {
            PyLiteral::None => {}
            PyLiteral::Str(text) => {
                printed.push(format!(r#"{name}="{}""#, html_escape_quote(text)))
            }
            value => {
                let type_name = value.type_name();
                return Err(format!(
                    "AttributeError(\"'{type_name}' object has no attribute 'replace'\")"
                ));
            }
        }
    }
    printed.sort();
    Ok(printed.join(" "))
}

/// The URI of a file from the page, with its checksum as the version.
fn versioned_uri(
    filename: &str,
    pathto: &dyn Fn(&str, bool) -> String,
    checksums: &Checksums,
) -> Result<String, String> {
    let uri = pathto(filename, true);
    Ok(match checksums.of(filename)?.as_str() {
        "" => uri,
        checksum => format!("{uri}?v={checksum}"),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use serde_json::Value as Json;

    use super::*;
    use crate::builder::BuilderKind;
    use crate::config::test_literals::{big, d, i, l, s, t};
    use crate::config::BuildConfig;
    use crate::html::jinja::capture::{capture, reference_file, CapturedCase};
    use crate::html::theme::load_theme;
    use crate::html::uri::UriPolicy;

    /// A section of the fixture.
    fn units(section: &str) -> Json {
        let units = include_str!("../../tests/fixtures/html_config_units.json");
        let mut units: Json = serde_json::from_str(units).unwrap();
        units[section].take()
    }

    fn text(value: &Json) -> String {
        value.as_str().unwrap().to_string()
    }

    fn attributes(value: &Json) -> Attributes {
        let PyLiteral::Dict(items) = PyLiteral::from_py_json(value).unwrap() else {
            panic!("{value}");
        };
        items
    }

    /// The fields of an asset as the fixtures write one.
    fn fields(asset: &Json) -> (String, Priority, Attributes) {
        (
            text(&asset["filename"]),
            Priority::of(PyLiteral::from_py_json(&asset["priority"]).unwrap()).unwrap(),
            attributes(&asset["attributes"]),
        )
    }

    fn css_file(asset: &Json) -> CssFile {
        let (filename, priority, attributes) = fields(asset);
        CssFile {
            filename,
            priority,
            attributes,
        }
    }

    fn js_file(asset: &Json) -> JsFile {
        let (filename, priority, attributes) = fields(asset);
        JsFile {
            filename,
            priority,
            attributes,
        }
    }

    fn owned(attributes: &[(&str, &str)]) -> Attributes {
        let attributes = attributes.iter();
        attributes
            .map(|(name, value)| (name.to_string(), PyLiteral::Str(value.to_string())))
            .collect()
    }

    fn css(filename: &str, priority: i64, further: &[(&str, &str)]) -> CssFile {
        let mut attributes = owned(&[("rel", "stylesheet"), ("type", "text/css")]);
        attributes.extend(owned(further));
        CssFile {
            filename: filename.to_string(),
            priority: priority.into(),
            attributes,
        }
    }

    fn js(filename: &str, further: &[(&str, &str)]) -> JsFile {
        JsFile {
            filename: filename.to_string(),
            priority: 800.into(),
            attributes: owned(further),
        }
    }

    /// `path`, a URI path, below `dir`.
    fn below(dir: &Path, path: &str) -> PathBuf {
        dir.join(path.split('/').collect::<PathBuf>())
    }

    /// An output directory with the static files of `asset_tags`.
    fn output() -> tempfile::TempDir {
        let out = tempfile::tempdir().unwrap();
        for file in units("asset_tags")["files"].as_array().unwrap() {
            let path = below(out.path(), file["path"].as_str().unwrap());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file["text"].as_str().unwrap()).unwrap();
        }
        out
    }

    fn pathto(page: &str) -> impl Fn(&str, bool) -> String + '_ {
        |uri, resource| UriPolicy::new(BuilderKind::Html).pathto(page, uri, resource)
    }

    /// The tag of an asset the fixtures write, `kind` `css` or `js`.
    fn tag(kind: &str, asset: &Json, page: &str, checksums: &Checksums) -> Result<String, String> {
        match kind {
            "css" => css_tag(&css_file(asset), &pathto(page), checksums),
            "js" => js_tag(&js_file(asset), &pathto(page), checksums),
            _ => panic!("{kind}"),
        }
    }

    fn html_config(conf_py: &str) -> HtmlConfig {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("conf.py");
        fs::write(&path, conf_py).unwrap();
        HtmlConfig::new(&BuildConfig::from_conf_py(&path).unwrap(), dir.path())
    }

    fn lists(conf_py: &str) -> AssetLists {
        let config = html_config(conf_py);
        let Some(theme) = load_theme(&config.html_theme) else {
            panic!("{}", config.html_theme);
        };
        asset_lists(&config, &theme)
    }

    /// Records the `_static/` file `path` of a case as a build does.
    fn record_reference(checksums: &Checksums, case: &str, path: &str) {
        checksums.record(path, &reference_file(case, path));
    }

    #[test]
    fn asset_tags_match_sphinx() {
        let section = units("asset_tags");
        let rows = section["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 84);
        let out = output();
        let checksums = Checksums::new(out.path());
        let mut mismatches = Vec::new();
        for row in rows {
            let expected = match row.get("error") {
                Some(error) => Err(text(error)),
                None => Ok(text(&row["result"])),
            };
            let kind = row["kind"].as_str().unwrap();
            let actual = tag(kind, row, row["page"].as_str().unwrap(), &checksums);
            if actual != expected {
                mismatches.push(format!("{row}: {actual:?}"));
            }
        }
        assert_eq!(mismatches, [""; 0]);
    }

    #[test]
    fn the_seven_tag_lines() {
        let out = output();
        let checksums = Checksums::new(out.path());
        let print = css("_static/print.css", 100, &[("media", "print")]);
        let style = |file: &CssFile| css_tag(file, &pathto("index"), &checksums).unwrap();
        let script = |file: &JsFile| js_tag(file, &pathto("index"), &checksums).unwrap();
        let lines = [
            style(&print),
            style(&css("_static/extra.css", 800, &[])),
            script(&js("_static/custom.js", &[])),
            script(&js("https://example.org/a.js", &[("async", "async")])),
            script(&js("", &[("body", "var x = 1;")])),
            style(&css(
                "https://cdn.example/x.css",
                800,
                &[("data", "a\"b<c>&'"), ("data-foo", "y"), ("id", "z")],
            )),
            script(&js(
                "https://cdn.example/y.js",
                &[("data", "1"), ("data-foo", "2"), ("defer", "")],
            )),
        ];
        let expected = r#"
<link media="print" rel="stylesheet" type="text/css" href="_static/print.css?v=d605aee7" />
<link rel="stylesheet" type="text/css" href="_static/extra.css?v=3ae93b7a" />
<script src="_static/custom.js?v=c5e1dd91"></script>
<script async="async" src="https://example.org/a.js"></script>
<script>var x = 1;</script>
<link data-foo="y" data="a&quot;b&lt;c&gt;&amp;&#x27;" id="z" rel="stylesheet" type="text/css" href="https://cdn.example/x.css" />
<script data-foo="2" data="1" defer="" src="https://cdn.example/y.js"></script>"#;
        assert_eq!(lines.join("\n"), expected.trim_start());

        let tag = css_tag(&print, &pathto("sub/page"), &checksums).unwrap();
        assert!(
            tag.contains(r#" href="../_static/print.css?v=d605aee7" "#),
            "{tag}"
        );
    }

    #[test]
    fn checksum_rules() {
        assert_eq!(crc32_hex(b"p { margin: 0; }\r\n"), "3ae93b7a");
        assert_eq!(crc32_hex(b"p { margin: 0; }\n"), "3ae93b7a");
        assert_eq!(crc32_hex(b""), "");
        assert_eq!(crc32_hex(b"\r\r"), "");

        let out = output();
        let checksums = Checksums::new(out.path());
        let of = |filename: &str| checksums.of(filename);
        assert_eq!(of("https://x/y.css"), Ok(String::new()));
        assert_eq!(of("_static/missing.css"), Ok(String::new()));
        assert_eq!(
            of("_static/q.css?x=1"),
            Err(
                "Local asset file paths must not contain query strings: '_static/q.css?x=1'"
                    .to_string()
            )
        );
        // On disk and not recorded; then a recorded value wins.
        assert_eq!(of("_static/print.css"), Ok("d605aee7".to_string()));
        checksums.record("_static/print.css", b"p { margin: 0; }\r\n");
        assert_eq!(of("_static/print.css"), Ok("3ae93b7a".to_string()));
        checksums.record("_static/extra.css", b"");
        assert_eq!(of("_static/extra.css"), Ok(String::new()));

        let mathjax = js("_static/MathJax.js?config=TeX", &[]);
        assert_eq!(
            js_tag(&mathjax, &pathto("index"), &checksums),
            Ok(r#"<script src="_static/MathJax.js?config=TeX"></script>"#.to_string())
        );
    }

    /// The empty name of `html_css_files = ['']`, `html_style = ''` and
    /// their `-D` forms is the directory `_static`, whose read fails while
    /// Sphinx renders the first page (`S5b/t11/shapes.out`).
    #[test]
    fn an_empty_style_sheet_name_fails_its_tag() {
        let out = output();
        let checksums = Checksums::new(out.path());
        let failure = Err("IsADirectoryError(21, 'Is a directory')".to_string());
        for conf_py in [
            "html_css_files = ['']\n",
            "html_style = ''\n",
            "html_style = ['']\n",
        ] {
            let files = lists(conf_py).css_files;
            let tags = files
                .iter()
                .map(|file| css_tag(file, &pathto("index"), &checksums));
            assert_eq!(tags.filter(|tag| *tag == failure).count(), 1, "{conf_py}");
        }
        let scripts = lists("html_js_files = ['']\n").script_files;
        assert_eq!(
            js_tag(scripts.last().unwrap(), &pathto("index"), &checksums),
            Ok("<script></script>".to_string())
        );
    }

    #[test]
    fn default_checksums_match_oracle_blobs() {
        for (path, checksum) in [
            ("_static/pygments.css", "5ecbeea2"),
            ("_static/basic.css", "b08954a9"),
            ("_static/alabaster.css", "27fed22d"),
            ("_static/documentation_options.js", "5929fcd5"),
            ("_static/doctools.js", "fd6eb6e6"),
            ("_static/sphinx_highlight.js", "6ffebe34"),
        ] {
            let bytes = reference_file("core/docutils_snippets/docutils-0001", path);
            assert_eq!(crc32_hex(&bytes), checksum, "{path}");
        }
    }

    #[test]
    fn asset_lists_match_sphinx() {
        let section = units("asset_lists");
        let rows = section.as_array().unwrap();
        assert_eq!(rows.len(), 24);
        let mut mismatches = Vec::new();
        for row in rows {
            let conf_py = row["conf"].as_str().unwrap();
            let expected = |key: &str| row[key].as_array().unwrap().iter();
            let actual = lists(conf_py);
            // By field: assets are equal whatever their attributes' order.
            let css_files = actual.css_files.into_iter();
            let css_files: Vec<_> = css_files
                .map(|file| (file.filename, file.priority, file.attributes))
                .collect();
            let script_files = actual.script_files.into_iter();
            let script_files: Vec<_> = script_files
                .map(|file| (file.filename, file.priority, file.attributes))
                .collect();
            if css_files != expected("css_files").map(fields).collect::<Vec<_>>()
                || script_files != expected("script_files").map(fields).collect::<Vec<_>>()
                || actual.styles != expected("styles").map(text).collect::<Vec<_>>()
            {
                mismatches.push(format!(
                    "{conf_py}: {css_files:?} {script_files:?} {:?}",
                    actual.styles
                ));
            }
        }
        assert_eq!(mismatches, [""; 0]);

        let names = |files: &[CssFile]| -> Vec<(String, Priority)> {
            let files = files.iter();
            files
                .map(|file| (file.filename.clone(), file.priority.clone()))
                .collect()
        };
        let named = |files: &[(&str, i64)]| -> Vec<(String, Priority)> {
            let files = files.iter();
            files
                .map(|(name, priority)| (name.to_string(), (*priority).into()))
                .collect()
        };
        let default = lists("");
        assert_eq!(
            names(&default.css_files),
            named(&[
                ("_static/pygments.css", 200),
                ("_static/basic.css", 200),
                ("_static/alabaster.css", 200)
            ])
        );
        let scripts: Vec<_> = default
            .script_files
            .iter()
            .map(|file| (file.filename.as_str(), file.priority.clone()))
            .collect();
        assert_eq!(
            scripts,
            [
                ("_static/documentation_options.js", 200.into()),
                ("_static/doctools.js", 200.into()),
                ("_static/sphinx_highlight.js", 200.into())
            ]
        );
        assert_eq!(default.styles, ["basic.css", "alabaster.css"]);

        let mine = lists("html_style = 'mine.css'\n");
        assert_eq!(
            names(&mine.css_files),
            named(&[("_static/pygments.css", 200), ("_static/mine.css", 200)])
        );
        assert_eq!(mine.styles, ["mine.css"]);

        let none = lists("html_style = []\n");
        assert_eq!(
            names(&none.css_files),
            named(&[("_static/pygments.css", 200)])
        );
        assert!(none.styles.is_empty());

        let repeated = lists(
            "html_css_files = ['a.css', 'a.css', ('a.css', {'priority': 800}), \
             ('a.css', {'media': 'print'}), 'pygments.css']\n",
        );
        assert_eq!(
            repeated.css_files[3..],
            [
                css("_static/a.css", 800, &[]),
                css("_static/a.css", 800, &[("media", "print")]),
                css("_static/pygments.css", 800, &[]),
            ]
        );
    }

    /// Entries Sphinx 9.1.0 accepts and ends the build over later
    /// (`S5b/t11/shapes.out`): no asset.
    #[test]
    fn entries_sphinx_crashes_on_are_no_assets() {
        let default = lists("");
        for entry in [
            "(1, {})",
            "(None, {})",
            "('a', 'x')",
            "{'a': 1, 'b': 2}",
            "('a', {'priority': None})",
            "('a', {'priority': '1'})",
            "('a', {'media': True})",
            "('a', {'media': 9223372036854775808})",
            "('a', {'filename': 'x'})",
            "('a', {'self': 'x'})",
        ] {
            let lists = lists(&format!("html_css_files = [{entry}]\n"));
            assert_eq!(lists, default, "{entry}");
        }
        for value in ["None", "5"] {
            let lists = lists(&format!("html_css_files = {value}\n"));
            assert_eq!(lists, default, "{value}");
        }
        // `S5b/t11/fix1/probe.out`.
        for entry in [
            "(1, {})",
            "(True, {})",
            "(1.5, {})",
            "(['a'], {})",
            "('a', {'priority': None})",
            "('a', {'priority': (1,)})",
            "('a', {'defer': 5})",
            "('a', {'body': ['x']})",
            "(None, {'body': {}})",
            "(None, {'body': ('x', ([],))})",
        ] {
            let lists = lists(&format!("html_js_files = [{entry}]\n"));
            assert_eq!(lists, default, "{entry}");
        }
        for entry in ["(0, {})", "(False, {})", "([], {})", "('a', {'body': 5})"] {
            let lists = lists(&format!("html_css_files = [{entry}]\n"));
            assert_eq!(lists, default, "{entry}");
        }
    }

    /// The order of the links in Sphinx's page (`S5b/t11/fix1/probe.out`):
    /// `sorted` compares an `int` and a `float` by their exact values, and
    /// keeps the order of equal ones.
    #[test]
    fn priorities_sort_as_pythons_numbers() {
        let mixed = "[('a.css', {'priority': 9223372036854775807.0}), \
                     ('b.css', {'priority': 9223372036854775807}), \
                     ('c.css', {'priority': 9223372036854775809}), \
                     ('d.css', {'priority': 9223372036854775808}), \
                     ('e.css', {'priority': 1e300})]"
            .to_string();
        let with_a = |priority: &str| format!("[('b.css', {{'priority': {priority}}}), 'a.css']");
        const PYGMENTS: &str = "pygments.css";
        for (entries, expected) in [
            (with_a("199.5"), vec!["b.css", PYGMENTS, "a.css"]),
            (with_a("200.0"), vec![PYGMENTS, "b.css", "a.css"]),
            (with_a("-1.5"), vec!["b.css", PYGMENTS, "a.css"]),
            (with_a("True"), vec!["b.css", PYGMENTS, "a.css"]),
            (with_a("False"), vec!["b.css", PYGMENTS, "a.css"]),
            (
                mixed,
                vec![PYGMENTS, "b.css", "a.css", "d.css", "c.css", "e.css"],
            ),
        ] {
            let mut files =
                lists(&format!("html_style = []\nhtml_css_files = {entries}\n")).css_files;
            files.sort_by_key(|file| file.priority.clone());
            let names: Vec<&str> = files
                .iter()
                .map(|file| file.filename.strip_prefix("_static/").unwrap())
                .collect();
            assert_eq!(names, expected, "{entries}");
        }

        // An infinity and an `int` past every `float`, which the reader of
        // `conf.py` does not evaluate (`S5b/t11/fix1/order.out`).
        let float = |value| Priority::of(PyLiteral::Float(value)).unwrap();
        assert!(float(f64::NEG_INFINITY) < float(-1e300));
        assert!(float(f64::NEG_INFINITY) < Priority::from(i64::MIN));
        assert!(float(f64::INFINITY) > float(1e300));
        let long = PyLiteral::BigInt(format!("1{}", "0".repeat(400)));
        let long = Priority::of(long).unwrap();
        assert!(long > float(1e300) && long < float(f64::INFINITY));
        // Negative ones, and the two zeros.
        assert!(float(-1.5) < Priority::from(-1));
        assert!(float(-1.5) > Priority::from(-2));
        assert!(float(-1.5) < float(-1.25));
        assert!(Priority::from(-10) < Priority::from(-9));
        assert!(float(-0.0) == Priority::from(0));
    }

    /// Each script of `html_js_files` as Sphinx's page holds it
    /// (`S5b/t11/fix1/probe.out`).
    #[test]
    fn scripts_without_a_file_match_sphinx() {
        let checksums = Checksums::new(Path::new("out"));
        for (entry, expected) in [
            ("(None, {'body': 5})", "<script>5</script>"),
            ("(None, {'body': 1.5})", "<script>1.5</script>"),
            ("(None, {'body': 1e16})", "<script>1e+16</script>"),
            ("(None, {'body': True})", "<script>True</script>"),
            ("(None, {'body': None})", "<script>None</script>"),
            (
                "(None, {'body': 9223372036854775808})",
                "<script>9223372036854775808</script>",
            ),
            ("(None, {'body': ('a', 1)})", "<script>('a', 1)</script>"),
            ("(None, {'body': '<b>&'})", "<script><b>&</script>"),
            ("(0, {})", "<script></script>"),
            ("('', {})", "<script></script>"),
            ("(None, {})", "<script></script>"),
            ("(False, {})", "<script></script>"),
            ("([], {})", "<script></script>"),
        ] {
            let scripts = lists(&format!("html_js_files = [{entry}]\n")).script_files;
            assert_eq!(scripts.len(), 4, "{entry}");
            assert_eq!(
                js_tag(&scripts[3], &pathto("index"), &checksums),
                Ok(expected.to_string()),
                "{entry}"
            );
        }
    }

    /// A file below a file (`S5b/t11/fix1/probe.out`). Windows, and Python
    /// there, reports it as missing.
    #[cfg(unix)]
    #[test]
    fn a_failed_read_has_pythons_text() {
        let out = output();
        let checksums = Checksums::new(out.path());
        let files = lists("html_css_files = ['extra.css/b.css']\n").css_files;
        assert_eq!(
            css_tag(files.last().unwrap(), &pathto("index"), &checksums),
            Err("NotADirectoryError(20, 'Not a directory')".to_string())
        );
        for (errno, expected) in [
            (1, "PermissionError(1, 'Operation not permitted')"),
            (13, "PermissionError(13, 'Permission denied')"),
        ] {
            let error = std::io::Error::from_raw_os_error(errno);
            assert_eq!(read_error(&error), expected);
        }
    }

    #[test]
    fn html_static_files_assets_sort_as_the_reference_page() {
        const CASE: &str = "core/html_projects/html_static_files";
        let mut lists = lists(include_str!(
            "../../tests/fixtures/html_static_files/conf.py"
        ));
        lists.css_files.sort_by_key(|file| file.priority.clone());
        lists.script_files.sort_by_key(|file| file.priority.clone());
        let out = tempfile::tempdir().unwrap();
        let checksums = Checksums::new(out.path());
        let styles = lists.css_files.iter().map(|file| &file.filename);
        let scripts = lists.script_files.iter().map(|file| &file.filename);
        for filename in styles.chain(scripts) {
            if !filename.is_empty() && !filename.contains("://") {
                record_reference(&checksums, CASE, filename);
            }
        }
        let styles = lists.css_files.iter();
        let styles = styles.map(|file| css_tag(file, &pathto("index"), &checksums));
        let scripts = lists.script_files.iter();
        let scripts = scripts.map(|file| js_tag(file, &pathto("index"), &checksums));
        let tags: Vec<String> = styles.chain(scripts).map(Result::unwrap).collect();
        assert_eq!(tags.len(), 15);

        let page = String::from_utf8(reference_file(CASE, "index.html")).unwrap();
        let mut offset = 0;
        for tag in &tags {
            let at = page[offset..].find(tag.as_str());
            offset += at.unwrap_or_else(|| panic!("{tag} is not in order")) + tag.len();
        }
        for tag in &tags {
            let local = tag.contains("\"_static/");
            assert_eq!(tag.contains("?v="), local, "{tag}");
        }
        assert!(tags.contains(&r#"<script>var inlineFixture = "<1 & 2>";</script>"#.to_string()));
    }

    /// The number of `css_tag` and `js_tag` calls of a case, each replayed.
    fn replay_tag_calls(case: &CapturedCase, mismatches: &mut Vec<String>) -> usize {
        let out = tempfile::tempdir().unwrap();
        let checksums = Checksums::new(out.path());
        let mut recorded = std::collections::BTreeSet::new();
        let mut calls = 0;
        for page in &case.pages {
            for call in &page.calls {
                let kind = match call["fn"].as_str().unwrap() {
                    "css_tag" => "css",
                    "js_tag" => "js",
                    _ => continue,
                };
                calls += 1;
                assert_eq!(call["kwargs"]["items"], serde_json::json!([]), "{call}");
                let [asset] = call["args"].as_array().unwrap().as_slice() else {
                    panic!("{call}");
                };
                assert_eq!(asset["__py__"], kind, "{call}");
                let filename = asset["filename"].as_str().unwrap();
                if filename.starts_with("_static/") && recorded.insert(filename) {
                    record_reference(&checksums, &case.case, filename);
                }
                let actual = tag(kind, asset, &page.pagename, &checksums);
                if actual != Ok(text(&call["result"])) {
                    mismatches.push(format!("{} {call}: {actual:?}", case.case));
                }
            }
        }
        calls
    }

    #[test]
    fn captured_tag_calls_replay() {
        // The seventeenth case is no case of the oracle.
        let cases = capture().cases.iter();
        let cases: Vec<_> = cases
            .filter(|case| case.case.starts_with("core/"))
            .collect();
        assert_eq!(cases.len(), 16);
        let mut mismatches = Vec::new();
        let mut calls = 0;
        for case in cases {
            calls += replay_tag_calls(case, &mut mismatches);
        }
        assert!(calls > 0);
        assert_eq!(mismatches, [""; 0]);
    }

    /// What `layout.html` reads of an asset, and what a function of the
    /// page gets it back as.
    #[test]
    fn a_template_reads_an_asset_as_an_object() {
        use crate::html::jinja::loader::SphinxLoader;
        use crate::html::jinja::CompatEnv;

        let loader = SphinxLoader::new(Vec::new(), Vec::new());
        let env = CompatEnv::new(Arc::new(loader));
        let mut style = css("_static/a.css", 150, &[("title", "T")]);
        style
            .attributes
            .push(("media".to_string(), PyLiteral::None));
        let value = Value::from_object(style.clone());
        assert_eq!(value.downcast_object_ref::<CssFile>(), Some(&style));
        let script = Value::from_object(js("", &[("body", "x")]));
        let source = "{{ css.filename }} {{ css|attr('priority') + 1 }} \
                      {% for name, value in css.attributes.items() %}{{ name }}={{ value }};\
                      {% endfor %} {{ js.filename|length }} {{ js['attributes'] }} \
                      {{ css.nope is defined }} {% if css %}true{% endif %}";
        let context = minijinja::context! { css => value, js => script };
        assert_eq!(
            env.render_string(source, context).unwrap().text,
            "_static/a.css 151 rel=stylesheet;type=text/css;title=T;media=None; \
             0 {'body': 'x'} False true"
        );
    }

    /// An asset in the output itself is its Python text
    /// (`S5b/t11/fix1/objects.out`).
    #[test]
    fn a_template_prints_an_asset_as_python_does() {
        use crate::html::jinja::loader::SphinxLoader;
        use crate::html::jinja::CompatEnv;

        let env = CompatEnv::new(Arc::new(SphinxLoader::new(Vec::new(), Vec::new())));
        let print = |asset: Value| {
            let source = "{{ asset }}|{{ asset ~ '' }}|{{ asset.priority }}|{{ asset.attributes }}";
            env.render_string(source, minijinja::context! { asset })
                .unwrap()
                .text
        };
        let lists = lists(
            "html_css_files = ['a.css', ('b.css', {'title': \"it's\", 'media': None, \
             'priority': 199.5}), ('https://x.example/c.css', {'rel': 'alternate \"x\"', \
             'data-n': 'é\\n', 'priority': True})]\n\
             html_js_files = ['a.js', ('b.js', {'defer': 'defer', \
             'priority': 99999999999999999999}), (None, {'body': 'x = \"1\";', 'id': None}), \
             (0, {'body': 5}), (None, {'body': ('a', 1.0)})]\n",
        );
        let styles = lists.css_files[3..].iter().cloned().map(Value::from_object);
        let scripts = lists.script_files[3..].iter().cloned();
        let texts: Vec<String> = styles
            .chain(scripts.map(Value::from_object))
            .map(print)
            .collect();
        let expected = [
            (
                "_CascadingStyleSheet('_static/a.css', priority=800, rel='stylesheet', \
                 type='text/css')",
                "800|{'rel': 'stylesheet', 'type': 'text/css'}",
            ),
            (
                "_CascadingStyleSheet('_static/b.css', priority=199.5, rel='stylesheet', \
                 type='text/css', title=\"it's\", media=None)",
                "199.5|{'rel': 'stylesheet', 'type': 'text/css', 'title': \"it's\", 'media': None}",
            ),
            (
                "_CascadingStyleSheet('https://x.example/c.css', priority=True, \
                 rel='alternate \"x\"', type='text/css', data-n='é\\n')",
                "True|{'rel': 'alternate \"x\"', 'type': 'text/css', 'data-n': 'é\\n'}",
            ),
            ("_JavaScript('_static/a.js', priority=800)", "800|{}"),
            (
                "_JavaScript('_static/b.js', priority=99999999999999999999, defer='defer')",
                "99999999999999999999|{'defer': 'defer'}",
            ),
            (
                "_JavaScript('', priority=800, body='x = \"1\";', id=None)",
                "800|{'body': 'x = \"1\";', 'id': None}",
            ),
            ("_JavaScript('', priority=800, body=5)", "800|{'body': 5}"),
            (
                "_JavaScript('', priority=800, body=('a', 1.0))",
                "800|{'body': ('a', 1.0)}",
            ),
        ]
        .map(|(text, fields)| format!("{text}|{text}|{fields}"));
        assert_eq!(texts, expected);
    }

    #[test]
    fn checksums_are_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Checksums>();
    }

    // oracle: `S5b/plan5b2/probes/p06_mathjax.out`, `p06_c8.out`.
    #[test]
    fn a_tag_attribute_that_is_no_str_fails_its_tag() {
        const URL: &str = "https://cdn.jsdelivr.net/npm/mathjax@4/tex-mml-chtml.js";
        let out = tempfile::tempdir().unwrap();
        let checksums = Checksums::new(out.path());
        let pathto = |uri: &str, _: bool| uri.to_string();
        let owned = |attributes: &[(&str, PyLiteral)]| -> Attributes {
            let attributes = attributes.iter();
            attributes
                .map(|(name, value)| (name.to_string(), value.clone()))
                .collect()
        };
        let tag = |filename: &str, attributes: &[(&str, PyLiteral)]| {
            let file = JsFile {
                filename: filename.to_string(),
                priority: 500.into(),
                attributes: owned(attributes),
            };
            js_tag(&file, &pathto, &checksums)
        };
        let failure =
            |name: &str| format!("AttributeError(\"'{name}' object has no attribute 'replace'\")");
        let defer = || ("defer", s("defer"));

        for (name, value, expected) in [
            ("data-n", i(1), "int"),
            ("defer", PyLiteral::Bool(true), "bool"),
            ("x", PyLiteral::Float(1.5), "float"),
            ("x", l([s("l")]), "list"),
            ("x", d([("k", s("v"))]), "dict"),
            ("x", t([s("t")]), "tuple"),
            ("x", big("9223372036854775808"), "int"),
        ] {
            let found = tag(URL, &[(name, value), ("id", s("y"))]);
            assert_eq!(found, Err(failure(expected)), "{name}");
        }
        // The first of two counts, in the order they were added.
        let two = [("b", i(1)), ("a", PyLiteral::Bool(true))];
        assert_eq!(tag(URL, &two), Err(failure("int")));

        for (attributes, expected) in [
            // A body beside a file is not printed.
            (&[("body", i(1)), defer()][..], "defer=\"defer\""),
            (
                &[
                    ("integrity", s("sha384-x")),
                    ("crossorigin", s("anonymous")),
                    defer(),
                ],
                "crossorigin=\"anonymous\" defer=\"defer\" integrity=\"sha384-x\"",
            ),
            (
                &[("data-x", s("a\"b<c>&'d")), defer()],
                "data-x=\"a&quot;b&lt;c&gt;&amp;&#x27;d\" defer=\"defer\"",
            ),
            (
                &[("nomodule", PyLiteral::None), ("id", s("")), defer()],
                "defer=\"defer\" id=\"\"",
            ),
        ] {
            let expected = format!("<script {expected} src=\"{URL}\"></script>");
            assert_eq!(tag(URL, attributes), Ok(expected));
        }
        let config = "window.MathJax = {\"three\": 3}";
        assert_eq!(
            tag("", &[("body", s(config))]),
            Ok(format!("<script>{config}</script>"))
        );

        let style = CssFile {
            filename: URL.to_string(),
            priority: 500.into(),
            attributes: owned(&[("title", i(1))]),
        };
        assert_eq!(css_tag(&style, &pathto, &checksums), Err(failure("int")));
    }
}
