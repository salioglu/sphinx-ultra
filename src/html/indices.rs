//! The pages after the documents: the general index, the indices of the
//! domains and the search page (`SP/sphinx/builders/html/__init__.py:685-760`).

use std::sync::Arc;

use minijinja::Value;

use super::context::{Context, DomainIndexLink};
use super::jinja::globals::tuple_value;
use super::page::{render_page, PageCx};
use super::{HtmlBuild, HtmlError};
use crate::diagnostics::DiagnosticSink;
use crate::env::genindex::{IndexEntry, IndexGroup, IndexTarget};
use crate::env::py_domain::{ModindexEntry, PyModindex};
use crate::env::DocPaths;

/// The context of the general index (`write_genindex`, `:722-737`). Every
/// row is a tuple, as in Python: the template unpacks them.
pub(crate) fn genindex_context(groups: &[IndexGroup]) -> Context {
    let entries = groups.iter().map(|group| {
        let entries: Value = group.entries.iter().map(entry_value).collect();
        tuple_value(vec![group.group.as_str().into(), entries])
    });
    // The lines of each group, by which the template makes two columns.
    let counts = groups.iter().map(|group| {
        let lines = group.entries.iter().map(|entry| 1 + entry.subitems.len());
        lines.sum::<usize>()
    });

    let mut context = Context::new();
    context.set("genindexentries", entries.collect());
    context.set("genindexcounts", counts.collect());
    context.set("split_index", false.into());
    context
}

/// `(name, (links, subitems, category_key))`.
fn entry_value(entry: &IndexEntry) -> Value {
    let subitems = entry.subitems.iter();
    let subitems =
        subitems.map(|sub| tuple_value(vec![sub.name.as_str().into(), links(&sub.targets)]));
    let detail = tuple_value(vec![
        links(&entry.targets),
        subitems.collect(),
        entry.category_key.clone().into(),
    ]);
    tuple_value(vec![entry.name.as_str().into(), detail])
}

/// `(main, uri)` pairs.
fn links(targets: &[IndexTarget]) -> Value {
    let pairs = targets.iter();
    pairs
        .map(|(main, uri)| tuple_value(vec![main.as_str().into(), uri.as_str().into()]))
        .collect()
}

/// The context of a domain's index (`write_domain_indices`, `:752-760`).
pub(crate) fn domain_index_context(localname: &str, index: &PyModindex) -> Context {
    let row = |entry: &ModindexEntry| {
        tuple_value(vec![
            entry.name.as_str().into(),
            entry.subtype.into(),
            entry.docname.as_str().into(),
            entry.anchor.as_str().into(),
            entry.extra.as_str().into(),
            entry.qualifier.as_str().into(),
            entry.descr.as_str().into(),
        ])
    };
    let content = index.groups.iter().map(|group| {
        let rows: Value = group.entries.iter().map(row).collect();
        tuple_value(vec![group.letter.as_str().into(), rows])
    });

    let mut context = Context::new();
    context.set("indextitle", localname.into());
    context.set("content", content.collect());
    context.set("collapse_index", index.collapse.into());
    context
}

/// The pages of `gen_indices` and `gen_additional_pages` (`:685-720`): the
/// general index, the indices of the domains, the search page.
/// `html_split_index`, `html_use_opensearch` and `html_additional_pages`
/// are not supported and add none.
pub(crate) fn write_index_pages(
    build: &Arc<HtmlBuild>,
    paths: &Arc<DocPaths>,
    genindex: &[IndexGroup],
    domain_indices: &[(DomainIndexLink, &PyModindex)],
    sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    let mut write = |pagename: &str, template: &str, addctx: &Context| {
        let cx = PageCx {
            build,
            paths,
            pagename,
            source: None,
        };
        render_page(&cx, template, addctx, sink)
    };
    if build.config.html_use_index {
        write("genindex", "genindex.html", &genindex_context(genindex))?;
    }
    for (link, index) in domain_indices {
        let addctx = domain_index_context(&link.localname, index);
        write(&link.name, "domainindex.html", &addctx)?;
    }
    write("search", "search.html", &Context::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::context::{captured_case_config, page_context, PageShared};
    use crate::html::jinja::capture::{capture, difference, expected_page};
    use crate::html::jinja::globals::py_str_value;
    use crate::html::page::page_text;
    use crate::html::page::testing::*;

    fn item(value: &Value, index: usize) -> Value {
        value.get_item_by_index(index).unwrap()
    }

    // oracle: `S5b/plan5b2/probes/p03_index_pages.out`, 1.
    #[test]
    fn genindex_context_follows_sphinx() {
        let build = project_build("", &[], &[("index", INDEXED)]);
        let (genindex, _) = build.indices(&[]);
        let context = genindex_context(&genindex);
        let keys: Vec<&str> = context.keys().collect();
        assert_eq!(keys, ["genindexentries", "genindexcounts", "split_index"]);
        let text = |key: &str| py_str_value(context.get(key).unwrap());
        assert_eq!(text("genindexcounts"), "[1, 1, 1, 1, 4, 2, 2, 2, 2]");
        assert_eq!(text("split_index"), "False");

        let entries = context.get("genindexentries").unwrap();
        let groups: Vec<Value> = entries.try_iter().unwrap().collect();
        let names: Vec<String> = groups.iter().map(|g| py_str_value(&item(g, 0))).collect();
        assert_eq!(names, ["Symbols", "A", "B", "F", "M", "P", "R", "X", "Z"]);
        for (index, expected) in [
            (
                0,
                "('Symbols', [('<angle first', ([('', 'index.html#index-3')], [], None))])",
            ),
            (
                2,
                "('B', [('bang & main', ([('main', 'index.html#index-5')], [], None))])",
            ),
            (
                4,
                "('M', [('main entry', ([], [('sub <i>', [('', 'index.html#index-4')])], None)), \
                 ('module', ([], [('zeta.mod', [('', 'index.html#module-zeta.mod')])], None))])",
            ),
        ] {
            assert_eq!(py_str_value(&groups[index]), expected);
        }
    }

    /// The classifier of a glossary term is the key of its group.
    //
    // oracle: `S5b/t17/probe_category_key.out`.
    #[test]
    fn genindex_context_keeps_the_category_key() {
        let glossary = ".. glossary::\n\n   term : K\n      One.\n\n   plain\n      Two.\n";
        let build = project_build("", &[], &[("index", glossary)]);
        let context = genindex_context(&build.indices(&[]).0);
        assert_eq!(
            py_str_value(context.get("genindexentries").unwrap()),
            "[('K', [('term', ([('main', 'index.html#term-term')], [], 'K'))]), \
             ('P', [('plain', ([('main', 'index.html#term-plain')], [], None))])]"
        );
    }

    // oracle: `S5b/plan5b2/probes/p03_index_pages.out`, 1.
    #[test]
    fn domain_index_context_follows_sphinx() {
        let build = project_build("", &[], &[("index", INDEXED)]);
        let (_, modindex) = build.indices(&[]);
        let context = domain_index_context("Python Module Index", &modindex);
        let keys: Vec<&str> = context.keys().collect();
        assert_eq!(keys, ["indextitle", "content", "collapse_index"]);
        let text = |key: &str| py_str_value(context.get(key).unwrap());
        assert_eq!(text("indextitle"), "Python Module Index");
        assert_eq!(text("collapse_index"), "False");

        let content = context.get("content").unwrap();
        assert_eq!(content.len(), Some(1));
        let group = item(content, 0);
        assert_eq!(item(&group, 0), Value::from("z"));
        let rows = item(&group, 1);
        assert_eq!(rows.len(), Some(2));
        for (index, name, subtype, rest) in [
            (0, "zeta", 1, ["", "", "", "", ""]),
            (
                1,
                "zeta.mod",
                2,
                [
                    "index",
                    "module-zeta.mod",
                    "Unix & <x>",
                    "Deprecated",
                    "A <b> & \"c\"",
                ],
            ),
        ] {
            let fields: Vec<Value> = item(&rows, index).try_iter().unwrap().collect();
            let mut expected = vec![Value::from(name), Value::from(subtype)];
            expected.extend(rest.map(Value::from));
            assert_eq!(fields, expected);
        }
    }

    // oracle: `S5b/plan5b2/probes/p03_index_pages.out`, 1.
    #[test]
    fn index_entries_are_escaped() {
        let build = project_build("", &[], &[("index", INDEXED)]);
        let (genindex, modindex) = build.indices(&[]);
        for (pagename, template, addctx, lines) in [
            (
                "genindex",
                "genindex.html",
                genindex_context(&genindex),
                &[
                    "<h2 id=\"Symbols\">Symbols</h2>",
                    "<li><a href=\"index.html#index-3\">&lt;angle first</a>",
                    "<li><a href=\"index.html#index-0\">a &lt;b&gt; &amp; &#34;c&#34;</a>",
                    "<li><a href=\"index.html#index-5\"><strong>bang &amp; main</strong></a>",
                    "<li><a href=\"index.html#index-4\">sub &lt;i&gt;</a>",
                    "p&amp;q",
                    "r&lt;s",
                    "see z&amp;w",
                ][..],
            ),
            (
                "py-modindex",
                "domainindex.html",
                domain_index_context("Python Module Index", &modindex),
                &[
                    "<title>Python Module Index &#8212; Project name not set  \
                     documentation</title>",
                    "<a href=\"index.html#module-zeta.mod\"><code class=\"xref\">zeta.mod</code>\
                     </a> <em>(Unix &amp; &lt;x&gt;)</em></td><td><strong>Deprecated:</strong>",
                    "<em>A &lt;b&gt; &amp; &#34;c&#34;</em></td></tr>",
                ],
            ),
            (
                "search",
                "search.html",
                Context::new(),
                &[
                    "<title>Search &#8212; Project name not set  documentation</title>",
                    "<script src=\"searchindex.js\" defer=\"defer\"></script>",
                ],
            ),
        ] {
            let mut sink = DiagnosticSink::default();
            let text = page_text(&build.cx(pagename), template, &addctx, &mut sink).unwrap();
            assert_eq!(sink.into_ordered(), []);
            for line in lines {
                let found = text.lines().any(|known| known.trim() == *line);
                assert!(found, "{pagename}: {line}\n{text}");
            }
        }
    }

    #[test]
    fn index_pages_match_captured() {
        let mut pages = 0;
        let mut differences = Vec::new();
        for case in &capture().cases {
            let build = case_build(case);
            let (config, _) = captured_case_config(&case.case);
            let (genindex, modindex) = build.indices(&config.modindex_common_prefix);
            let names = match case.case.as_str() {
                "core/html_projects/html_static_files" => &["search"][..],
                "core/html_projects/html_chrome_config"
                | "core/html_projects/html_theme_basic"
                | "core/inventory_projects/unicode_names" => &["genindex", "py-modindex", "search"],
                _ => &["genindex", "search"],
            };
            let of_index = |page: &&_| !is_document(case, page);
            let captured: Vec<_> = case.pages.iter().filter(of_index).collect();
            let captured_names: Vec<&str> = captured.iter().map(|p| p.pagename.as_str()).collect();
            assert_eq!(captured_names, names, "{}", case.case);

            for page in captured {
                pages += 1;
                let addctx = match page.pagename.as_str() {
                    "genindex" => genindex_context(&genindex),
                    "py-modindex" => domain_index_context("Python Module Index", &modindex),
                    _ => Context::new(),
                };
                let cx = build.cx(&page.pagename);
                let shared = Arc::new(PageShared::new(&cx));
                let mut sink = DiagnosticSink::default();
                let context = page_context(&cx, &shared, &addctx, &mut sink).unwrap();
                assert_eq!(sink.into_ordered(), [], "{}", case.case);
                let text = replayed(&build, page, &cx, &addctx);
                if !has_the_captured_date(&case.case) {
                    continue;
                }
                let mut found = page_context_mismatches(&build, page, &context);
                found.extend(difference(text, &expected_page(case, page)));
                let at = format!("{} {}", case.case, page.pagename);
                differences.extend(found.into_iter().map(|found| format!("{at}: {found}")));
            }
        }
        assert!(differences.is_empty(), "{}", differences.join("\n"));
        assert_eq!(pages, 36);
    }
}
