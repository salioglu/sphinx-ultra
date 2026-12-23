//! System messages in a page: those of the tree, which `keep_warnings`
//! keeps, and those the writer makes.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `SX`
//! `SP/sphinx/writers/html5.py`.

use super::escape::{cloak_email, encode};
use super::media::ImageMessage;
use super::tag::Atts;
use super::{attrs, Close, Translator, WriteCx};
use crate::diagnostics::{Category, Diagnostic, Location, Severity};
use crate::doctree::messages::{type_name, ERROR, WARNING};
use crate::doctree::{is_text_element, kinds, Node};
use crate::rst::{LogLocation, SphinxCrash};
use crate::transforms::location::UNLOCATED;

/// docutils' `self.messages` (`B:375`): the system messages the writer made
/// and has not rendered yet.
#[derive(Debug, Default)]
pub(crate) struct Queue {
    messages: Vec<Message>,
}

#[derive(Debug)]
struct Message {
    level: u8,
    source: String,
    line: Option<u32>,
    text: String,
}

/// docutils' `get_source_line(node)` at write time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WriteLoc {
    /// The source-table entry; `None` when no node of the walk has a
    /// location.
    pub(crate) source: Option<u16>,
    /// `None` for a source without a line.
    pub(crate) line: Option<u32>,
}

impl WriteLoc {
    /// `get_node_location(node)`, which locates a logger record.
    #[allow(dead_code)] // 5b-T38
    pub(crate) fn logger(self, cx: &WriteCx<'_>) -> Location {
        match self.source {
            Some(source) => LogLocation::render_node(
                &cx.doctree.sources,
                cx.srcdir,
                source,
                self.line.unwrap_or(0),
            ),
            None => Location::None,
        }
    }

    /// The `source` and the `line` of a reporter's message: the source as
    /// docutils holds it, the document's own path when there is none.
    pub(crate) fn reporter(self, cx: &WriteCx<'_>) -> (String, Option<u32>) {
        let entry = self
            .source
            .and_then(|source| cx.doctree.sources.get(usize::from(source)));
        let source = match entry {
            Some(source) => source.clone(),
            None => cx.source_path.display().to_string(),
        };
        (source, self.line)
    }
}

/// The location of `node`, the node being visited, or of its nearest
/// ancestor that has one (`SP/docutils/utils/__init__.py:645-654`).
///
/// The first paragraph of a version change gets the directive's own line;
/// docutils stamps it elsewhere.
pub(crate) fn written_location(tr: &Translator<'_>, node: &Node) -> WriteLoc {
    nearest_location(node, tr.ancestors())
}

/// [`written_location`] of a node with these ancestors, the parent first.
fn nearest_location<'t>(
    mut node: &'t Node,
    mut ancestors: impl Iterator<Item = &'t Node>,
) -> WriteLoc {
    loop {
        let parent = ancestors.next();
        if node.span.line != 0 && has_location(node, parent) {
            return WriteLoc {
                source: Some(node.span.source),
                line: Some(node.span.line),
            };
        }
        match parent {
            Some(parent) => node = parent,
            None => return WriteLoc::default(),
        }
    }
}

/// Whether docutils locates a node of this kind in this parent: it locates
/// no inline node but an image.
fn has_location(node: &Node, parent: Option<&Node>) -> bool {
    if node.kind == kinds::IMAGE {
        return true;
    }
    let inline = parent
        .is_some_and(|parent| is_text_element(parent.kind) && parent.kind != "versionmodified");
    !inline
        && node.kind != kinds::TEXT
        && !UNLOCATED.contains(&node.kind)
        && !matches!(node.kind, "desc" | "desc_content")
}

/// Logs the record of `message`, located at `node`, and queues the system
/// message of one docutils' reporter makes.
pub(crate) fn image_message(tr: &mut Translator<'_>, node: &Node, message: &ImageMessage<'_>) {
    match *message {
        // `SX:786-789`.
        ImageMessage::ScaleIgnored => tr.warn_at_node(
            "Could not obtain image size. :scale: option is ignored.".to_string(),
            Category::None,
        ),
        // `B:455-484`.
        ImageMessage::CannotScale { uri, video } => {
            let mut text = format!(
                "Cannot scale image!\n  Could not get size from \"{uri}\":\n  \
                 Requires Python Imaging Library."
            );
            if video {
                text.push_str("\n  PIL cannot read video images.");
            }
            report(tr, node, WARNING, text);
        }
        // `B:1170-1179`. Python's error for a local path is the operating
        // system's, for a file this port does not look for.
        ImageMessage::CannotEmbed { uri } => {
            let reason = if !uri.starts_with("file:") && has_scheme(uri) {
                format!("Cannot get file path corresponding to {uri}.")
            } else {
                "sphinx-ultra links images and does not embed them.".to_string()
            };
            let text = format!("Cannot embed image \"{uri}\":\n  {reason}");
            report(tr, node, ERROR, text);
        }
    }
}

/// Whether `urlsplit(uri).scheme` is not empty
/// (`Lib/urllib/parse.py:477-492`).
fn has_scheme(uri: &str) -> bool {
    let uri = uri.trim_start_matches(|c| c <= ' ');
    uri.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// `self.messages.append(reporter.system_message(level, text,
/// base_node=node))`, with the record Sphinx makes of what the reporter
/// prints (`SP/sphinx/util/docutils.py:385-393`).
fn report(tr: &mut Translator<'_>, node: &Node, level: u8, text: String) {
    let (source, line) = written_location(tr, node).reporter(tr.cx);
    let number = line.map(|line| line.to_string()).unwrap_or_default();
    tr.record(Diagnostic {
        location: Location::Verbatim(format!("{source}:{number}")),
        severity: if level == WARNING {
            Severity::Warning
        } else {
            Severity::Error
        },
        message: text.clone(),
        category: Category::Type("docutils".to_string()),
    });
    tr.messages.messages.push(Message {
        level,
        source,
        line,
        text,
    });
}

/// docutils' `report_messages(node)` (`B:620-625`) for a node whose parent
/// has the kind `parent`: renders the queued messages, unless a system
/// message or a table cell holds the node.
pub(crate) fn report_messages(tr: &mut Translator<'_>, parent: Option<&str>) {
    if matches!(parent, Some(kinds::SYSTEM_MESSAGE | kinds::ENTRY)) {
        return;
    }
    for message in std::mem::take(&mut tr.messages.messages) {
        let line = message.line.map(|line| format!(", line {line}"));
        let title = title_line(
            type_name(message.level),
            i64::from(message.level),
            &message.source,
            &line.unwrap_or_default(),
            &[],
        );
        // The text is a `Text` node of its own, which the cloaked link
        // around a scaled image cloaks too.
        let mut text = encode(&message.text);
        if tr.in_mailto {
            text = cloak_email(&text);
        }
        tr.body.push_str(&format!(
            "<aside class=\"system-message\">\n{title}<p>{text}</p>\n</aside>\n"
        ));
    }
}

/// `B:1637-1664`.
pub(crate) fn visit_system_message<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "aside", "\n", Atts::new().class("system-message"));
    let line = if attrs::is_none(node, "line") {
        ", line None".to_string()
    } else {
        let line = attrs::int(node, "line");
        line.map(|line| format!(", line {line}"))
            .unwrap_or_default()
    };
    let title = title_line(
        attrs::text(node, "type").unwrap_or_default(),
        attrs::int(node, "level").unwrap_or_default(),
        attrs::text(node, "source").unwrap_or_default(),
        &line,
        &node.attrs.backrefs,
    );
    tr.body.push_str(&title);
    Ok(Close::Tag("</aside>\n"))
}

/// The title of a system message. `line` is the text after the source.
fn title_line(kind: &str, level: i64, source: &str, line: &str, backrefs: &[String]) -> String {
    let backlinks = match backrefs {
        [] => String::new(),
        [id] => format!("; <em><a href=\"#{id}\">backlink</a></em>"),
        ids => {
            let links = ids.iter().zip(1..);
            let links = links.map(|(id, number)| format!("<a href=\"#{id}\">{number}</a>"));
            let links: Vec<_> = links.collect();
            format!("; <em>backlinks: {}</em>", links.join(", "))
        }
    };
    let source = encode(source);
    format!(
        "<p class=\"system-message-title\">System Message: {kind}/{level} \
         (<span class=\"docutils literal\">{source}</span>{line}){backlinks}</p>\n"
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::golden::{
        mismatches, resolved_document, translate_project, translate_tree, translated, Translated,
        ORACLE_CONF,
    };
    use super::super::media::NO_IMAGES;
    use super::*;
    use crate::builder::BuilderKind;
    use crate::doctree::messages::system_message;
    use crate::doctree::{Doctree, Span};
    use crate::env::BuildEnvironment;
    use crate::html::config::{HtmlConfig, WriterConfig};
    use crate::html::context::test_config;
    use crate::html::uri::UriPolicy;

    const INDEX: &str = "<SRCDIR>/index.rst";
    const SCALE_IGNORED: &str = "Could not obtain image size. :scale: option is ignored.";

    /// What Sphinx writes for a message the writer made.
    fn aside(kind: &str, source: &str, line: u32, text: &str) -> String {
        format!(
            "<aside class=\"system-message\">\n<p class=\"system-message-title\">System Message: {kind} (<span class=\"docutils literal\">{source}</span>, line {line})</p>\n<p>{text}</p>\n</aside>\n"
        )
    }

    /// The message of an image of `index.rst` whose size cannot be read.
    fn unscaled(line: u32, uri: &str) -> String {
        let text = format!("Cannot scale image!\n  Could not get size from &quot;{uri}&quot;:\n  Requires Python Imaging Library.");
        aside("WARNING/2", INDEX, line, &text)
    }

    fn scale_ignored(line: u32) -> String {
        format!("{INDEX}:{line}: WARNING: {SCALE_IGNORED}")
    }

    fn cannot_scale(line: u32, uri: &str) -> String {
        format!("{INDEX}:{line}: WARNING: Cannot scale image!\n  Could not get size from \"{uri}\":\n  Requires Python Imaging Library. [docutils]")
    }

    /// The two records of each image, given by its line and its URI.
    fn scale_records(images: &[(u32, &str)]) -> Vec<String> {
        let records = images
            .iter()
            .map(|&(line, uri)| [scale_ignored(line), cannot_scale(line, uri)]);
        records.flatten().collect()
    }

    fn rendered(translated: &Translated) -> Vec<String> {
        let records = translated.records.iter();
        records.map(|record| record.render(true)).collect()
    }

    /// The translation of `rst` beside `pic.png`, of 40 by 20 pixels, and
    /// files that are no images.
    fn project(rst: &str, conf: &str) -> Translated {
        let pic = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x28\0\0\0\x14\x08\x02\0\0\0\0\0\0\0";
        let files: [(&str, &[u8]); 4] = [
            ("pic.png", pic),
            ("bad.png", b"x"),
            ("movie.mp4", b"x"),
            ("part.inc", b".. image:: bad.png\n   :scale: 33\n"),
        ];
        translate_project(rst, conf, &files).unwrap()
    }

    // oracle: the reference pages and streams of the cases.
    #[test]
    fn f8_cases() {
        let cases = [
            "core/docutils_snippets/docutils-0447",
            "core/docutils_snippets/docutils-0449",
            "core/docutils_snippets/docutils-0450",
        ];
        assert_eq!(mismatches(&cases), [""; 0]);
        for case in cases {
            let translated = translated(case, "index");
            let expected = format!(
                "<a class=\"reference internal image-reference\" href=\"x.png\"><img alt=\"x.png\" src=\"x.png\" />\n{}</a>\n",
                unscaled(1, "x.png")
            );
            assert_eq!(translated.output.body, expected, "{case}");
            assert_eq!(
                rendered(&translated),
                scale_records(&[(1, "x.png")]),
                "{case}"
            );
        }
    }

    // oracle: `S5b/plan5b2/probes/p07_messages.out` and `p07_e2e.out`, E5.
    #[test]
    fn writer_message_rows() {
        const BAD: &str = "_images/bad.png";
        const LINKED: &str = "<a class=\"reference internal image-reference\" href=\"_images/bad.png\"><img alt=\"_images/bad.png\" src=\"_images/bad.png\" />\n";
        const INLINE: &str = "<a class=\"reference internal\" href=\"_images/bad.png\"><img alt=\"i\" src=\"_images/bad.png\" /></a>";
        const TABLE: &str =
            "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td>";
        const TABLE_END: &str = "</td>\n</tr>\n</tbody>\n</table>\n";

        let block = |line| format!("{LINKED}{}</a>\n", unscaled(line, BAD));
        let remote = "https://example.org/remote.png";
        let rows = [
            (
                ".. image:: bad.png\n   :scale: 50\n",
                block(1),
                scale_records(&[(1, BAD)]),
            ),
            // A paragraph alone in its list item leaves the message to the
            // next one.
            (
                "Inline |i| end.\n\n- item |i|\n\nNext.\n\n.. |i| image:: bad.png\n   :scale: 50\n",
                format!(
                    "<p>Inline {INLINE} end.</p>\n{0}<ul class=\"simple\">\n<li><p>item {INLINE}</p></li>\n</ul>\n<p>Next.</p>\n{0}",
                    unscaled(7, BAD)
                ),
                scale_records(&[(7, BAD), (7, BAD)]),
            ),
            // The last message has no flush point.
            (
                "A para.\n\n- only |i|\n\n.. |i| image:: bad.png\n   :scale: 50\n",
                format!("<p>A para.</p>\n<ul class=\"simple\">\n<li><p>only {INLINE}</p></li>\n</ul>\n"),
                scale_records(&[(5, BAD)]),
            ),
            (
                "+---------------------------+\n| .. image:: bad.png        |\n|    :scale: 5              |\n|    :class: no-scaled-link |\n+---------------------------+\n\nAfter.\n",
                format!(
                    "{TABLE}<img alt=\"_images/bad.png\" class=\"no-scaled-link\" src=\"_images/bad.png\" />\n{TABLE_END}{}<p>After.</p>\n",
                    unscaled(2, BAD)
                ),
                scale_records(&[(2, BAD)]),
            ),
            (
                "+--------------------+\n| .. image:: bad.png |\n|    :scale: 5       |\n+--------------------+\n\nAfter.\n",
                format!("{TABLE}{}{TABLE_END}<p>After.</p>\n", block(2)),
                scale_records(&[(2, BAD)]),
            ),
            (
                ".. image:: https://example.org/remote.png\n   :scale: 50\n",
                format!(
                    "<a class=\"reference internal image-reference\" href=\"{remote}\"><img alt=\"{remote}\" src=\"{remote}\" />\n{}</a>\n",
                    unscaled(1, remote)
                ),
                scale_records(&[(1, remote)]),
            ),
            (
                ".. image:: bad.png\n   :scale: 50\n   :width: 40\n",
                block(1).replace("bad.png\" />", "bad.png\" width=\"20\" />"),
                scale_records(&[(1, BAD)]),
            ),
        ];
        for (rst, body, records) in rows {
            let translated = project(rst, "");
            assert_eq!(translated.output.body, body, "{rst}");
            assert_eq!(rendered(&translated), records, "{rst}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p07_messages.out`.
    #[test]
    fn the_message_of_a_video_has_a_line_more() {
        let translated = project(".. image:: movie.mp4\n   :scale: 50\n", "");
        let text = "Cannot scale image!\n  Could not get size from &quot;_images/movie.mp4&quot;:\n  Requires Python Imaging Library.\n  PIL cannot read video images.";
        let end = format!("</video>\n{}</a>\n", aside("WARNING/2", INDEX, 1, text));
        let body = &translated.output.body;
        assert!(body.ends_with(&end), "{body}");
        assert_eq!(
            rendered(&translated),
            [
                scale_ignored(1),
                format!("{INDEX}:1: WARNING: Cannot scale image!\n  Could not get size from \"_images/movie.mp4\":\n  Requires Python Imaging Library.\n  PIL cannot read video images. [docutils]"),
            ]
        );
    }

    /// The reporter names an included file as docutils holds it, the logger
    /// by its absolute path.
    //
    // oracle: `S5b/plan5b2/probes/p07_e2e.out`, E5.
    #[test]
    fn a_message_of_an_included_file_names_that_file() {
        let translated = project(".. include:: part.inc\n", "");
        let title = "(<span class=\"docutils literal\">part.inc</span>, line 1)</p>\n";
        let body = &translated.output.body;
        assert!(body.contains(title), "{body}");
        let locations: Vec<_> = translated.records.iter().map(|r| &r.location).collect();
        assert_eq!(
            locations,
            [
                &Location::Path {
                    path: "<SRCDIR>/part.inc".to_string(),
                    line: Some(1),
                },
                &Location::Verbatim("part.inc:1".to_string()),
            ]
        );
    }

    // oracle: `S5b/plan5b2/probes/p07_embed.out`, but for the second line of
    // a local path, which is sphinx-ultra's own; more URIs,
    // `S5b/t25c/cx.out`, "embed".
    #[test]
    fn embed_rows() {
        const OWN: &str = "sphinx-ultra links images and does not embed them.";
        let docutils = |uri: &str| format!("Cannot get file path corresponding to {uri}.");
        for (source, uri, reason) in [
            ("pic.png", "_images/pic.png", OWN.to_string()),
            ("nofile.png", "nofile.png", OWN.to_string()),
            (
                "file:///nonexistent/a.png",
                "file:///nonexistent/a.png",
                OWN.to_string(),
            ),
            (
                "https://example.org/a.png",
                "https://example.org/a.png",
                docutils("https://example.org/a.png"),
            ),
            (
                "data:image/png;base64,iVBORw0KGgo=",
                "data:image/png;base64,iVBORw0KGgo=",
                docutils("data:image/png;base64,iVBORw0KGgo="),
            ),
            ("urn:x:a.png", "urn:x:a.png", docutils("urn:x:a.png")),
        ] {
            let translated = project(&format!(".. image:: {source}\n   :loading: embed\n"), "");
            let body = format!(
                "<img alt=\"{uri}\" src=\"{uri}\" />\n{}",
                aside(
                    "ERROR/3",
                    INDEX,
                    1,
                    &format!("Cannot embed image &quot;{uri}&quot;:\n  {reason}")
                )
            );
            assert_eq!(translated.output.body, body, "{source}");
            let record = Diagnostic {
                location: Location::Verbatim(format!("{INDEX}:1")),
                severity: Severity::Error,
                message: format!("Cannot embed image \"{uri}\":\n  {reason}"),
                category: Category::Type("docutils".to_string()),
            };
            assert_eq!(translated.records, [record], "{source}");
        }

        let translated = project(
            ".. image:: bad.png\n   :scale: 50\n   :loading: embed\n",
            "",
        );
        let uri = "_images/bad.png";
        let mut records = scale_records(&[(1, uri)]);
        records.push(format!(
            "{INDEX}:1: ERROR: Cannot embed image \"{uri}\":\n  {OWN} [docutils]"
        ));
        assert_eq!(rendered(&translated), records);
        let embed = format!("Cannot embed image &quot;{uri}&quot;:\n  {OWN}");
        let end = format!(
            "src=\"{uri}\" />\n{}{}</a>\n",
            unscaled(1, uri),
            aside("ERROR/3", INDEX, 1, &embed)
        );
        let body = &translated.output.body;
        assert!(body.ends_with(&end), "{body}");
    }

    // oracle: `S5b/t25c/scheme.out`.
    #[test]
    fn a_scheme_is_what_urlsplit_finds() {
        for (uri, expected) in [
            ("https://e.org/a.png", true),
            ("c:/x.png", true),
            ("a+b-c.1:x", true),
            (" https://e.org/a.png", true),
            ("FILE:///a.png", true),
            (":x.png", false),
            ("1a:x.png", false),
            ("a/b:x.png", false),
            ("a_b:x.png", false),
            ("é:x.png", false),
            ("_images/a.png", false),
            ("", false),
        ] {
            assert_eq!(has_scheme(uri), expected, "{uri}");
        }
    }

    // oracle: `S5b/t25c/cx.out`, "mailto".
    #[test]
    fn a_cloaked_link_cloaks_the_text_of_the_message_in_it() {
        let translated = project(
            ".. image:: mailto://a.b@c.org/x.png\n   :scale: 5\n\nafter a.b\n",
            "",
        );
        let text = "Cannot scale image!\n  Could not get size from &quot;mailto://a<span>&#46;</span>b<span>&#64;</span>c<span>&#46;</span>org/x<span>&#46;</span>png&quot;:\n  Requires Python Imaging Library<span>&#46;</span>";
        let end = format!(
            "{}</a>\n<p>after a.b</p>\n",
            aside("WARNING/2", INDEX, 1, text)
        );
        let body = &translated.output.body;
        assert!(body.ends_with(&end), "{body}");
    }

    /// The paragraph of a system message is no flush point: a message in the
    /// queue waits for the block after it.
    //
    // oracle: `S5b/t25c/cx.out`, "keep: a message meets the queue".
    #[test]
    fn no_message_is_rendered_inside_a_system_message() {
        let translated = project(
            "- |i|\n\n.. _a: x\n.. _a: y\n\nnext\n\n.. |i| image:: bad.png\n   :scale: 50\n",
            "keep_warnings = True\n",
        );
        let kept = aside(
            "WARNING/2",
            INDEX,
            4,
            "Duplicate explicit target name: &quot;a&quot;.",
        );
        let end = format!("{kept}<p>next</p>\n{}", unscaled(8, "_images/bad.png"));
        let body = &translated.output.body;
        assert!(body.ends_with(&end), "{body}");
    }

    // oracle: `S5b/plan5b2/probes/p07_sysmsg.out`; two backlinks, `B:1647`.
    #[test]
    fn system_message_rows() {
        const KEEP: &str = "keep_warnings = True\n";
        let paragraph = "<p>Text with <a href=\"#id1\"><span class=\"problematic\" id=\"id2\">:foo:`bar`</span></a> role.</p>\n";
        let message = "<aside class=\"system-message\" id=\"id1\">\n<p class=\"system-message-title\">System Message: ERROR/3 (<span class=\"docutils literal\"><SRCDIR>/index.rst</span>, line 1); <em><a href=\"#id2\">backlink</a></em></p>\n<p>Unknown interpreted text role &quot;foo&quot;.</p>\n</aside>\n";
        let rst = "Text with :foo:`bar` role.\n";
        let body = |rst: &str, conf: &str| project(rst, conf).output.body;
        assert_eq!(body(rst, KEEP), format!("{paragraph}{message}"));
        assert_eq!(body(rst, "keep_warnings = False\n"), paragraph);

        for (rst, part, end) in [
            (
                "- item\n\n  .. rst-class:: x\n",
                "<p class=\"system-message-title\">System Message: ERROR/3 (<span class=\"docutils literal\"><SRCDIR>/index.rst</span>, line None)</p>\n<p>No suitable element following &quot;rst-class&quot; directive</p>\n",
                "</aside>\n</li>\n</ul>\n",
            ),
            (
                "+----------+\n| :foo:`x` |\n+----------+\n",
                "</p>\n<aside class=\"system-message\" id=\"id1\">\n",
                "</aside>\n</td>\n</tr>\n</tbody>\n</table>\n",
            ),
        ] {
            let body = body(rst, KEEP);
            assert!(body.contains(part) && body.ends_with(end), "{body}");
        }

        let mut message = system_message(WARNING, "x", INDEX, None, vec![]);
        message.attrs.backrefs = vec!["a".to_string(), "b".to_string()];
        let mut root = Node::elem(kinds::DOCUMENT, Span::ZERO);
        root.children.push(message);
        assert_eq!(
            translate_tree(root).unwrap().output.body,
            "<aside class=\"system-message\">\n<p class=\"system-message-title\">System Message: WARNING/2 (<span class=\"docutils literal\">&lt;SRCDIR&gt;/index.rst</span>); <em>backlinks: <a href=\"#a\">1</a>, <a href=\"#b\">2</a></em></p>\n<p>x</p>\n</aside>\n"
        );
    }

    /// The doctree of `rst` with `conf`, resolved.
    fn resolved(rst: &str, conf: &str) -> Doctree {
        let (_dir, config) = test_config(&format!("{ORACLE_CONF}{conf}"), &[]);
        let (_, resolved) = resolved_document(rst, INDEX, "index", &config, None).unwrap();
        resolved.doctree
    }

    /// Which node a test looks for.
    type Is<'a> = &'a dyn Fn(&Node) -> bool;

    /// The first node below `node` that `is` accepts, with its ancestors,
    /// the root first.
    fn find<'t>(node: &'t Node, is: Is<'_>) -> Option<(&'t Node, Vec<&'t Node>)> {
        if is(node) {
            return Some((node, Vec::new()));
        }
        let mut found = node.children.iter().find_map(|child| find(child, is))?;
        found.1.insert(0, node);
        Some(found)
    }

    // oracle: `S5b/plan5b2/probes/p07_vchange.out`.
    #[test]
    fn written_locations_follow_docutils() {
        const HEADER: &str = "I\n=\n\n.. role:: pyc(code)\n   :language: python\n\n";
        let literal =
            |text: &'static str| move |node: &Node| node.kind == "literal" && node.astext() == text;
        let image = |node: &Node| node.kind == kinds::IMAGE;
        let rows: [(&str, Is<'_>, u32); 8] = [
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   Content :pyc:`$ C`.\n\nnext\n",
                &literal("$ C"),
                10,
            ),
            (
                ".. versionadded:: 1.0\n\n   Content :pyc:`$ C`.\n\n   Second :pyc:`$ D`.\n\nnext\n",
                &literal("$ D"),
                11,
            ),
            (
                ".. versionadded:: 1.0\n\n   - item :pyc:`$ C`\n\nnext\n",
                &literal("$ C"),
                9,
            ),
            (
                "Plain :pyc:`$ P`\ncontinued :pyc:`$ Q`.\n\n- item :pyc:`$ R`\n",
                &literal("$ P"),
                7,
            ),
            (
                "Plain :pyc:`$ P`\ncontinued :pyc:`$ Q`.\n\n- item :pyc:`$ R`\n",
                &literal("$ Q"),
                7,
            ),
            (
                "Plain :pyc:`$ P`\ncontinued :pyc:`$ Q`.\n\n- item :pyc:`$ R`\n",
                &literal("$ R"),
                10,
            ),
            (
                ".. versionadded:: 1.0\n   Arg |s|.\n\nnext\n\n.. |s| image:: bad.png\n   :scale: 50\n",
                &image,
                12,
            ),
            // The text of a node, from the paragraph around it.
            (
                "Plain\n*continued*\n",
                &|node: &Node| node.text.as_deref() == Some("continued"),
                7,
            ),
        ];
        for (rst, is, line) in rows {
            let doctree = resolved(&format!("{HEADER}{rst}"), "");
            let (node, ancestors) = find(&doctree.root, is).unwrap();
            let location = nearest_location(node, ancestors.into_iter().rev());
            let expected = WriteLoc {
                source: Some(0),
                line: Some(line),
            };
            assert_eq!(location, expected, "{rst}");
        }

        // Trees no source gives here: each node with its ancestors, the
        // parent first, and the line of the one docutils locates.
        let at_line = |kind, line| Node::elem(kind, Span { line, ..Span::ZERO });
        let paragraph = at_line(kinds::PARAGRAPH, 7);
        let rows = [
            (
                at_line(kinds::EMPHASIS, 8),
                vec![paragraph.clone()],
                Some(7),
            ),
            (at_line(kinds::IMAGE, 0), vec![paragraph], Some(7)),
            (
                at_line(kinds::TEXT, 8),
                vec![at_line("versionmodified", 7)],
                Some(7),
            ),
            (
                at_line(kinds::ENTRY, 6),
                vec![at_line("desc_content", 5), at_line(kinds::DOCUMENT, 1)],
                None,
            ),
        ];
        for (node, ancestors, line) in rows {
            let expected = WriteLoc {
                source: line.map(|_| 0),
                line,
            };
            let location = nearest_location(&node, ancestors.iter());
            assert_eq!(location, expected, "{}", node.kind);
        }
    }

    // oracle: the first records of the version changes with content in
    // `S5b/plan5b2/probes/p07_vchange.out` print `<path>::`.
    #[test]
    fn a_location_is_spelled_for_the_logger_and_for_the_reporter() {
        let (dir, config) = test_config("", &[]);
        let writer = WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config);
        let doctree = Doctree {
            root: Node::elem(kinds::DOCUMENT, Span::ZERO),
            sources: vec![INDEX.to_string(), "part.inc".to_string()],
        };
        let cx = WriteCx {
            config: &writer,
            docname: "index",
            doctree: &doctree,
            source_path: Path::new("own.rst"),
            srcdir: Path::new("<SRCDIR>"),
            env: &BuildEnvironment::default(),
            uris: UriPolicy::new(BuilderKind::Html),
            imgpath: "_images",
            images: &NO_IMAGES,
            dlpath: "_downloads",
        };
        let included = Path::new("<SRCDIR>").join("part.inc");
        for (source, line, logger, reporter) in [
            (
                Some(0),
                None,
                Location::Verbatim(format!("{INDEX}:")),
                INDEX,
            ),
            (
                Some(1),
                Some(4),
                Location::Path {
                    path: included.display().to_string(),
                    line: Some(4),
                },
                "part.inc",
            ),
            (None, None, Location::None, "own.rst"),
        ] {
            let location = WriteLoc { source, line };
            assert_eq!(location.logger(&cx), logger);
            assert_eq!(location.reporter(&cx), (reporter.to_string(), line));
        }
    }

    // oracle: `S5b/plan5b2/probes/p07_sysmsg.out`: the page's `<pre>` keeps
    // the blank line.
    #[test]
    fn the_echo_of_an_invalid_substitution_keeps_its_blank_lines() {
        const TEXT: &str = "Substitution definition \"x\" empty or invalid.";
        for (rst, echo) in [
            (
                "Para.\n\n.. |x| image::\n\n\nNext |x|.\n",
                ".. |x| image::\n\n",
            ),
            (
                "Para.\n\n.. |x| unknown:: a\n   b\n\n\n",
                ".. |x| unknown:: a\n   b\n\n",
            ),
        ] {
            let doctree = resolved(rst, "keep_warnings = True\n");
            let is = |node: &Node| {
                node.kind == kinds::SYSTEM_MESSAGE && node.children[0].astext() == TEXT
            };
            let (message, _) = find(&doctree.root, &is).unwrap();
            assert_eq!(message.children[1].kind, kinds::LITERAL_BLOCK);
            assert_eq!(message.children[1].astext(), echo);
        }
    }
}
