//! Pattern matching utilities for file filtering.
//!
//! This module provides glob-style pattern matching compatible with Sphinx's
//! include_patterns and exclude_patterns functionality. It implements the same
//! pattern translation and matching logic as Sphinx's util/matching.py.

use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Cache for compiled regex patterns
static PATTERN_CACHE: std::sync::LazyLock<Mutex<HashMap<String, Regex>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Translates shell-style glob pattern to regex pattern.
///
/// This implements the same logic as Sphinx's _translate_pattern function:
/// - ** matches everything, including directory separators
/// - * matches everything except a directory separator
/// - ? matches any single character except a directory separator
/// - [seq] matches any character in seq
/// - [!seq] matches any character not in seq (never a directory separator)
///
/// Based on Python's fnmatch.translate but with modifications for path handling.
/// A character class means what Python's `re` reads in Sphinx's
/// translation ([`PythonClass`]); one `re` rejects
/// ([`python_pattern_error`]) keeps Sphinx's text.
pub fn translate_pattern(pattern: &str) -> String {
    translate(pattern).0
}

/// The `re.error` message Python raises compiling Sphinx's translation of
/// `pattern` (`compile_matchers`, `SP/sphinx/util/matching.py:63-66`), if
/// it raises one: a character class with a range whose ends are out of
/// order, `bad character range z-a at position 1`, the position counted
/// in the translated expression. Nothing else in a translation can fail.
pub fn python_pattern_error(pattern: &str) -> Option<String> {
    translate(pattern).1
}

/// [`translate_pattern`] and [`python_pattern_error`] in one pass, which
/// counts the length of Sphinx's Python expression as it goes.
fn translate(pattern: &str) -> (String, Option<String>) {
    let mut regex_pattern = String::new();
    // The length, in characters, of Sphinx's expression so far.
    let mut python_len = 0;
    let mut error = None;
    let mut i = 0;
    let chars: Vec<char> = pattern.chars().collect();
    let n = chars.len();

    while i < n {
        let c = chars[i];
        match c {
            '*' => {
                if i + 1 < n && chars[i + 1] == '*' {
                    // ** matches everything, including '/'. Sphinx has no
                    // directory-boundary special case: a following '/' is an
                    // ordinary literal, so 'foo/**/bar' requires at least one
                    // intermediate path component.
                    regex_pattern.push_str(".*");
                    python_len += 2;
                    i += 2;
                } else {
                    // Single * - matches everything except directory separator
                    regex_pattern.push_str("[^/]*");
                    python_len += 5;
                    i += 1;
                }
            }
            '?' => {
                // ? matches any single character except directory separator
                regex_pattern.push_str("[^/]");
                python_len += 4;
                i += 1;
            }
            '[' => {
                // Character class: scan for the closing ']' like Sphinx,
                // skipping a leading '!' and then a leading ']' (a ']' in
                // first position is a literal member)
                let mut j = i + 1;
                if j < n && chars[j] == '!' {
                    j += 1;
                }
                if j < n && chars[j] == ']' {
                    j += 1;
                }
                while j < n && chars[j] != ']' {
                    j += 1;
                }
                if j >= n {
                    // No closing ], treat [ as literal
                    regex_pattern.push_str("\\[");
                    python_len += 2;
                    i += 1;
                } else {
                    // Valid character class.
                    // Sphinx semantics (sphinx/util/matching.py): backslashes
                    // in the class body are doubled (so '[\d]' is a literal
                    // backslash or 'd', never the digit class), only '[!...]'
                    // negates and never matches '/', and a leading '^' is an
                    // escaped literal character.
                    let body: String = chars[i + 1..j].iter().collect();
                    let mut stuff = body.replace('\\', "\\\\");
                    if let Some(rest) = stuff.strip_prefix('!') {
                        stuff = format!("^/{rest}");
                    } else if stuff.starts_with('^') {
                        stuff.insert(0, '\\');
                    }

                    match PythonClass::parse(&stuff) {
                        Ok(class) => regex_pattern.push_str(&class.to_regex()),
                        Err((message, offset)) => {
                            regex_pattern.push('[');
                            regex_pattern.push_str(&stuff);
                            regex_pattern.push(']');
                            error.get_or_insert(format!(
                                "{message} at position {}",
                                python_len + 1 + offset
                            ));
                        }
                    }
                    python_len += stuff.chars().count() + 2;
                    i = j + 1;
                }
            }
            _ => {
                // Escape regex special characters
                match c {
                    '\\' | '.' | '^' | '$' | '+' | '{' | '}' | '|' | '(' | ')' => {
                        regex_pattern.push('\\');
                        regex_pattern.push(c);
                    }
                    _ => {
                        regex_pattern.push(c);
                    }
                }
                // `re.escape` escapes `()[]{}?*+-|^$\.&~#`, whitespace
                // included.
                python_len += if "()[]{}?*+-|^$\\.&~# \t\n\r\x0b\x0c".contains(c) {
                    2
                } else {
                    1
                };
                i += 1;
            }
        }
    }

    // Anchor the pattern to match the entire string
    (format!("^{}$", regex_pattern), error)
}

/// One member of a [`PythonClass`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClassItem {
    Char(char),
    Range(char, char),
}

/// A character class of Sphinx's translation as Python's `re` reads it
/// (`re._parser._parse`, its `[` branch), from the class's text between
/// the `[` and the `]` Sphinx's translation closes it with: `^` first
/// negates; a `]` is a member while the class has none, and closes the
/// class once it has one (only after `[!`, which Sphinx turns into `^/`);
/// an escape (`\\`, the `\^` Sphinx writes for a leading `^`) is its
/// character; `a-b` is a range, and a `-` before the closing `]` a member;
/// `[`, `&&`, `~~`, `||` and `--` are members (Python only warns).
#[derive(Debug, Clone, PartialEq, Eq)]
struct PythonClass {
    negate: bool,
    items: Vec<ClassItem>,
    /// Text after a `]` that closed the class early, and the `]` Sphinx
    /// closed it with. Python reads it as an expression; it is matched as
    /// literal text, which it is unless it holds a regular-expression
    /// operator.
    rest: String,
}

impl PythonClass {
    /// Parses `stuff`, or fails with Python's `re.error` message and the
    /// offset in `stuff` of the item it names.
    fn parse(stuff: &str) -> Result<Self, (String, usize)> {
        let chars: Vec<char> = stuff.chars().collect();
        let negate = chars.first() == Some(&'^');
        let mut i = usize::from(negate);
        let mut items = Vec::new();
        // One member at `i`: its character and its source text.
        let member = |i: usize| -> (char, String) {
            match chars[i] {
                '\\' if i + 1 < chars.len() => (chars[i + 1], chars[i..i + 2].iter().collect()),
                c => (c, c.to_string()),
            }
        };
        while i < chars.len() {
            if chars[i] == ']' && !items.is_empty() {
                let rest: String = chars[i + 1..].iter().collect();
                return Ok(PythonClass {
                    negate,
                    items,
                    rest: format!("{rest}]"),
                });
            }
            let start = i;
            let (lo, this) = member(i);
            i += this.chars().count();
            if chars.get(i) != Some(&'-') {
                items.push(ClassItem::Char(lo));
                continue;
            }
            i += 1;
            if i >= chars.len() {
                // `-` before the closing `]`.
                items.push(ClassItem::Char(lo));
                items.push(ClassItem::Char('-'));
                break;
            }
            let (hi, that) = member(i);
            if hi < lo {
                return Err((format!("bad character range {this}-{that}"), start));
            }
            i += that.chars().count();
            items.push(ClassItem::Range(lo, hi));
        }
        Ok(PythonClass {
            negate,
            items,
            rest: String::new(),
        })
    }

    /// The class as a `regex` expression: every member that is
    /// punctuation `regex` reads in a class is escaped.
    fn to_regex(&self) -> String {
        let member = |c: char| {
            if "\\[]^-&~".contains(c) {
                format!("\\{c}")
            } else {
                c.to_string()
            }
        };
        let mut regex = String::from("[");
        if self.negate {
            regex.push('^');
        }
        for item in &self.items {
            match *item {
                ClassItem::Char(c) => regex.push_str(&member(c)),
                ClassItem::Range(lo, hi) => {
                    regex.push_str(&member(lo));
                    regex.push('-');
                    regex.push_str(&member(hi));
                }
            }
        }
        regex.push(']');
        regex.push_str(&regex::escape(&self.rest));
        regex
    }
}

/// Compiles a pattern into a regex, using cache for performance.
pub fn compile_pattern(pattern: &str) -> Result<Regex, regex::Error> {
    let mut cache = PATTERN_CACHE.lock().unwrap();

    if let Some(regex) = cache.get(pattern) {
        return Ok(regex.clone());
    }

    let regex_pattern = translate_pattern(pattern);
    let regex = Regex::new(&regex_pattern)?;
    cache.insert(pattern.to_string(), regex.clone());

    Ok(regex)
}

/// Tests if a name matches a glob pattern.
pub fn pattern_match(name: &str, pattern: &str) -> Result<bool, regex::Error> {
    let regex = compile_pattern(pattern)?;
    Ok(regex.is_match(name))
}

/// Filters a list of names by a glob pattern.
pub fn pattern_filter(names: &[String], pattern: &str) -> Result<Vec<String>, regex::Error> {
    let regex = compile_pattern(pattern)?;
    Ok(names
        .iter()
        .filter(|name| regex.is_match(name))
        .cloned()
        .collect())
}

/// Normalizes a path to use forward slashes for pattern matching.
/// This ensures consistent behavior across platforms.
pub fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// [`normalize_path`] in Unicode's NFC form, as Sphinx's
/// `get_matching_files` matches every relative path (`_unicode_nfc`,
/// `SP/sphinx/util/matching.py:144`, `:162`): a file name the file system
/// stores decomposed matches the pattern written composed.
fn nfc_path(path: &Path) -> String {
    use unicode_normalization::UnicodeNormalization;
    normalize_path(path).nfc().collect()
}

/// Gets matching files from a directory using include and exclude patterns.
///
/// This function implements the same logic as Sphinx's get_matching_files:
/// - Only files matching some pattern in include_patterns are included, so
///   an empty include_patterns matches no file (Sphinx's default argument,
///   `("**",)`, is the caller's to pass)
/// - Exclusions from exclude_patterns take priority over inclusions
/// - An empty exclude_patterns excludes nothing
///
/// One difference: a symbolic link to a directory the walk is inside is not
/// followed. Sphinx follows it until the path has too many link levels, and
/// does not end where a directory holds two such links.
pub fn get_matching_files<P: AsRef<Path>>(
    dirname: P,
    include_patterns: &[String],
    exclude_patterns: &[String],
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    Ok(walk_matching_files(dirname.as_ref(), include_patterns, exclude_patterns)?.files)
}

/// What [`walk_matching_files`] finds.
pub(crate) struct Walk {
    /// The matching files, sorted.
    pub(crate) files: Vec<PathBuf>,
    /// The links to a directory the walk was inside, which it did not enter:
    /// sorted, relative to the directory walked.
    pub(crate) links_not_followed: Vec<PathBuf>,
}

/// [`get_matching_files`], with the links it did not follow.
pub(crate) fn walk_matching_files(
    dirname: &Path,
    include_patterns: &[String],
    exclude_patterns: &[String],
) -> Result<Walk, Box<dyn std::error::Error>> {
    let dirname = crate::utils::canonicalize_simplified(dirname)?;

    // Compile all patterns
    let mut include_regexes = Vec::new();
    for pattern in include_patterns {
        include_regexes.push(compile_pattern(pattern)?);
    }

    let mut exclude_regexes = Vec::new();
    for pattern in exclude_patterns {
        exclude_regexes.push(compile_pattern(pattern)?);
    }

    let mut matched_files = Vec::new();
    let mut links_not_followed = Vec::new();

    // Walk the directory recursively. `open` holds the resolved paths of the
    // directories the walk is inside, `dir` the last.
    fn walk_dir(
        dir: &Path,
        base_dir: &Path,
        include_regexes: &[Regex],
        exclude_regexes: &[Regex],
        open: &mut Vec<PathBuf>,
        matched_files: &mut Vec<PathBuf>,
        links_not_followed: &mut Vec<PathBuf>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if !dir.is_dir() {
            return Ok(());
        }

        // `os.walk` skips, silently, a directory it cannot list, and one
        // whose listing fails partway (its `onerror` is `None`).
        let Ok(entries) =
            std::fs::read_dir(dir).and_then(|entries| entries.collect::<Result<Vec<_>, _>>())
        else {
            return Ok(());
        };
        for entry in entries {
            let path = entry.path();
            // `DirEntry.is_dir()`: the entry's own type, a symbolic link
            // followed (`followlinks=True`), `False` when it cannot tell.
            let (is_dir, is_link) = match entry.file_type() {
                Ok(file_type) if file_type.is_symlink() => (path.is_dir(), true),
                Ok(file_type) => (file_type.is_dir(), false),
                Err(_) => (false, false),
            };

            if is_dir {
                // Prune excluded directories like Sphinx's get_matching_files,
                // which filters os.walk dirs by matching the bare relative path
                // against the exclude matchers (a trailing-slash pattern like
                // "_build/" is inert in Sphinx and must stay inert here).
                let relative_path = path.strip_prefix(base_dir)?;
                let normalized_path = nfc_path(relative_path);

                let excluded = exclude_regexes
                    .iter()
                    .any(|regex| regex.is_match(&normalized_path));

                if !excluded {
                    // A walk without an end goes through a link each time, so
                    // only a link is resolved and compared.
                    let real = if is_link {
                        let real = crate::utils::canonicalize_simplified(&path)
                            .unwrap_or_else(|_| path.clone());
                        if open.contains(&real) {
                            links_not_followed.push(relative_path.to_path_buf());
                            continue;
                        }
                        real
                    } else {
                        let parent = open.last().map_or(dir, PathBuf::as_path);
                        parent.join(entry.file_name())
                    };
                    open.push(real);
                    walk_dir(
                        &path,
                        base_dir,
                        include_regexes,
                        exclude_regexes,
                        open,
                        matched_files,
                        links_not_followed,
                    )?;
                    open.pop();
                }
            } else {
                // `os.walk` yields every entry that is no directory as a
                // file: one it cannot stat (in a directory it cannot
                // search) and a broken symbolic link too, which discovery
                // then finds unreadable.
                // Get relative path from base directory
                let relative_path = path.strip_prefix(base_dir)?;
                let normalized_path = nfc_path(relative_path);

                // Check if file matches any include pattern
                let included = include_regexes
                    .iter()
                    .any(|regex| regex.is_match(&normalized_path));

                if included {
                    // Check if file matches any exclude pattern
                    let excluded = exclude_regexes
                        .iter()
                        .any(|regex| regex.is_match(&normalized_path));

                    if !excluded {
                        matched_files.push(path);
                    }
                }
            }
        }

        Ok(())
    }

    walk_dir(
        &dirname,
        &dirname,
        &include_regexes,
        &exclude_regexes,
        &mut vec![dirname.clone()],
        &mut matched_files,
        &mut links_not_followed,
    )?;

    // Sort for consistent results
    matched_files.sort();
    links_not_followed.sort();

    Ok(Walk {
        files: matched_files,
        links_not_followed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn test_translate_pattern() {
        // Basic patterns
        assert_eq!(translate_pattern("*.rst"), "^[^/]*\\.rst$");
        assert_eq!(translate_pattern("**"), "^.*$");
        assert_eq!(translate_pattern("**/index.rst"), "^.*/index\\.rst$");
        assert_eq!(translate_pattern("docs/*.rst"), "^docs/[^/]*\\.rst$");
        assert_eq!(translate_pattern("***"), "^.*[^/]*$");

        // Character classes
        assert_eq!(translate_pattern("[abc].rst"), "^[abc]\\.rst$");
        assert_eq!(translate_pattern("[!abc].rst"), "^[^/abc]\\.rst$");
        assert_eq!(translate_pattern("[^abc].rst"), "^[\\^abc]\\.rst$");
        assert_eq!(translate_pattern("[\\d]x"), "^[\\\\d]x$");
    }

    /// A class's members mean what Python's `re` reads in Sphinx's
    /// translation: `regex`'s nested classes and set operations are
    /// escaped away, a `]` in first place is a member, `[!]` closes at
    /// once and leaves the rest literal.
    //
    // oracle: Sphinx 9.1.0, S/t19b6/specs/cls_*.json (S/t19b6/out/base/).
    #[test]
    fn a_class_means_what_python_reads() {
        for (pattern, regex) in [
            ("[[]x", "^[\\[]x$"),
            ("[a&&b]x", "^[a\\&\\&b]x$"),
            ("[a~~b]x", "^[a\\~\\~b]x$"),
            ("[]a]x", "^[\\]a]x$"),
            ("[a-]x", "^[a\\-]x$"),
            ("[a-c]x", "^[a-c]x$"),
            ("[!-a]x", "^[^/-a]x$"),
            ("[!]x]x", "^[^/]x\\]x$"),
            ("[\\\\]x", "^[\\\\\\\\]x$"),
        ] {
            assert_eq!(translate_pattern(pattern), regex, "{pattern}");
            assert!(compile_pattern(pattern).is_ok(), "{pattern}");
            assert_eq!(python_pattern_error(pattern), None, "{pattern}");
        }
        assert!(pattern_match("[x", "[[]x").unwrap());
        assert!(pattern_match("&x", "[a&&b]x").unwrap());
        assert!(!pattern_match("ax]", "[!]x]x").unwrap());
        assert!(pattern_match("ax]x", "[!]x]x").unwrap());
    }

    /// The `re.error` Python raises for a class range out of order, its
    /// position counted in Sphinx's translation.
    //
    // oracle: Sphinx 9.1.0, S/t19b6/specs/{excl_badrange,excl_dash,star_bad,
    //   esc_bad,cls_caret_range}.json (S/t19b6/out/base/).
    #[test]
    fn python_rejects_a_range_out_of_order() {
        for (pattern, error) in [
            ("[z-a]", "bad character range z-a at position 1"),
            ("[a--b]x", "bad character range a-- at position 1"),
            ("*[z-a]", "bad character range z-a at position 6"),
            ("a.b[z-a]", "bad character range z-a at position 5"),
            ("[^-!]x", "bad character range \\^-! at position 1"),
            ("[ok][z-a]", "bad character range z-a at position 5"),
        ] {
            assert_eq!(
                python_pattern_error(pattern).as_deref(),
                Some(error),
                "{pattern}"
            );
        }
    }

    #[test]
    fn test_double_star_matches_sphinx() {
        // Sphinx translates '**' to plain '.*' with no directory-boundary
        // special case, so 'foo/**/bar' requires at least one intermediate
        // component and '**/x' never matches a top-level 'x'.
        assert!(!pattern_match("foo/bar", "foo/**/bar").unwrap());
        assert!(pattern_match("foo/x/bar", "foo/**/bar").unwrap());
        assert!(pattern_match("foo/x/y/bar", "foo/**/bar").unwrap());
        assert!(!pattern_match("bar", "**/bar").unwrap());
        assert!(pattern_match("x/bar", "**/bar").unwrap());
        assert!(!pattern_match("foo", "foo/**").unwrap());
        assert!(pattern_match("foo/x/y", "foo/**").unwrap());
        assert!(pattern_match("foo/bar.rst", "**").unwrap());
        assert!(!pattern_match("foo/bar", "*").unwrap());
        assert!(pattern_match("foo", "*").unwrap());
        assert!(!pattern_match("a/b.rst", "*.rst").unwrap());
        assert!(pattern_match("a/b.rst", "**.rst").unwrap());
        assert!(pattern_match("ab", "a**b").unwrap());
        assert!(pattern_match("axx/yyb", "a**b").unwrap());
    }

    #[test]
    fn test_character_class_matches_sphinx() {
        assert!(pattern_match("bx", "[!a]x").unwrap());
        assert!(!pattern_match("/x", "[!a]x").unwrap());
        // '[^...]' does not negate: the caret is an escaped literal member
        assert!(pattern_match("^x", "[^a]x").unwrap());
        assert!(pattern_match("ax", "[^a]x").unwrap());
        assert!(!pattern_match("bx", "[^a]x").unwrap());
        // Sphinx doubles in-class backslashes, so '[\d]' is a class of a
        // literal backslash and 'd', never the regex digit class
        assert!(pattern_match("dx", "[\\d]x").unwrap());
        assert!(!pattern_match("5x", "[\\d]x").unwrap());
        assert!(pattern_match("\\x", "[\\d]x").unwrap());
        // A ']' first in the class body is a literal member, exactly as
        // Python's re parses Sphinx's output
        assert!(pattern_match("]", "[]a]").unwrap());
        assert!(pattern_match("a", "[]a]").unwrap());
        // '[!]a]' becomes '[^/]a]': the ']' closes the class early,
        // leaving a literal 'a]' tail
        assert!(pattern_match("]a]", "[!]a]").unwrap());
        assert!(pattern_match("xa]", "[!]a]").unwrap());
    }

    #[test]
    fn test_pattern_match() {
        // Test basic patterns
        assert!(pattern_match("index.rst", "*.rst").unwrap());
        assert!(pattern_match("docs/index.rst", "**/*.rst").unwrap());
        assert!(pattern_match("docs/api/module.rst", "**/api/*.rst").unwrap());

        // Test exclusions
        assert!(!pattern_match("_build/index.html", "*.rst").unwrap());
        assert!(pattern_match("_build/index.html", "**").unwrap());

        // Test character classes
        assert!(pattern_match("a.rst", "[abc].rst").unwrap());
        assert!(!pattern_match("d.rst", "[abc].rst").unwrap());
        assert!(!pattern_match("a.rst", "[!abc].rst").unwrap());
        assert!(pattern_match("d.rst", "[!abc].rst").unwrap());
        // Sphinx semantics: negated classes never match '/'
        assert!(!pattern_match("/.rst", "[!abc].rst").unwrap());
    }

    #[test]
    fn test_directory_pruning_matches_sphinx() {
        // Sphinx's get_matching_files prunes directories whose bare relative
        // path matches an exclude matcher; "_build/**" excludes the files
        // beneath instead; a trailing-slash pattern like "_build/" matches
        // neither directories nor files (inert).
        let make_tree = || {
            let temp_dir = TempDir::new().unwrap();
            let base = temp_dir.path().to_path_buf();
            fs::create_dir_all(base.join("_build/deep")).unwrap();
            fs::write(base.join("index.rst"), "Index").unwrap();
            fs::write(base.join("_build/stale.rst"), "Stale").unwrap();
            fs::write(base.join("_build/deep/stale.rst"), "Stale").unwrap();
            (temp_dir, base)
        };

        let include = vec!["**".to_string()];

        // Bare "_build" prunes the whole tree
        let (_t1, base) = make_tree();
        let files = get_matching_files(&base, &include, &["_build".to_string()]).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|f| {
                normalize_path(
                    f.strip_prefix(crate::utils::canonicalize_simplified(&base).unwrap())
                        .unwrap(),
                )
            })
            .collect();
        assert_eq!(names, vec!["index.rst"]);

        // "_build/**" produces the same visible output (files excluded one by one)
        let (_t2, base) = make_tree();
        let files = get_matching_files(&base, &include, &["_build/**".to_string()]).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|f| {
                normalize_path(
                    f.strip_prefix(crate::utils::canonicalize_simplified(&base).unwrap())
                        .unwrap(),
                )
            })
            .collect();
        assert_eq!(names, vec!["index.rst"]);

        // Trailing-slash "_build/" is inert, exactly like Sphinx
        let (_t3, base) = make_tree();
        let files = get_matching_files(&base, &include, &["_build/".to_string()]).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|f| {
                normalize_path(
                    f.strip_prefix(crate::utils::canonicalize_simplified(&base).unwrap())
                        .unwrap(),
                )
            })
            .collect();
        assert_eq!(
            names,
            vec!["_build/deep/stale.rst", "_build/stale.rst", "index.rst"]
        );
    }

    #[test]
    fn test_get_matching_files() {
        let temp_dir = TempDir::new().unwrap();
        let base_path = temp_dir.path();

        // Create test files
        fs::create_dir_all(base_path.join("docs")).unwrap();
        fs::create_dir_all(base_path.join("_build")).unwrap();
        fs::write(base_path.join("index.rst"), "content").unwrap();
        fs::write(base_path.join("docs/api.rst"), "content").unwrap();
        fs::write(base_path.join("_build/index.html"), "content").unwrap();
        fs::write(base_path.join("README.md"), "content").unwrap();

        // Test include nested RST files: '**/*.rst' requires a directory
        // component in Sphinx, so top-level index.rst is not matched
        let files = get_matching_files(base_path, &["**/*.rst".to_string()], &[]).unwrap();
        assert_eq!(files.len(), 1);
        assert!(!files.iter().any(|p| p.file_name().unwrap() == "index.rst"));
        assert!(files.iter().any(|p| p.file_name().unwrap() == "api.rst"));

        // Test exclude _build directory
        let files =
            get_matching_files(base_path, &["**".to_string()], &["_build/**".to_string()]).unwrap();
        assert!(!files.iter().any(|p| p.to_string_lossy().contains("_build")));

        // Test include RST files but exclude docs directory: with Sphinx
        // '**' semantics the include only matches docs/api.rst, which the
        // exclusion then removes
        let files = get_matching_files(
            base_path,
            &["**/*.rst".to_string()],
            &["docs/**".to_string()],
        )
        .unwrap();
        assert!(files.is_empty());
    }

    #[test]
    fn a_decomposed_file_name_matches_the_composed_pattern() {
        // Sphinx matches the NFC form of each relative path (`_unicode_nfc`):
        // a pattern written composed excludes or includes a file whose name
        // the file system stores decomposed, which is returned by that name.
        let temp_dir = TempDir::new().unwrap();
        let decomposed = "cafe\u{301}.rst";
        fs::write(temp_dir.path().join(decomposed), "content").unwrap();
        fs::write(temp_dir.path().join("index.rst"), "content").unwrap();
        let names = |include: &str, exclude: &[&str]| -> Vec<String> {
            let exclude: Vec<String> = exclude.iter().map(|p| p.to_string()).collect();
            get_matching_files(temp_dir.path(), &[include.to_string()], &exclude)
                .unwrap()
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names("**", &["caf\u{e9}.rst"]), ["index.rst"]);
        assert_eq!(names("caf\u{e9}.rst", &[]), [decomposed]);
    }

    /// Sphinx keeps a file only when some include pattern matches it
    /// (`SP/sphinx/util/matching.py:115-160`), so `include_patterns = []`
    /// keeps none.
    #[test]
    fn an_empty_include_list_matches_no_file() {
        let temp_dir = TempDir::new().unwrap();
        fs::write(temp_dir.path().join("index.rst"), "content").unwrap();
        assert!(get_matching_files(temp_dir.path(), &[], &[])
            .unwrap()
            .is_empty());
        assert_eq!(
            get_matching_files(temp_dir.path(), &["**".to_string()], &[])
                .unwrap()
                .len(),
            1
        );
    }

    /// A link to a directory the walk is inside is neither entered nor a
    /// file; every other link is followed, under its own name.
    //
    // probe: `p01_links.out` A1 to A5 and A7 (Sphinx 9.1.0 enters the
    // first until the path has too many link levels).
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_directory_around_it_is_not_followed() {
        /// The links, the further files, the files found, the links left.
        type Row<'a> = (
            &'a [(&'a str, &'a str)],
            &'a [&'a str],
            &'a [&'a str],
            &'a [&'a str],
        );
        let rows: [Row; 6] = [
            (&[("loop", ".")], &[], &["a.rst", "index.rst"], &["loop"]),
            (
                &[("l2", "."), ("l1", ".")],
                &[],
                &["a.rst", "index.rst"],
                &["l1", "l2"],
            ),
            (
                &[("d/e/up", "../..")],
                &["d/e/x.rst"],
                &["a.rst", "d/e/x.rst", "index.rst"],
                &["d/e/up"],
            ),
            (
                &[("alias", "d")],
                &["d/x.rst"],
                &["a.rst", "alias/x.rst", "d/x.rst", "index.rst"],
                &[],
            ),
            (
                &[("d/to_e", "../e"), ("e/to_d", "../d")],
                &["d/x.rst", "e/y.rst"],
                &[
                    "a.rst",
                    "d/to_e/y.rst",
                    "d/x.rst",
                    "e/to_d/x.rst",
                    "e/y.rst",
                    "index.rst",
                ],
                &["d/to_e/to_d", "e/to_d/to_e"],
            ),
            (
                &[("gone", "nowhere"), ("self", "self")],
                &[],
                &["a.rst", "gone", "index.rst", "self"],
                &[],
            ),
        ];
        let native = |path: &str| path.split('/').collect::<PathBuf>();
        let include = ["**".to_string()];
        for (links, further, files, not_followed) in rows {
            let temp_dir = TempDir::new().unwrap();
            let dir = crate::utils::canonicalize_simplified(temp_dir.path()).unwrap();
            for file in ["index.rst", "a.rst"].iter().chain(further) {
                let file = dir.join(native(file));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, "").unwrap();
            }
            for (link, target) in links {
                std::os::unix::fs::symlink(target, dir.join(native(link))).unwrap();
            }

            let walk = walk_matching_files(&dir, &include, &[]).unwrap();
            let expected: Vec<PathBuf> = files.iter().map(|file| dir.join(native(file))).collect();
            assert_eq!(walk.files, expected, "{links:?}");
            let expected: Vec<PathBuf> = not_followed.iter().map(|link| native(link)).collect();
            assert_eq!(walk.links_not_followed, expected, "{links:?}");
            assert_eq!(
                get_matching_files(&dir, &include, &[]).unwrap(),
                walk.files,
                "{links:?}"
            );

            // An excluded link is no link of the walk: it is not reported.
            let exclude: Vec<String> = not_followed.iter().map(|link| link.to_string()).collect();
            let walk = walk_matching_files(&dir, &include, &exclude).unwrap();
            assert_eq!(walk.links_not_followed, Vec::<PathBuf>::new(), "{links:?}");
        }
    }
}
