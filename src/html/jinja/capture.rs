//! What Sphinx 9.1.0 gave its templates in 17 builds: the contexts, the
//! calls of their functions and the text of the pages. The tests of the HTML
//! writer read `tests/fixtures/html_context_capture.json` through this
//! module; `tools/gen_html_context_fixture.py` writes it and describes it.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use minijinja::Value;
use serde::Deserialize;
use serde_json::Value as Json;

use super::globals::{markup, to_value, tuple_value};
use crate::html::pytext::PyLiteral;

#[derive(Deserialize)]
pub(crate) struct Capture {
    pub(crate) cases: Vec<CapturedCase>,
}

#[derive(Deserialize)]
pub(crate) struct CapturedCase {
    /// `core/<source set>/<case id>` of the HTML oracle, or `local/<name>`
    /// for a project of `tests/fixtures`.
    pub(crate) case: String,
    pub(crate) theme_dirs: Vec<String>,
    pub(crate) templates_path: Vec<String>,
    #[allow(dead_code)] // 5b-T16b
    pub(crate) all_docs: Vec<String>,
    pub(crate) global: Json,
    pub(crate) static_context: Json,
    pub(crate) statics: Vec<CapturedStatic>,
    pub(crate) pages: Vec<CapturedPage>,
}

#[derive(Deserialize)]
pub(crate) struct CapturedStatic {
    pub(crate) path: String,
    pub(crate) template: String,
}

#[derive(Deserialize)]
pub(crate) struct CapturedPage {
    pub(crate) pagename: String,
    pub(crate) template: String,
    pub(crate) outfile: String,
    pub(crate) context: Json,
    pub(crate) calls: Vec<Json>,
    /// The page of a case that is not in the oracle.
    pub(crate) output: Option<String>,
}

pub(crate) fn capture() -> &'static Capture {
    static CAPTURE: LazyLock<Capture> = LazyLock::new(|| {
        let fixture = include_str!("../../../tests/fixtures/html_context_capture.json");
        serde_json::from_str(fixture).unwrap()
    });
    &CAPTURE
}

/// The template value of a captured one. `callable` gives the functions; an
/// asset is a map of its fields, a value the generator has no form for its
/// `repr`.
pub(crate) fn decode(value: &Json, callable: &dyn Fn(&str) -> Value) -> Value {
    let list = |items: &Json| -> Vec<Value> {
        let items = items.as_array().unwrap().iter();
        items.map(|item| decode(item, callable)).collect()
    };
    let text = |key: &str| value[key].as_str().unwrap();
    if value.is_array() {
        return Value::from(list(value));
    }
    match value["__py__"].as_str() {
        Some("markup") => markup(text("text").to_string()),
        Some("callable") => callable(text("name")),
        Some("other") => Value::from(text("repr")),
        Some("tuple") => tuple_value(list(&value["items"])),
        Some("dict") => {
            let items = value["items"].as_array().unwrap().iter();
            items
                .map(|item| (item[0].as_str().unwrap(), decode(&item[1], callable)))
                .collect()
        }
        Some("css" | "js") => ["filename", "priority", "attributes"]
            .into_iter()
            .map(|field| (field, decode(&value[field], callable)))
            .collect(),
        _ => to_value(&PyLiteral::from_py_json(value).unwrap()),
    }
}

/// The reference file `path` of a case of the oracle.
pub(crate) fn reference_file(case: &str, path: &str) -> Vec<u8> {
    #[derive(Deserialize)]
    struct Ledger {
        cases: Vec<LedgerCase>,
    }
    #[derive(Deserialize)]
    struct LedgerCase {
        profile: String,
        source_set: String,
        case_id: String,
        files: Vec<LedgerFile>,
    }
    #[derive(Deserialize)]
    struct LedgerFile {
        logical_path: String,
        storage_path: String,
    }
    /// Per case the storage paths of its files, by logical path.
    static FILES: LazyLock<HashMap<String, HashMap<String, String>>> = LazyLock::new(|| {
        let ledger = fs::read(oracle().join("index.json")).unwrap();
        let ledger: Ledger = serde_json::from_slice(&ledger).unwrap();
        let files = |files: Vec<LedgerFile>| {
            let files = files.into_iter();
            files
                .map(|file| (file.logical_path, file.storage_path))
                .collect()
        };
        let cases = ledger.cases.into_iter();
        cases
            .map(|case| {
                let key = format!("{}/{}/{}", case.profile, case.source_set, case.case_id);
                (key, files(case.files))
            })
            .collect()
    });

    let stored = FILES.get(case).and_then(|files| files.get(path));
    let stored = stored.unwrap_or_else(|| panic!("the oracle has no {path} of {case}"));
    fs::read(join(&oracle(), stored)).unwrap()
}

/// The source directory of a case.
pub(crate) fn source_dir(case: &str) -> PathBuf {
    match case.split_once('/').unwrap() {
        ("core", id) => join(&oracle().join("inputs"), id),
        ("local", name) => fixtures().join(name),
        _ => panic!("{case}"),
    }
}

fn fixtures() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    root.join("tests").join("fixtures")
}

fn oracle() -> PathBuf {
    fixtures().join("html_oracle").join("core")
}

/// `path`, written with `/` as the fixtures write paths, below `dir`.
fn join(dir: &Path, path: &str) -> PathBuf {
    dir.join(path.split('/').collect::<PathBuf>())
}

mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use minijinja::value::{from_args, Kwargs};
    use minijinja::{Error, ErrorKind};

    use super::*;
    use crate::html::jinja::loader::SphinxLoader;
    use crate::html::jinja::preprocess::DO_STATEMENT;
    use crate::html::jinja::{
        CompatEnv, Rendered, TemplateError, TemplateFailure, UNREADABLE_TEMPLATE,
    };
    use crate::html::theme::VENDORED_THEMES;
    use crate::vendored;

    const LOCAL_CASE: &str = "local/html_template_constructs";
    const CONTEXT_FUNCTIONS: [&str; 5] = ["pathto", "hasdoc", "toctree", "css_tag", "js_tag"];

    fn case(name: &str) -> &'static CapturedCase {
        let mut cases = capture().cases.iter();
        cases.find(|case| case.case == name).unwrap()
    }

    /// The theme directories of a case as directories below `vendor/`.
    fn theme_dirs(case: &CapturedCase) -> Vec<&'static str> {
        let themes = VENDORED_THEMES.iter().map(|(_, path)| *path);
        let vendored = |dir: &String| themes.clone().find(|path| path == dir).unwrap();
        case.theme_dirs.iter().map(vendored).collect()
    }

    fn env(case: &CapturedCase) -> CompatEnv {
        let source = source_dir(&case.case);
        let templates_path = case.templates_path.iter().map(|dir| join(&source, dir));
        let loader = SphinxLoader::new(templates_path.collect(), theme_dirs(case));
        CompatEnv::new(Arc::new(loader))
    }

    /// What the template's next call returns; an error when Sphinx's
    /// template made another call there.
    fn replay(
        page: &CapturedPage,
        next: &AtomicUsize,
        function: &str,
        args: &[Value],
    ) -> Result<Value, Error> {
        let at = next.fetch_add(1, Ordering::Relaxed);
        let (positional, keywords): (&[Value], Kwargs) = from_args(args)?;
        let actual = (Value::from(positional.to_vec()), Value::from(keywords));
        let no_function = |name: &str| panic!("function {name} in a recorded call");
        let expected = page.calls.get(at).map(|call| {
            let part = |key: &str| decode(&call[key], &no_function);
            (&call["fn"], (part("args"), part("kwargs")), part("result"))
        });
        match expected {
            Some((name, expected, result)) if name == function && expected == actual => Ok(result),
            expected => {
                let detail = format!("call {at}: {function}{actual:?}, recorded: {expected:?}");
                Err(Error::new(ErrorKind::InvalidOperation, detail))
            }
        }
    }

    fn render_page(env: &CompatEnv, page: &'static CapturedPage) -> Result<String, String> {
        let next = Arc::new(AtomicUsize::new(0));
        let function = |name: &str| {
            let name = CONTEXT_FUNCTIONS.into_iter().find(|known| *known == name);
            let name = name.expect("one of the five functions");
            let next = Arc::clone(&next);
            Value::from_function(move |args: &[Value]| replay(page, &next, name, args))
        };
        let text = quiet(env.render(&page.template, decode(&page.context, &function)))?;
        match next.load(Ordering::Relaxed) {
            made if made == page.calls.len() => Ok(text),
            made => Err(format!("{made} of {} calls", page.calls.len())),
        }
    }

    /// The text of a render that has neither warnings nor notices.
    fn quiet(rendered: Result<Rendered, TemplateError>) -> Result<String, String> {
        let rendered = rendered.map_err(|error| error.message())?;
        if rendered.warnings.is_empty() && rendered.notices.is_empty() {
            Ok(rendered.text)
        } else {
            Err(format!("{rendered:?}"))
        }
    }

    /// The first line that differs, or what else is wrong with `actual`.
    fn difference(actual: Result<String, String>, expected: &str) -> Option<String> {
        let actual = match actual {
            Ok(actual) if actual == expected => return None,
            Ok(actual) => actual,
            Err(error) => return Some(error),
        };
        let mut lines = (1..).zip(actual.split('\n').zip(expected.split('\n')));
        Some(
            match lines.find(|(_, (actual, expected))| actual != expected) {
                Some((line, (actual, expected))) => {
                    format!("line {line}: {actual:?}, Sphinx: {expected:?}")
                }
                None => format!("{} bytes, Sphinx: {}", actual.len(), expected.len()),
            },
        )
    }

    fn reference_text(case: &CapturedCase, path: &str) -> String {
        String::from_utf8(reference_file(&case.case, path)).unwrap()
    }

    fn expected_page(case: &CapturedCase, page: &CapturedPage) -> String {
        match &page.output {
            Some(output) => output.clone(),
            None => reference_text(case, &page.outfile),
        }
    }

    fn static_source(case: &CapturedCase, template: &str) -> String {
        match template.split_once(':').unwrap() {
            ("vendor", path) => vendored::text(path).unwrap().to_string(),
            ("input", path) => fs::read_to_string(join(&source_dir(&case.case), path)).unwrap(),
            _ => panic!("{template}"),
        }
    }

    #[test]
    fn capture_fixture_holds_the_16_cases_and_69_pages() {
        let cases = &capture().cases;
        assert_eq!(cases.len(), 17);
        let (local, oracle) = cases.split_last().unwrap();
        assert_eq!(local.case, LOCAL_CASE);
        assert_eq!(local.pages.len(), 4);
        assert!(local.pages.iter().all(|page| page.output.is_some()));
        assert!(oracle.iter().all(|case| case.case.starts_with("core/")));
        let pages = || oracle.iter().flat_map(|case| &case.pages);
        assert!(pages().all(|page| page.output.is_none()));
        assert_eq!(pages().count(), 69);

        for (name, fixed_sidebar) in [
            ("core/docutils_snippets/docutils-0001", "false"),
            ("core/html_projects/html_theme_options", "true"),
        ] {
            let global = decode(&case(name).global, &|name| panic!("function {name}"));
            let option = global.get_attr("theme_fixed_sidebar").unwrap();
            assert_eq!(option.as_str(), Some(fixed_sidebar), "{name}");
        }
        assert_eq!(
            case("core/html_projects/html_user_templates").templates_path,
            ["_templates"]
        );
        let statics = &case("core/html_projects/html_static_files").statics;
        assert!(statics.iter().any(|file| {
            file.path == "_static/rendered.css" && file.template == "input:_static/rendered.css_t"
        }));
        for case in cases {
            assert_eq!(case.static_context["__py__"], "dict", "{}", case.case);
            assert!(case.statics.len() >= 3, "{}", case.case);
        }
    }

    #[test]
    fn captured_contexts_render_to_the_oracle_pages() {
        let mut differences = Vec::new();
        for case in &capture().cases {
            let env = env(case);
            let mut check = |path: &str, actual, expected: &str| {
                if let Some(difference) = difference(actual, expected) {
                    differences.push(format!("{} {path}: {difference}", case.case));
                }
            };
            for page in &case.pages {
                let expected = expected_page(case, page);
                check(&page.outfile, render_page(&env, page), &expected);
            }
            // The fixture holds the text of the local project's pages only.
            if case.case == LOCAL_CASE {
                continue;
            }
            for file in &case.statics {
                let context = decode(&case.static_context, &|name| panic!("function {name}"));
                let source = static_source(case, &file.template);
                let actual = quiet(env.render_string(&source, context));
                check(&file.path, actual, &reference_text(case, &file.path));
            }
        }
        assert!(differences.is_empty(), "{}", differences.join("\n"));
    }

    #[test]
    fn templates_path_entries_are_lazy() {
        let root = tempfile::tempdir().unwrap();
        let junk = root.path().join("junk");
        fs::create_dir(&junk).unwrap();
        fs::write(junk.join("layout.html~"), "{% a backup").unwrap();
        fs::write(junk.join("binary.html"), b"\xFF\xFE\x00").unwrap();
        fs::write(junk.join("rejected.html"), "{% do f() %}").unwrap();

        let case = case("core/docutils_snippets/docutils-0001");
        let templates_path = vec![root.path().join("absent"), junk];
        let loader = SphinxLoader::new(templates_path, theme_dirs(case));
        let env = CompatEnv::new(Arc::new(loader));
        assert_eq!(case.pages.len(), 3);
        for page in &case.pages {
            let difference = difference(render_page(&env, page), &expected_page(case, page));
            assert_eq!(difference, None, "{}", page.outfile);
        }

        let error = env.render("rejected.html", ().into()).unwrap_err();
        assert_eq!(error.kind, TemplateFailure::Shared);
        assert_eq!(error.construct, DO_STATEMENT);
        assert_eq!(error.line, Some(1));
        let error = env.render("binary.html", ().into()).unwrap_err();
        assert_eq!(error.construct, UNREADABLE_TEMPLATE);
    }
}
