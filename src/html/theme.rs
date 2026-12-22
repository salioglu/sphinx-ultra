//! The HTML themes: which names exist, what their configuration files say
//! and which options a build gives their templates (`sphinx/theming.py`).
//! The rows of the `theme.conf` reader and the merged themes are pinned
//! against CPython 3.12.2, Sphinx 9.1.0 and alabaster 1.0.0.

use super::pytext::PyLiteral;
use crate::utils::{py_isspace, py_repr_str};
use crate::vendored;

/// The themes whose files are embedded, each with its directory below
/// `vendor/`.
pub(crate) const VENDORED_THEMES: [(&str, &str); 2] = [
    ("alabaster", "alabaster-1.0.0"),
    ("basic", "sphinx-9.1.0/themes/basic"),
];

/// The themes Sphinx 9.1.0 ships that are not embedded.
pub(crate) const SPHINX_ONLY_THEMES: [&str; 12] = [
    "agogo",
    "bizstyle",
    "classic",
    "default",
    "epub",
    "haiku",
    "nature",
    "nonav",
    "pyramid",
    "scrolls",
    "sphinxdoc",
    "traditional",
];

/// A theme merged with the themes it inherits from.
#[derive(Debug, Clone)]
pub(crate) struct Theme {
    pub(crate) name: String,
    /// The directories below `vendor/`: this theme's, then its parents'.
    pub(crate) dirs: Vec<&'static str>,
    pub(crate) stylesheets: Vec<String>,
    pub(crate) sidebar_templates: Vec<String>,
    pub(crate) pygments_style_default: Option<String>,
    pub(crate) pygments_style_dark: Option<String>,
    /// The base theme's options first, each with its most derived value.
    pub(crate) options: Vec<(String, PyLiteral)>,
}

pub(crate) enum ThemeLookup {
    Found(Theme),
    /// One of [`SPHINX_ONLY_THEMES`].
    NotPorted,
    Unknown,
}

/// The theme called `name`, matched case-sensitively as Sphinx does.
///
/// # Panics
///
/// When an embedded configuration file cannot be read: a defect of the
/// vendored files, which no input of a build can cause.
pub(crate) fn load_theme(name: &str) -> ThemeLookup {
    if SPHINX_ONLY_THEMES.contains(&name) {
        return ThemeLookup::NotPorted;
    }
    let Some(dir) = vendored_dir(name) else {
        return ThemeLookup::Unknown;
    };
    let theme = load_with_ancestors(name, dir);
    ThemeLookup::Found(theme.unwrap_or_else(|error| panic!("the vendored theme {name}: {error}")))
}

/// The text of the `ThemeError` for a name no theme has
/// (`SP/sphinx/theming.py:258`).
pub(crate) fn no_theme_message(name: &str) -> String {
    format!(
        "no theme named {} found (missing theme.toml?)",
        py_repr_str(name)
    )
}

/// The NOTICE for a theme [`load_theme`] does not know, the name as the
/// configuration gives it: Sphinx may find the theme where this crate does
/// not look, and [`no_theme_message`] does not say so. It ends with the way
/// out: `-D`, or for the native subcommand (`native`), which takes no `-D`,
/// the configuration file.
pub(crate) fn theme_not_rendered(name: &str, native: bool) -> String {
    let way_out = if native {
        "set html_theme to alabaster in the configuration file"
    } else {
        "build with -D html_theme=alabaster"
    };
    format!(
        "html_theme '{name}': sphinx-ultra renders only the themes alabaster and basic; a theme \
         installed as a Python package or found through html_theme_path is not loaded; {way_out} \
         to use a built-in theme"
    )
}

/// The NOTICE lines about the theme `name` and what [`load_theme`] says of
/// it, in the order they print. `theme_path` is whether `html_theme_path`
/// is set. A theme that is not ported has none of its own: its error says
/// so.
pub(crate) fn theme_notices(
    name: &str,
    lookup: &ThemeLookup,
    theme_path: bool,
    native: bool,
) -> Vec<String> {
    let mut notices = Vec::new();
    if theme_path {
        let mut text = "html_theme_path is not read by sphinx-ultra".to_string();
        if let ThemeLookup::Found(theme) = lookup {
            text += &format!(": the theme {} is built in", py_repr_str(&theme.name));
        }
        notices.push(text);
    }
    if matches!(lookup, ThemeLookup::Unknown) {
        notices.push(theme_not_rendered(name, native));
    }
    notices
}

impl Theme {
    /// `Theme.__init__` (`SP/sphinx/theming.py:64-92`) over the
    /// configurations of a theme and its ancestors, the theme's own first.
    fn merged(name: &str, dirs: Vec<&'static str>, configs: Vec<ThemeConfig>) -> Theme {
        let mut theme = Theme {
            name: name.to_string(),
            dirs,
            stylesheets: Vec::new(),
            sidebar_templates: Vec::new(),
            pygments_style_default: None,
            pygments_style_dark: None,
            options: Vec::new(),
        };
        for config in configs.into_iter().rev() {
            for (key, value) in config.options {
                set(&mut theme.options, key, value);
            }
            if let Some(stylesheets) = config.stylesheets {
                theme.stylesheets = stylesheets;
            }
            if let Some(sidebar_templates) = config.sidebar_templates {
                theme.sidebar_templates = sidebar_templates;
            }
            if config.pygments_style_default.is_some() {
                theme.pygments_style_default = config.pygments_style_default;
            }
            if config.pygments_style_dark.is_some() {
                theme.pygments_style_dark = config.pygments_style_dark;
            }
        }
        theme
    }

    /// `Theme.get_options` (`SP/sphinx/theming.py:131-143`): the options in
    /// the theme's order with the overrides in place, and one record text
    /// per override that names no option, in override order.
    pub(crate) fn get_options(
        &self,
        overrides: &[(String, PyLiteral)],
    ) -> (Vec<(String, PyLiteral)>, Vec<String>) {
        let mut options = self.options.clone();
        let mut records = Vec::new();
        for (name, value) in overrides {
            match options.iter_mut().find(|(key, _)| key == name) {
                Some(option) => option.1 = value.clone(),
                None => records.push(format!(
                    "unsupported theme option {} given",
                    py_repr_str(name)
                )),
            }
        }
        (options, records)
    }
}

/// A Python `dict` with string keys: entries in the order they were added.
type Dict<T> = Vec<(String, T)>;

fn vendored_dir(name: &str) -> Option<&'static str> {
    let mut themes = VENDORED_THEMES.iter();
    themes
        .find(|(theme, _)| *theme == name)
        .map(|(_, dir)| *dir)
}

/// `dict[key] = value`: a known key keeps its position.
fn set<T>(dict: &mut Dict<T>, key: String, value: T) {
    match dict.iter_mut().find(|(known, _)| *known == key) {
        Some(entry) => entry.1 = value,
        None => dict.push((key, value)),
    }
}

/// The value of `key`, taken out of the options of a section or table.
fn take<T>(dict: &mut Dict<T>, key: &str) -> Option<T> {
    let index = dict.iter().position(|(known, _)| known == key)?;
    Some(dict.remove(index).1)
}

/// What one theme's configuration file sets (`_ConfigFile`), and the theme
/// it inherits from.
struct ThemeConfig {
    inherit: String,
    stylesheets: Option<Vec<String>>,
    sidebar_templates: Option<Vec<String>>,
    pygments_style_default: Option<String>,
    pygments_style_dark: Option<String>,
    options: Vec<(String, PyLiteral)>,
}

/// `_load_theme_with_ancestors` (`SP/sphinx/theming.py:278-317`).
fn load_with_ancestors(name: &str, dir: &'static str) -> Result<Theme, String> {
    let mut dirs = Vec::new();
    let mut configs = Vec::new();
    let mut dir = dir;
    for _ in 0..10 {
        let config = load_config(dir)?;
        let inherit = config.inherit.clone();
        dirs.push(dir);
        configs.push(config);
        if inherit == "none" {
            return Ok(Theme::merged(name, dirs, configs));
        }
        dir = vendored_dir(&inherit)
            .ok_or_else(|| format!("{dir} inherits from {inherit}, which is not vendored"))?;
    }
    Err("too many ancestors".to_string())
}

/// The configuration file of the theme in `dir`: `theme.toml`, or
/// `theme.conf` when there is none.
fn load_config(dir: &str) -> Result<ThemeConfig, String> {
    if let Some(text) = vendored::text(&format!("{dir}/theme.toml")) {
        convert_theme_toml(read_theme_toml(text)?)
    } else if let Some(text) = vendored::text(&format!("{dir}/theme.conf")) {
        convert_theme_conf(&read_theme_conf(text)?)
    } else {
        Err(format!("no theme configuration file found in {dir}"))
    }
}

/// `_convert_theme_conf` (`SP/sphinx/theming.py:425-451`).
fn convert_theme_conf(conf: &ThemeConf) -> Result<ThemeConfig, String> {
    let mut theme = conf
        .items("theme")
        .ok_or("theme.conf has no [theme] section")?;
    let list = |value: Option<String>| {
        let value = value.filter(|value| !value.is_empty())?;
        Some(
            value
                .split(',')
                .map(|item| strip(item).to_string())
                .collect(),
        )
    };
    let options = conf.items("options").unwrap_or_default().into_iter();
    Ok(ThemeConfig {
        inherit: take(&mut theme, "inherit")
            .filter(|inherit| !inherit.is_empty())
            .ok_or("theme.conf sets no theme.inherit")?,
        stylesheets: list(take(&mut theme, "stylesheet")),
        sidebar_templates: list(take(&mut theme, "sidebars")),
        pygments_style_default: take(&mut theme, "pygments_style"),
        pygments_style_dark: take(&mut theme, "pygments_dark_style"),
        options: options
            .map(|(key, value)| (key, PyLiteral::Str(value)))
            .collect(),
    })
}

/// `_convert_theme_toml` (`SP/sphinx/theming.py:382-407`).
fn convert_theme_toml(mut tables: Dict<Dict<TomlValue>>) -> Result<ThemeConfig, String> {
    let mut theme = take(&mut tables, "theme").ok_or("theme.toml has no [theme] table")?;
    let inherit = match take(&mut theme, "inherit") {
        Some(TomlValue::Str(inherit)) if !inherit.is_empty() => inherit,
        _ => return Err("theme.toml sets no theme.inherit".to_string()),
    };
    let mut list = |key: &str| match take(&mut theme, key) {
        None => Ok(None),
        Some(TomlValue::Array(items)) => Ok(Some(items)),
        Some(_) => Err(format!("theme.{key} of theme.toml is not an array")),
    };
    let stylesheets = list("stylesheets")?;
    let sidebar_templates = list("sidebars")?;
    let mut styles = match take(&mut theme, "pygments_style") {
        None => Vec::new(),
        Some(TomlValue::Table(styles)) => styles,
        Some(_) => return Err("theme.pygments_style of theme.toml is not a table".to_string()),
    };
    let options = take(&mut tables, "options").unwrap_or_default().into_iter();
    Ok(ThemeConfig {
        inherit,
        stylesheets,
        sidebar_templates,
        pygments_style_default: take(&mut styles, "default"),
        pygments_style_dark: take(&mut styles, "dark"),
        options: options
            .map(|(key, value)| (key, value.into_literal()))
            .collect(),
    })
}

/// The sections of a `theme.conf`, without the values of `[DEFAULT]` that
/// every section shows.
struct ThemeConf {
    defaults: Dict<String>,
    sections: Dict<Dict<String>>,
}

impl ThemeConf {
    /// `RawConfigParser.items(section)`: the options of `[DEFAULT]` first,
    /// then the section's; `None` without the section.
    fn items(&self, section: &str) -> Option<Dict<String>> {
        let (_, options) = self.sections.iter().find(|(name, _)| name == section)?;
        let mut items = self.defaults.clone();
        for (key, value) in options {
            set(&mut items, key.clone(), value.clone());
        }
        Some(items)
    }
}

/// `str.strip()`.
fn strip(text: &str) -> &str {
    text.trim_matches(py_isspace)
}

/// `RawConfigParser().read_string(text)` (`RawConfigParser._read`, CPython
/// 3.12.2 `Lib/configparser.py:974-1094`). An error starts with the name of
/// Python's exception.
fn read_theme_conf(text: &str) -> Result<ThemeConf, String> {
    const DEFAULT: &str = "DEFAULT";
    // Every section with the lines of its values, `[DEFAULT]` the first.
    let mut sections: Dict<Dict<Vec<&str>>> = vec![(DEFAULT.to_string(), Vec::new())];
    // The section the lines belong to, and whether a further line can
    // continue the last option that was read.
    let mut current: Option<usize> = None;
    let mut continues = false;
    let mut indent = 0;
    let mut parsing_error = None;
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        let value = strip(line);
        if value.starts_with(['#', ';']) {
            continue;
        }
        let line_indent = line.chars().take_while(|c| py_isspace(*c)).count();
        if let Some(section) = current.filter(|_| continues) {
            if value.is_empty() || line_indent > indent {
                if let Some((_, lines)) = sections[section].1.last_mut() {
                    lines.push(value);
                }
                continue;
            }
        }
        if value.is_empty() {
            continue;
        }
        indent = line_indent;
        if let Some(name) = section_name(value) {
            let known = sections.iter().position(|(section, _)| section == name);
            current = match known {
                Some(section) if name == DEFAULT => Some(section),
                Some(_) => {
                    return Err(format!(
                        "DuplicateSectionError: line {number}: section {name:?} already exists"
                    ))
                }
                None => {
                    sections.push((name.to_string(), Vec::new()));
                    Some(sections.len() - 1)
                }
            };
            continues = false;
            continue;
        }
        let Some(section) = current else {
            return Err(format!(
                "MissingSectionHeaderError: line {number}: {value:?} before any section header"
            ));
        };
        let parse_error = || format!("ParsingError: line {number}: {value:?}");
        // Python reads on after a line that is no option: a duplicate below
        // it is the error it raises.
        let Some((option, first_line)) = value.split_once(['=', ':']) else {
            parsing_error.get_or_insert_with(parse_error);
            continue;
        };
        let option = strip(option).to_lowercase();
        if option.is_empty() {
            parsing_error.get_or_insert_with(parse_error);
        }
        let (name, options) = &mut sections[section];
        if options.iter().any(|(known, _)| *known == option) {
            return Err(format!(
                "DuplicateOptionError: line {number}: option {option:?} in section {name:?} \
                 already exists"
            ));
        }
        continues = !option.is_empty();
        options.push((option, vec![strip(first_line)]));
    }
    if let Some(error) = parsing_error {
        return Err(error);
    }

    let join = |options: Dict<Vec<&str>>| -> Dict<String> {
        let options = options.into_iter();
        options
            .map(|(key, lines)| {
                (
                    key,
                    lines.join("\n").trim_end_matches(py_isspace).to_string(),
                )
            })
            .collect()
    };
    let mut sections = sections.into_iter();
    let defaults = sections.next().map(|(_, options)| join(options));
    Ok(ThemeConf {
        defaults: defaults.unwrap_or_default(),
        sections: sections
            .map(|(name, options)| (name, join(options)))
            .collect(),
    })
}

/// The name in a section header: `RawConfigParser.SECTCRE`,
/// `\[(?P<header>.+)\]`, matched at the start of the line.
fn section_name(line: &str) -> Option<&str> {
    let (name, _) = line.strip_prefix('[')?.rsplit_once(']')?;
    (!name.is_empty()).then_some(name)
}

#[derive(Debug, Clone, PartialEq)]
enum TomlValue {
    Str(String),
    Array(Vec<String>),
    Table(Dict<String>),
}

impl TomlValue {
    fn into_literal(self) -> PyLiteral {
        match self {
            TomlValue::Str(text) => PyLiteral::Str(text),
            TomlValue::Array(items) => {
                PyLiteral::List(items.into_iter().map(PyLiteral::Str).collect())
            }
            TomlValue::Table(items) => {
                let items = items.into_iter();
                PyLiteral::Dict(
                    items
                        .map(|(key, value)| (key, PyLiteral::Str(value)))
                        .collect(),
                )
            }
        }
    }
}

/// Reads the part of TOML that `sphinx-9.1.0/themes/basic/theme.toml` uses:
/// blank lines, `[name]`, and keys whose value is a string without a
/// backslash, an array of such strings, or an inline table of them.
/// Everything else, a comment included, is an error that names its line.
fn read_theme_toml(text: &str) -> Result<Dict<Dict<TomlValue>>, String> {
    let mut reader = TomlReader {
        rest: text,
        line: 1,
    };
    let mut tables: Dict<Dict<TomlValue>> = Vec::new();
    loop {
        reader.skip_blank_lines();
        if reader.rest.is_empty() {
            return Ok(tables);
        }
        if reader.eat('[') {
            let name = reader.key()?;
            reader.expect(']')?;
            if tables.iter().any(|(known, _)| *known == name) {
                return Err(reader.error("a table that exists"));
            }
            tables.push((name, Vec::new()));
        } else {
            let key = reader.key()?;
            reader.expect('=')?;
            let value = reader.value()?;
            let Some((_, entries)) = tables.last_mut() else {
                return Err(reader.error("a key outside a table"));
            };
            if entries.iter().any(|(known, _)| *known == key) {
                return Err(reader.error("a key that exists"));
            }
            entries.push((key, value));
        }
        reader.end_of_line()?;
    }
}

struct TomlReader<'a> {
    rest: &'a str,
    /// The 1-based line `rest` starts in.
    line: usize,
}

impl TomlReader<'_> {
    fn error(&self, what: &str) -> String {
        format!("theme.toml line {}: {what}", self.line)
    }

    fn skip_spaces(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t']);
    }

    /// Moves past a line break, if one is next.
    fn eat_line_break(&mut self) -> bool {
        let rest = self.rest.strip_prefix("\r\n");
        let Some(rest) = rest.or_else(|| self.rest.strip_prefix('\n')) else {
            return false;
        };
        self.rest = rest;
        self.line += 1;
        true
    }

    fn skip_blank_lines(&mut self) {
        self.skip_spaces();
        while self.eat_line_break() {
            self.skip_spaces();
        }
    }

    /// Moves past `expected`, if it is next, and the spaces behind it.
    fn eat(&mut self, expected: char) -> bool {
        let Some(rest) = self.rest.strip_prefix(expected) else {
            return false;
        };
        self.rest = rest;
        self.skip_spaces();
        true
    }

    fn expect(&mut self, expected: char) -> Result<(), String> {
        if self.eat(expected) {
            Ok(())
        } else {
            Err(self.error(&format!("no '{expected}' where one belongs")))
        }
    }

    fn end_of_line(&mut self) -> Result<(), String> {
        if self.rest.is_empty() || self.eat_line_break() {
            Ok(())
        } else {
            Err(self.error("text behind the end of an entry"))
        }
    }

    /// A bare key and the spaces behind it.
    fn key(&mut self) -> Result<String, String> {
        let is_key = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
        let end = self.rest.find(|c| !is_key(c)).unwrap_or(self.rest.len());
        if end == 0 {
            return Err(self.error("no bare key where one belongs"));
        }
        let (key, rest) = self.rest.split_at(end);
        self.rest = rest;
        self.skip_spaces();
        Ok(key.to_string())
    }

    /// A string of one line without a backslash, and the spaces behind it.
    fn string(&mut self) -> Result<String, String> {
        let text = self.rest.strip_prefix('"').and_then(|rest| {
            let end = rest
                .find(|c: char| matches!(c, '"' | '\\') || (c != '\t' && c.is_ascii_control()))?;
            Some((&rest[..end], rest[end..].strip_prefix('"')?))
        });
        let Some((text, rest)) = text else {
            return Err(self.error("no plain \"string\" where one belongs"));
        };
        self.rest = rest;
        self.skip_spaces();
        Ok(text.to_string())
    }

    fn value(&mut self) -> Result<TomlValue, String> {
        if self.eat('[') {
            self.array().map(TomlValue::Array)
        } else if self.eat('{') {
            self.inline_table().map(TomlValue::Table)
        } else {
            self.string().map(TomlValue::Str)
        }
    }

    /// The strings behind a `[`, on any number of lines.
    fn array(&mut self) -> Result<Vec<String>, String> {
        let mut items = Vec::new();
        loop {
            self.skip_blank_lines();
            if self.eat(']') {
                return Ok(items);
            }
            items.push(self.string()?);
            self.skip_blank_lines();
            if !self.eat(',') {
                self.expect(']')?;
                return Ok(items);
            }
        }
    }

    /// The entries behind a `{`, on one line and without a trailing comma.
    fn inline_table(&mut self) -> Result<Dict<String>, String> {
        let mut entries: Dict<String> = Vec::new();
        loop {
            let key = self.key()?;
            self.expect('=')?;
            let value = self.string()?;
            if entries.iter().any(|(known, _)| *known == key) {
                return Err(self.error("a key that exists"));
            }
            entries.push((key, value));
            if !self.eat(',') {
                self.expect('}')?;
                return Ok(entries);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::jinja::capture::capture;

    type Pairs<'a> = &'a [(&'a str, &'a str)];

    fn owned(pairs: Pairs) -> Vec<(String, String)> {
        let pairs = pairs.iter();
        pairs
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn text(value: &str) -> PyLiteral {
        PyLiteral::Str(value.to_string())
    }

    fn found(name: &str) -> Theme {
        match load_theme(name) {
            ThemeLookup::Found(theme) => theme,
            _ => panic!("{name} is not a vendored theme"),
        }
    }

    /// The nine options of `basic`, in its order.
    const BASIC_OPTIONS: Pairs = &[
        ("nosidebar", "false"),
        ("sidebarwidth", "230"),
        ("body_min_width", "360"),
        ("body_max_width", "800"),
        ("navigation_with_keys", "False"),
        ("enable_search_shortcuts", "True"),
        ("globaltoc_collapse", "true"),
        ("globaltoc_includehidden", "false"),
        ("globaltoc_maxdepth", ""),
    ];

    #[test]
    fn theme_conf_reader_matches_configparser() {
        let read: [(&str, &str, Pairs); 23] = [
            (
                "plain",
                "[options]\na = 1\nb = two words\n",
                &[("a", "1"), ("b", "two words")],
            ),
            (
                "lowercased_key",
                "[options]\nGray_1 = #444\n",
                &[("gray_1", "#444")],
            ),
            (
                "inline_hash_kept",
                "[options]\ngray = #444 ; not a comment\n",
                &[("gray", "#444 ; not a comment")],
            ),
            (
                "comment_lines",
                "[options]\n# hash comment\n; semicolon comment\na = 1\n",
                &[("a", "1")],
            ),
            (
                "indented_comment",
                "[options]\na = 1\n  # indented comment\nb = 2\n",
                &[("a", "1"), ("b", "2")],
            ),
            (
                "empty_value",
                "[options]\nempty =\nafter = x\n",
                &[("empty", ""), ("after", "x")],
            ),
            ("empty_value_nosp", "[options]\nempty=\n", &[("empty", "")]),
            (
                "colon_delimiter",
                "[options]\ncolon_key: value\n",
                &[("colon_key", "value")],
            ),
            (
                "first_delimiter",
                "[options]\nurl = http://x:1/a=b\n",
                &[("url", "http://x:1/a=b")],
            ),
            (
                "colon_then_equal",
                "[options]\nk : a = b\n",
                &[("k", "a = b")],
            ),
            (
                "spaces_stripped",
                "[options]\nspaced   =    padded value   \n",
                &[("spaced", "padded value")],
            ),
            (
                "continuation",
                "[options]\nmulti = first\n    second\n  third\nnext = n\n",
                &[("multi", "first\nsecond\nthird"), ("next", "n")],
            ),
            (
                "continuation_blank",
                "[options]\nmulti = first\n\n    second\nnext = n\n",
                &[("multi", "first\n\nsecond"), ("next", "n")],
            ),
            (
                "blank_between",
                "[options]\na = 1\n\nb = 2\n",
                &[("a", "1"), ("b", "2")],
            ),
            (
                "default_leaks",
                "[DEFAULT]\nleaked = from-default\n[options]\na = 1\n",
                &[("leaked", "from-default"), ("a", "1")],
            ),
            (
                "two_sections",
                "[theme]\ninherit = basic\n[options]\na = 1\n",
                &[("a", "1")],
            ),
            (
                "crlf",
                "[options]\r\na = 1\r\nb = 2\r\n",
                &[("a", "1"), ("b", "2")],
            ),
            ("tab_in_value", "[options]\na = x\ty\n", &[("a", "x\ty")]),
            (
                "unicode",
                "[options]\nname = café ☃\n",
                &[("name", "café ☃")],
            ),
            (
                "percent_raw",
                "[options]\nw = 100%\nx = %(a)s\n",
                &[("w", "100%"), ("x", "%(a)s")],
            ),
            (
                "leading_ws_key",
                "[options]\n  a = 1\nb = 2\n",
                &[("a", "1"), ("b", "2")],
            ),
            ("quoted_value", "[options]\na = \"q\"\n", &[("a", "\"q\"")]),
            ("no_trailing_newline", "[options]\na = 1", &[("a", "1")]),
        ];
        for (name, input, options) in read {
            let conf = read_theme_conf(input).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(conf.items("options"), Some(owned(options)), "{name}");
        }

        let without_the_section = [
            ("section_spaces", "[ options ]\na = 1\n"),
            ("no_options_section", "[theme]\ninherit = none\n"),
        ];
        for (name, input) in without_the_section {
            let conf = read_theme_conf(input).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(conf.items("options"), None, "{name}");
        }

        let rejected = [
            (
                "duplicate_option",
                "[options]\na = 1\na = 2\n",
                "DuplicateOptionError",
            ),
            (
                "duplicate_option_case",
                "[options]\na = 1\nA = 2\n",
                "DuplicateOptionError",
            ),
            (
                "duplicate_section",
                "[options]\na = 1\n[options]\nb = 2\n",
                "DuplicateSectionError",
            ),
            ("no_delimiter", "[options]\njustakey\n", "ParsingError"),
            ("no_section_header", "a = 1\n", "MissingSectionHeaderError"),
        ];
        for (name, input, exception) in rejected {
            let error = read_theme_conf(input).err();
            let error = error.unwrap_or_else(|| panic!("{name} is read"));
            assert!(error.starts_with(exception), "{name}: {error}");
        }
    }

    #[test]
    fn theme_toml_reader_parses_basic() {
        let source = vendored::text("sphinx-9.1.0/themes/basic/theme.toml").unwrap();
        let theme = [
            ("inherit", TomlValue::Str("none".to_string())),
            ("stylesheets", TomlValue::Array(strings(&["basic.css"]))),
            (
                "sidebars",
                TomlValue::Array(strings(&[
                    "localtoc.html",
                    "relations.html",
                    "sourcelink.html",
                    "searchbox.html",
                ])),
            ),
            (
                "pygments_style",
                TomlValue::Table(owned(&[("default", "none")])),
            ),
        ];
        let theme = theme.map(|(key, value)| (key.to_string(), value)).to_vec();
        let options = owned(BASIC_OPTIONS).into_iter();
        let options = options
            .map(|(key, value)| (key, TomlValue::Str(value)))
            .collect();
        assert_eq!(
            read_theme_toml(source),
            Ok(vec![
                ("theme".to_string(), theme),
                ("options".to_string(), options)
            ])
        );

        let rejected = [
            "x = 1",
            "x = true",
            "x = 'literal'",
            r#"x = """a""""#,
            r#"a.b = "c""#,
            "[[t]]",
            r#"x = "a\b""#,
            r#"x = "v" # c"#,
            "junk",
        ];
        for line in rejected {
            let error = read_theme_toml(line).unwrap_err();
            assert!(error.contains("line 1:"), "{line}: {error}");
            // The line is refused inside a table too, not for lack of one.
            let error = read_theme_toml(&format!("[t]\n{line}\n")).unwrap_err();
            assert!(error.contains("line 2:"), "{line}: {error}");
        }
    }

    #[test]
    fn vendored_themes_load() {
        let alabaster = found("alabaster");
        assert_eq!(alabaster.name, "alabaster");
        assert_eq!(
            alabaster.dirs,
            ["alabaster-1.0.0", "sphinx-9.1.0/themes/basic"]
        );
        assert_eq!(alabaster.stylesheets, ["basic.css", "alabaster.css"]);
        assert_eq!(
            alabaster.sidebar_templates,
            [
                "about.html",
                "searchfield.html",
                "navigation.html",
                "relations.html",
                "donate.html"
            ]
        );
        assert_eq!(
            alabaster.pygments_style_default.as_deref(),
            Some("alabaster.support.Alabaster")
        );
        assert_eq!(alabaster.pygments_style_dark, None);

        let basic = found("basic");
        assert_eq!(basic.name, "basic");
        assert_eq!(basic.dirs, ["sphinx-9.1.0/themes/basic"]);
        assert_eq!(basic.stylesheets, ["basic.css"]);
        assert_eq!(
            basic.sidebar_templates,
            [
                "localtoc.html",
                "relations.html",
                "sourcelink.html",
                "searchbox.html"
            ]
        );
        assert_eq!(basic.pygments_style_default.as_deref(), Some("none"));
        assert_eq!(basic.pygments_style_dark, None);

        for (theme, count) in [(&alabaster, 120), (&basic, 9)] {
            assert_eq!(theme.options.len(), count, "{}", theme.name);
            for (key, value) in &theme.options {
                assert!(matches!(value, PyLiteral::Str(_)), "{key}: {value:?}");
            }
        }

        let basic_options: Vec<_> = BASIC_OPTIONS
            .iter()
            .map(|(key, value)| (key.to_string(), text(value)))
            .collect();
        assert_eq!(basic.options, basic_options);
        for (index, (key, _)) in BASIC_OPTIONS.iter().enumerate() {
            assert_eq!(alabaster.options[index].0, *key);
        }
        for (index, key, value) in [
            (2, "body_min_width", "inherit"),
            (9, "analytics_id", ""),
            (31, "page_width", "940px"),
            (44, "gray_1", "#444"),
            (119, "code_highlight", "#FFC"),
        ] {
            assert_eq!(alabaster.options[index], (key.to_string(), text(value)));
        }
        let fonts =
            "'Consolas', 'Menlo', 'DejaVu Sans Mono', 'Bitstream Vera Sans Mono', monospace";
        assert!(alabaster
            .options
            .contains(&("code_font_family".to_string(), text(fonts))));
    }

    /// What a derived theme leaves unset is its base's; what it sets, an
    /// empty list too, replaces it (`Theme.__init__`,
    /// `SP/sphinx/theming.py:64-92`).
    // oracle: `scratch/final/fix-writestep/merged.out`.
    #[test]
    fn a_derived_theme_inherits_what_it_leaves_unset() {
        let config = |stylesheets: Option<&[&str]>, sidebars: Option<&[&str]>, styles: [_; 2]| {
            let [default, dark] = styles.map(|style: Option<&str>| style.map(String::from));
            ThemeConfig {
                inherit: String::new(),
                stylesheets: stylesheets.map(strings),
                sidebar_templates: sidebars.map(strings),
                pygments_style_default: default,
                pygments_style_dark: dark,
                options: Vec::new(),
            }
        };
        let base = || {
            let styles = [Some("tango"), Some("monokai")];
            config(Some(&["base.css"]), Some(&["base.html"]), styles)
        };
        let merged = |derived: Vec<ThemeConfig>| {
            let theme = Theme::merged("derived", Vec::new(), derived);
            (
                theme.stylesheets,
                theme.sidebar_templates,
                theme.pygments_style_default,
                theme.pygments_style_dark,
            )
        };
        let unset = || config(None, None, [None, None]);
        let inherited = merged(vec![base()]);
        assert_eq!(
            inherited,
            (
                strings(&["base.css"]),
                strings(&["base.html"]),
                Some("tango".to_string()),
                Some("monokai".to_string()),
            )
        );
        assert_eq!(merged(vec![unset(), base()]), inherited);
        assert_eq!(merged(vec![unset(), unset(), base()]), inherited);

        let derived = config(Some(&[]), None, [None, Some("vim")]);
        assert_eq!(
            merged(vec![derived, base()]),
            (
                Vec::new(),
                strings(&["base.html"]),
                Some("tango".to_string()),
                Some("vim".to_string()),
            )
        );
    }

    #[test]
    fn alabaster_options_in_order() {
        for (name, case) in [
            ("alabaster", "core/docutils_snippets/docutils-0001"),
            ("basic", "core/html_projects/html_static_files"),
        ] {
            let captured = capture().cases.iter().find(|entry| entry.case == case);
            let global = captured.unwrap().global["items"].as_array().unwrap();
            let expected: Vec<_> = global
                .iter()
                .filter_map(|item| {
                    let option = item[0].as_str().unwrap().strip_prefix("theme_")?;
                    let value = PyLiteral::from_py_json(&item[1]).unwrap();
                    Some((option.to_string(), value))
                })
                .collect();
            assert_eq!(found(name).options, expected, "{name}");
        }
    }

    #[test]
    fn get_options_applies_overrides_and_reports_unknown_keys() {
        let theme = found("alabaster");
        let links = PyLiteral::Dict(vec![
            ("b".to_string(), text("u1")),
            ("a".to_string(), text("u2")),
        ]);
        let overrides = [
            ("zzz", PyLiteral::Int(1)),
            ("page_width", text("1200px")),
            ("Nosidebar", PyLiteral::Bool(true)),
            ("nosidebar", PyLiteral::Bool(true)),
            ("it's", PyLiteral::Int(2)),
            ("extra_nav_links", links.clone()),
        ];
        let overrides = overrides.map(|(key, value)| (key.to_string(), value));
        let (options, records) = theme.get_options(&overrides);

        assert_eq!(options.len(), 120);
        assert_eq!(options[31], ("page_width".to_string(), text("1200px")));
        assert_eq!(options[0], ("nosidebar".to_string(), PyLiteral::Bool(true)));
        let mut expected = theme.options.clone();
        expected[0].1 = PyLiteral::Bool(true);
        expected[31].1 = text("1200px");
        let position = expected
            .iter()
            .position(|(key, _)| key == "extra_nav_links");
        expected[position.unwrap()].1 = links;
        assert_eq!(options, expected);
        assert_eq!(
            records,
            [
                "unsupported theme option 'zzz' given",
                "unsupported theme option 'Nosidebar' given",
                "unsupported theme option \"it's\" given",
            ]
        );

        assert_eq!(theme.get_options(&[]), (theme.options.clone(), Vec::new()));
    }

    #[test]
    fn load_theme_classifies_names() {
        for name in ["alabaster", "basic"] {
            assert_eq!(found(name).name, name);
        }
        for name in [
            "agogo",
            "bizstyle",
            "classic",
            "default",
            "epub",
            "haiku",
            "nature",
            "nonav",
            "pyramid",
            "scrolls",
            "sphinxdoc",
            "traditional",
        ] {
            assert!(matches!(load_theme(name), ThemeLookup::NotPorted), "{name}");
        }
        for name in ["nope", "", "Alabaster", "sphinx_rtd_theme"] {
            assert!(matches!(load_theme(name), ThemeLookup::Unknown), "{name:?}");
        }
    }

    #[test]
    fn no_theme_message_uses_python_repr() {
        for (name, message) in [
            ("nope", "no theme named 'nope' found (missing theme.toml?)"),
            (
                "it's",
                "no theme named \"it's\" found (missing theme.toml?)",
            ),
            (
                "a\"b'c",
                "no theme named 'a\"b\\'c' found (missing theme.toml?)",
            ),
        ] {
            assert_eq!(no_theme_message(name), message);
        }
    }

    #[test]
    fn theme_notices_follow_the_lookup_and_the_theme_path() {
        const PATH: &str = "html_theme_path is not read by sphinx-ultra";
        let built_in = |name: &str| vec![format!("{PATH}: the theme '{name}' is built in")];
        for native in [false, true] {
            let mine = theme_not_rendered("mine", native);
            let mut rows = vec![
                ("alabaster", vec![], built_in("alabaster")),
                ("basic", vec![], built_in("basic")),
                ("mine", vec![mine.clone()], vec![PATH.to_string(), mine]),
            ];
            // Their error says that they are not ported.
            rows.extend(SPHINX_ONLY_THEMES.map(|name| (name, vec![], vec![PATH.to_string()])));
            for (name, without_path, with_path) in rows {
                let lookup = load_theme(name);
                let notices = |theme_path| theme_notices(name, &lookup, theme_path, native);
                assert_eq!(notices(false), without_path, "{name}");
                assert_eq!(notices(true), with_path, "{name}");
            }
        }
    }

    #[test]
    fn the_notice_of_a_theme_not_rendered_gives_the_name_as_it_is() {
        for (native, hint) in [
            (false, "build with -D html_theme=alabaster"),
            (
                true,
                "set html_theme to alabaster in the configuration file",
            ),
        ] {
            for name in ["furo", "it's", "my theme", ""] {
                assert_eq!(
                    theme_not_rendered(name, native),
                    format!(
                        "html_theme '{name}': sphinx-ultra renders only the themes alabaster and \
                         basic; a theme installed as a Python package or found through \
                         html_theme_path is not loaded; {hint} to use a built-in theme"
                    )
                );
            }
        }
    }
}
