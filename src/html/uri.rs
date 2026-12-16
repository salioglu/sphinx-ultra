#![allow(dead_code)] // 5b-T16b removes this: pathto and content_root have no caller before the page renderer.

//! How a document's URI and a URI relative to a page are spelled under
//! each builder kind, as Sphinx's builders spell them: the HTML builder's
//! `<quoted docname>.html`, the dummy builder's `''`.

use crate::builder::BuilderKind;
use crate::utils::quote_url_path;

/// Port of `SP/sphinx/util/osutil.py:46-66` (`SEP = '/'`): the URI of `to`
/// relative to `base`. A `to` starting with `/` is returned as it is; both
/// lose their `#fragment`; the common leading directories, never the last
/// segment, are dropped; the same remainder gives `''`, a bare directory
/// `to` from a file in that directory gives `./`.
pub(crate) fn relative_uri(base: &str, to: &str) -> String {
    if to.starts_with('/') {
        return to.to_string();
    }
    // `uri.partition('#')[0]`: what precedes the first `#`.
    let base = base.split('#').next().unwrap_or_default();
    let to = to.split('#').next().unwrap_or_default();
    let mut b2: Vec<&str> = base.split('/').collect();
    let mut t2: Vec<&str> = to.split('/').collect();
    let common = b2[..b2.len() - 1]
        .iter()
        .zip(&t2[..t2.len() - 1])
        .take_while(|(x, y)| x == y)
        .count();
    b2.drain(..common);
    t2.drain(..common);
    if b2 == t2 {
        return String::new();
    }
    if b2.len() == 1 && t2 == [""] {
        return "./".to_string();
    }
    "../".repeat(b2.len() - 1) + &t2.join("/")
}

/// The URIs of one builder kind: what its `get_target_uri` and
/// `get_relative_uri` answer, and the `pathto` and `content_root` its
/// `handle_page` gives a page's template context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UriPolicy {
    kind: BuilderKind,
}

impl UriPolicy {
    pub(crate) fn new(kind: BuilderKind) -> UriPolicy {
        UriPolicy { kind }
    }

    /// `get_target_uri(docname)`. Html: `quote_url_path(docname) + ".html"`
    /// (`SP/sphinx/builders/html/__init__.py:1067-1068`, `link_suffix`
    /// fixed at `.html`); Dummy: `""` (`SP/sphinx/builders/dummy.py:29-30`).
    pub(crate) fn target_uri(self, docname: &str) -> String {
        match self.kind {
            BuilderKind::Html => format!("{}.html", quote_url_path(docname)),
            BuilderKind::Dummy => String::new(),
        }
    }

    /// `get_relative_uri(from_, to)` (`SP/sphinx/builders/__init__.py:189-197`):
    /// [`relative_uri`] between the two documents' target URIs.
    pub(crate) fn relative_uri(self, from_docname: &str, to_docname: &str) -> String {
        relative_uri(&self.target_uri(from_docname), &self.target_uri(to_docname))
    }

    /// handle_page's pathto (SP/sphinx/builders/html/__init__.py:1095-1108),
    /// with `allow_sharp_as_current_path = True`: a resource with a scheme
    /// is returned as it is, a docname becomes its target URI, and the URI
    /// relative to the page is `#` when it is empty.
    pub(crate) fn pathto(self, pagename: &str, otheruri: &str, resource: bool) -> String {
        if resource && otheruri.contains("://") {
            return otheruri.to_string();
        }
        let otheruri = if resource {
            otheruri.to_string()
        } else {
            self.target_uri(otheruri)
        };
        let uri = relative_uri(&self.default_baseuri(pagename), &otheruri);
        if uri.is_empty() {
            "#".to_string()
        } else {
            uri
        }
    }

    /// handle_page's content_root (:1126): one `../` per `/` of the page's
    /// base URI, or `./`.
    pub(crate) fn content_root(self, pagename: &str) -> String {
        let depth = self.default_baseuri(pagename).matches('/').count();
        if depth == 0 {
            "./".to_string()
        } else {
            "../".repeat(depth)
        }
    }

    /// handle_page's `default_baseuri` (`:1083-1086`): the page's target
    /// URI less its last `#fragment`.
    fn default_baseuri(self, pagename: &str) -> String {
        let uri = self.target_uri(pagename);
        match uri.rsplit_once('#') {
            Some((base, _)) => base.to_string(),
            None => uri,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::BuilderKind;

    #[test]
    fn relative_uri_matches_osutil() {
        const ROWS: [(&str, &str, &str); 20] = [
            ("index.html", "index.html", ""),
            ("index.html", "installation.html", "installation.html"),
            ("index.html", "_static/basic.css", "_static/basic.css"),
            ("sub/b.html", "sub/c.html", "c.html"),
            ("sub/b.html", "a.html", "../a.html"),
            ("sub/b.html", "_static/basic.css", "../_static/basic.css"),
            ("sub/b.html", "sub/b.html", ""),
            ("a/b/c.html", "a/x/y.html", "../x/y.html"),
            ("a/b/c.html", "a/b/", "./"),
            ("f/index.html", "f/", "./"),
            ("index.html", "", "./"),
            ("", "", ""),
            ("a/", "", "../"),
            ("a/", "a/", ""),
            ("a/", "b/", "../b/"),
            ("sub/b.html", "sub/b.html#frag", ""),
            ("index.html", "#frag", "./"),
            ("index.html", "/abs/x.html", "/abs/x.html"),
            ("a.html#x", "b.html", "b.html"),
            ("a/b.html", "a", "../a"),
        ];
        for (base, to, expected) in ROWS {
            assert_eq!(
                relative_uri(base, to),
                expected,
                "relative_uri({base:?}, {to:?})"
            );
        }
    }

    #[test]
    fn target_uri_quotes() {
        const ROWS: [(&str, &str); 11] = [
            ("sp ace", "sp%20ace.html"),
            ("ünï", "%C3%BCn%C3%AF.html"),
            ("a+b", "a%2Bb.html"),
            ("a:b", "a%3Ab.html"),
            ("a~b", "a~b.html"),
            ("a'b", "a%27b.html"),
            ("a@b", "a%40b.html"),
            ("dir x/inner", "dir%20x/inner.html"),
            ("a#b", "a%23b.html"),
            ("a?b", "a%3Fb.html"),
            ("a%b", "a%25b.html"),
        ];
        for (docname, expected) in ROWS {
            assert_eq!(
                UriPolicy::new(BuilderKind::Html).target_uri(docname),
                expected
            );
            assert_eq!(UriPolicy::new(BuilderKind::Dummy).target_uri(docname), "");
        }
    }

    #[test]
    fn relative_uri_follows_the_kind() {
        const ROWS: [(&str, &str, &str); 8] = [
            ("index", "other", "other.html"),
            ("index", "index", ""),
            ("sub/a", "other", "../other.html"),
            ("sub/a", "sub/b", "b.html"),
            ("other", "sub/a", "sub/a.html"),
            ("genindex", "sub/a", "sub/a.html"),
            ("index", "sp ace", "sp%20ace.html"),
            ("a/b/c", "a/x/y", "../x/y.html"),
        ];
        for (from, to, expected) in ROWS {
            assert_eq!(
                UriPolicy::new(BuilderKind::Html).relative_uri(from, to),
                expected,
                "{from} -> {to}"
            );
            assert_eq!(
                UriPolicy::new(BuilderKind::Dummy).relative_uri(from, to),
                ""
            );
        }
    }

    #[test]
    fn pathto_and_content_root_match_handle_page() {
        // (pagename, otheruri, resource, pathto): a resource is not quoted, a docname is.
        const PATHTO: [(&str, &str, bool, &str); 16] = [
            ("index", "index", false, "#"),
            ("index", "sub/b", false, "sub/b.html"),
            ("installation", "index", false, "index.html"),
            ("genindex", "genindex", false, "#"),
            ("sub/b", "index", false, "../index.html"),
            ("sub/b", "sub/b", false, "#"),
            ("sub/b", "sp ace", false, "../sp%20ace.html"),
            ("index", "_static/custom.css", true, "_static/custom.css"),
            ("sub/b", "_static/custom.css", true, "../_static/custom.css"),
            (
                "sub/b",
                "https://example.org/x.css",
                true,
                "https://example.org/x.css",
            ),
            ("index", "", true, "./"),
            ("sub/b", "", true, "../"),
            ("index", "#frag", true, "./"),
            (
                "dir x/inner",
                "_sources/dir x/inner.rst.txt",
                true,
                "../_sources/dir x/inner.rst.txt",
            ),
            ("index", "//cdn.example/x.js", true, "//cdn.example/x.js"),
            ("a/b/c", "/abs/x.js", true, "/abs/x.js"),
        ];
        const CONTENT_ROOT: [(&str, &str); 5] = [
            ("index", "./"),
            ("sp ace", "./"),
            ("sub/b", "../"),
            ("dir x/inner", "../"),
            ("a/b/c", "../../"),
        ];
        let html = UriPolicy::new(BuilderKind::Html);
        for (page, other, resource, expected) in PATHTO {
            assert_eq!(
                html.pathto(page, other, resource),
                expected,
                "pathto({other:?}, {resource}) on {page:?}"
            );
        }
        for (page, expected) in CONTENT_ROOT {
            assert_eq!(
                html.content_root(page),
                expected,
                "content_root of {page:?}"
            );
        }
    }
}
