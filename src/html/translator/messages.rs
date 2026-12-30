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
use crate::doctree::{kinds, Node, Stamped};
use crate::rst::{LogLocation, SphinxCrash};
use crate::transforms::location::span_rule;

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
    /// location, or the one that has knows its line alone.
    pub(crate) source: Option<u16>,
    /// `None` for a source without a line.
    pub(crate) line: Option<u32>,
}

impl WriteLoc {
    /// `get_node_location(node)`, which locates a logger record
    /// (`SP/sphinx/util/logging.py:554-562`).
    pub(crate) fn logger(self, cx: &WriteCx<'_>) -> Location {
        match (self.source, self.line) {
            (Some(source), line) => {
                LogLocation::render_node(&cx.doctree.sources, cx.srcdir, source, line.unwrap_or(0))
            }
            (None, Some(line)) => Location::Verbatim(format!("<unknown>:{line}")),
            (None, None) => Location::None,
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
pub(crate) fn written_location(tr: &Translator<'_>, node: &Node) -> WriteLoc {
    nearest_location(node, tr.ancestors())
}

/// Where the source of `node` is, or that of its nearest ancestor with a
/// line: the location of a crash report, which Sphinx's traceback has
/// nothing like. Unlike [`written_location`], it points at the markup also
/// where docutils knows no line, or counts it in a csv-table cell.
pub(crate) fn markup_location(tr: &Translator<'_>, node: &Node) -> WriteLoc {
    nearest_markup(node, tr.ancestors())
}

/// [`markup_location`] of a node with these ancestors, the parent first.
fn nearest_markup<'t>(node: &'t Node, ancestors: impl Iterator<Item = &'t Node>) -> WriteLoc {
    nearest(node, ancestors, |node, parent| {
        ruled(node, parent).filter(|at| at.line.is_some())
    })
}

/// [`written_location`] of a node with these ancestors, the parent first.
pub(super) fn nearest_location<'t>(
    node: &'t Node,
    ancestors: impl Iterator<Item = &'t Node>,
) -> WriteLoc {
    nearest(node, ancestors, |node, parent| {
        node.stamped().or_else(|| ruled(node, parent))
    })
}

fn ruled(node: &Node, parent: Option<&Node>) -> Option<Stamped> {
    span_rule(
        node.kind,
        node.span,
        parent.map(|parent| (parent.kind, parent.span)),
    )
}

/// The first location `own` gives `node` or one of its ancestors, each with
/// its parent. One with neither a source nor a line is none. In a resolved
/// toctree the search begins at the `compound` around it.
fn nearest<'t>(
    node: &'t Node,
    ancestors: impl Iterator<Item = &'t Node>,
    own: impl Fn(&Node, Option<&Node>) -> Option<Stamped>,
) -> WriteLoc {
    let path: Vec<_> = std::iter::once(node).chain(ancestors).collect();
    let toctree = path.iter().rposition(|node| is_resolved_toctree(node));
    let start = toctree.map_or(0, |toctree| toctree + 1);
    for (index, node) in path.iter().enumerate().skip(start) {
        let parent = path.get(index + 1).copied();
        if let Some(Stamped { source, line }) = own(node, parent) {
            if source.is_some() || line.is_some() {
                return WriteLoc { source, line };
            }
        }
    }
    WriteLoc::default()
}

/// Whether `node` is what the resolve puts in the place of a `toctree`. Sphinx
/// builds it without locations around copies of the titles, whose inline nodes
/// have none either; here a copy keeps the lines of the title's own document.
fn is_resolved_toctree(node: &Node) -> bool {
    node.kind == kinds::COMPACT_PARAGRAPH && attrs::flag(node, "toctree")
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
    use crate::doctree::messages::system_message;
    use crate::doctree::{AttrValue, Doctree, Span};
    use crate::env::BuildEnvironment;
    use crate::html::config::{HtmlConfig, WriterConfig};
    use crate::html::context::test_config;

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

    /// Six lines that define a code role, before each source below.
    const HEADER: &str = "I\n=\n\n.. role:: pyc(code)\n   :language: python\n\n";

    /// Whether a node is the `literal` of the code role over `text`, or the
    /// literal block of `text`.
    fn code(text: &'static str) -> impl Fn(&Node) -> bool {
        move |node: &Node| matches!(node.kind, "literal" | "literal_block") && node.astext() == text
    }

    /// [`written_location`] of the first node of `doctree` that `is` accepts.
    fn location_in(doctree: &Doctree, is: Is<'_>) -> WriteLoc {
        let (node, ancestors) = find(&doctree.root, is).unwrap();
        nearest_location(node, ancestors.into_iter().rev())
    }

    /// The same as Sphinx prints it, the directory of the source left out:
    /// `index.rst:7`, or `index.rst:` without a line.
    fn printed_in(doctree: &Doctree, is: Is<'_>) -> String {
        printed_in_sources(doctree, location_in(doctree, is))
    }

    fn printed_in_sources(doctree: &Doctree, location: WriteLoc) -> String {
        let WriteLoc { source, line } = location;
        let source = &doctree.sources[usize::from(source.unwrap())];
        let file = source.rsplit(['/', '\\']).next().unwrap();
        let line = line.map(|line| line.to_string()).unwrap_or_default();
        format!("{file}:{line}")
    }

    /// The doctree of `rst` in a directory with `files`, resolved.
    fn resolved_beside(rst: &str, files: &[(&str, &[u8])]) -> Doctree {
        let (dir, config) = test_config(ORACLE_CONF, files);
        let path = dir.path().join("index.rst").display().to_string();
        let read = resolved_document(rst, &path, "index", &config, Some(dir.path()));
        read.unwrap().1.doctree
    }

    /// The post-read doctree of the same document: its toctrees are not
    /// resolved yet.
    fn post_read_beside(rst: &str, files: &[(&str, &[u8])]) -> Doctree {
        let (dir, config) = test_config(ORACLE_CONF, files);
        let path = dir.path().join("index.rst").display().to_string();
        let read = resolved_document(rst, &path, "index", &config, Some(dir.path()));
        read.unwrap().0.outcome.output.doctree
    }

    /// The location of each toctree wrapper below `node`, whose ancestors
    /// are `above`, the root first.
    fn wrappers<'t>(node: &'t Node, above: &mut Vec<&'t Node>) -> Vec<WriteLoc> {
        if node.attrs.classes.iter().any(|c| c == "toctree-wrapper") {
            return vec![nearest_location(node, above.iter().rev().copied())];
        }
        above.push(node);
        let children = node.children.iter();
        let found = children.flat_map(|child| wrappers(child, above)).collect();
        above.pop();
        found
    }

    /// The rows of `rows` (a source after [`HEADER`], and where each code
    /// role in it is located) that differ.
    fn misplaced(files: &[(&str, &[u8])], rows: &[(&str, &[(&'static str, &str)])]) -> Vec<String> {
        let mut misplaced = Vec::new();
        for (rst, codes) in rows {
            let doctree = resolved_beside(&format!("{HEADER}{rst}"), files);
            for &(text, expected) in *codes {
                let printed = printed_in(&doctree, &code(text));
                if printed != expected {
                    misplaced.push(format!("{rst}\n{text}: {printed}, Sphinx {expected}"));
                }
            }
        }
        misplaced
    }

    // oracle: `S5b/plan5b2/probes/p07_vchange.out`.
    #[test]
    fn written_locations_follow_docutils() {
        let image = |node: &Node| node.kind == kinds::IMAGE;
        let rows: [(&str, Is<'_>, Option<u32>); 22] = [
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\nnext\n",
                &code("$ A"),
                Some(9),
            ),
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   Content :pyc:`$ C`.\n\nnext\n",
                &code("$ A"),
                None,
            ),
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   Content :pyc:`$ C`.\n\nnext\n",
                &code("$ C"),
                Some(10),
            ),
            (
                ".. versionadded:: 1.0\n\n   Content :pyc:`$ C`.\n\n   Second :pyc:`$ D`.\n\nnext\n",
                &code("$ C"),
                None,
            ),
            (
                ".. versionadded:: 1.0\n\n   Content :pyc:`$ C`.\n\n   Second :pyc:`$ D`.\n\nnext\n",
                &code("$ D"),
                Some(11),
            ),
            (
                ".. versionadded:: 1.0\n\n   - item :pyc:`$ C`\n\nnext\n",
                &code("$ C"),
                Some(9),
            ),
            // Content that ends in a list, in a directive or in a target:
            // docutils has no line for the paragraph and none for its
            // source, and the version change answers.
            (
                ".. versionadded:: 1.0\n\n   Content :pyc:`$ C`.\n\n   - item\n\nnext\n",
                &code("$ C"),
                Some(7),
            ),
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   - item\n\nnext\n",
                &code("$ A"),
                Some(7),
            ),
            (
                ".. versionadded:: 1.0\n\n   Content :pyc:`$ C`.\n\n   .. code-block:: python\n\n      x = 1\n\nnext\n",
                &code("$ C"),
                Some(7),
            ),
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   .. code-block:: python\n\n      x = 1\n\nnext\n",
                &code("$ A"),
                Some(7),
            ),
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   .. _tt:\n\nnext\n",
                &code("$ A"),
                Some(7),
            ),
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`::\n\n   P::\n\n     x = 1\n\nnext\n",
                &code("$ A"),
                None,
            ),
            (
                ".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   P::\n\nnext\n",
                &code("$ A"),
                Some(10),
            ),
            (
                "+--------------------------+\n| .. versionadded:: 1.0    |\n|    Arg :pyc:`$ A`.       |\n|                          |\n| next                     |\n+--------------------------+\n",
                &code("$ A"),
                Some(10),
            ),
            (
                ".. list-table:: Cap\n\n   * - a\n     - x\n\n       .. versionadded:: 1.0\n          Arg :pyc:`$ A`.\n\n       next\n",
                &code("$ A"),
                Some(14),
            ),
            (
                ".. versionremoved:: 1.0\n   Arg :pyc:`$ A`.\n\nnext\n",
                &code("$ A"),
                Some(9),
            ),
            (
                ".. py:function:: f()\n\n   .. versionadded:: 1.0\n      Arg :pyc:`$ A`.\n\n   next\n",
                &code("$ A"),
                Some(11),
            ),
            (
                "Plain :pyc:`$ P`\ncontinued :pyc:`$ Q`.\n\n- item :pyc:`$ R`\n",
                &code("$ P"),
                Some(7),
            ),
            (
                "Plain :pyc:`$ P`\ncontinued :pyc:`$ Q`.\n\n- item :pyc:`$ R`\n",
                &code("$ Q"),
                Some(7),
            ),
            (
                "Plain :pyc:`$ P`\ncontinued :pyc:`$ Q`.\n\n- item :pyc:`$ R`\n",
                &code("$ R"),
                Some(10),
            ),
            (
                ".. versionadded:: 1.0\n   Arg |s|.\n\nnext\n\n.. |s| image:: bad.png\n   :scale: 50\n",
                &image,
                Some(12),
            ),
            // The text of a node, from the paragraph around it.
            (
                "Plain\n*continued*\n",
                &|node: &Node| node.text.as_deref() == Some("continued"),
                Some(7),
            ),
        ];
        for (rst, is, line) in rows {
            let doctree = resolved(&format!("{HEADER}{rst}"), "");
            let expected = WriteLoc {
                source: Some(0),
                line,
            };
            assert_eq!(location_in(&doctree, is), expected, "{rst}");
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

    // oracle (Sphinx 9.1.0): the location of the warning for the text of each
    //   code role, which does not lex as Python.
    #[test]
    fn written_locations_in_csv_cells_follow_docutils() {
        let nested: &[u8] = b"\"a\", \"x\n\n.. csv-table:: In\n   :quote: '\n\n   'p', 'q\n\n   :pyc:`$ N`'\n\ny :pyc:`$ O`\"\n";
        let files: [(&str, &[u8]); 3] = [
            ("data.csv", b"\"a\", \":pyc:`$ D`\"\n\"c\", \"para\n\n.. code-block:: python\n\n   a = 1\n\nlast :pyc:`i`\nline\"\n"),
            ("nested.csv", nested),
            ("part.inc", b"Inc.\n\nInc :pyc:`$ I`.\n"),
        ];
        let rows: &[(&str, &[(&'static str, &str)])] = &[
            (
                ".. csv-table:: Cap\n\n   \"a\", \"b\"\n   \"c\", \"para\n\n   .. code-block:: python\n\n      a = 1\n\n   last :pyc:`i`\n   line\"\n",
                &[("i", "index.rst:7")],
            ),
            (
                ".. csv-table:: Cap\n   :file: data.csv\n",
                &[("$ D", "data.csv:1"), ("i", "data.csv:7")],
            ),
            (
                ".. csv-table:: Cap :pyc:`$ C`\n   :header: \"h1\", \":pyc:`$ H`\"\n\n   \"a\", \":pyc:`$ D`\"\n",
                &[
                    ("$ C", "index.rst:7"),
                    ("$ H", "index.rst:1"),
                    ("$ D", "index.rst:1"),
                ],
            ),
            // A csv table in a cell: its cells count from its own rows, and
            // what follows it counts from the outer cell.
            (
                ".. csv-table:: Cap\n\n   \"a\", \"x\n\n   .. csv-table:: In\n\n      'p', 'q\n\n      :pyc:`$ N`'\n      :quote: \n\n   y :pyc:`$ O`\"\n",
                &[("$ N", "index.rst:1"), ("$ O", "index.rst:10")],
            ),
            (
                ".. csv-table:: Cap\n\n   \"a\", \"x\n\n   .. csv-table:: In\n      :quote: '\n\n      'p', 'q\n\n      :pyc:`$ N`'\n\n   y :pyc:`$ O`\"\n",
                &[("$ N", "index.rst:3"), ("$ O", "index.rst:10")],
            ),
            (
                ".. csv-table:: Cap\n   :file: nested.csv\n",
                &[("$ N", "nested.csv:3"), ("$ O", "nested.csv:10")],
            ),
            // A version change, whose paragraph docutils stamps where the
            // cell's machine stands.
            (
                ".. csv-table:: Cap\n\n   \"a\", \"x\n\n   .. versionadded:: 1.0\n      Arg :pyc:`$ A`.\n\n   next\"\n",
                &[("$ A", "index.rst:5")],
            ),
            (
                ".. csv-table:: Cap\n\n   \"a\", \"x\n\n   .. versionadded:: 1.0\n\n      Con :pyc:`$ A`.\n\n   next\"\n",
                &[("$ A", "index.rst:")],
            ),
            (
                ".. csv-table:: Cap\n\n   \"a\", \"x\n\n   +-------------+\n   | :pyc:`$ G`  |\n   +-------------+\"\n",
                &[("$ G", "index.rst:4")],
            ),
            (
                ".. csv-table:: Cap\n\n   \"a\", \"x\n\n   - item\n\n     more :pyc:`$ L`\n\n   :f :pyc:`$ F`: body :pyc:`$ B`\n\n   term :pyc:`$ T`\n     def :pyc:`$ E`\n\n   | li\n   | ln :pyc:`$ K`\n\n   -o OPT  opt :pyc:`$ P`\n\n   .. rubric:: R :pyc:`$ R`\n\n   .. topic:: To :pyc:`$ U`\n\n      body\n\n   .. parsed-literal::\n\n      p :pyc:`$ V`\n\n   .. code-block:: python\n      :caption: c :pyc:`$ W`\n\n      z = $\"\n",
                &[
                    ("$ L", "index.rst:5"),
                    ("$ F", "index.rst:7"),
                    ("$ B", "index.rst:7"),
                    ("$ T", "index.rst:9"),
                    ("$ E", "index.rst:10"),
                    ("$ K", "index.rst:13"),
                    ("$ P", "index.rst:15"),
                    ("$ R", "index.rst:"),
                    ("$ V", "index.rst:33"),
                    ("$ W", "index.rst:27"),
                ],
            ),
        ];
        let misplaced = misplaced(&files, rows);
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
    }

    // oracle (Sphinx 9.1.0): as above.
    #[test]
    fn written_locations_in_containers_follow_docutils() {
        let files: [(&str, &[u8]); 1] = [("x.png", b"x")];
        let rows: &[(&str, &[(&'static str, &str)])] = &[
            (
                ":field :pyc:`n = $`: body :pyc:`b = $`\n\nterm :pyc:`t = $`\n   definition :pyc:`d = $`\n\n.. rubric:: Rub :pyc:`r = $`\n\n| line :pyc:`l = $`\n\n.. figure:: x.png\n\n   Caption :pyc:`f = $`\n",
                &[
                    ("n = $", "index.rst:7"),
                    ("b = $", "index.rst:7"),
                    ("t = $", "index.rst:9"),
                    ("d = $", "index.rst:10"),
                    ("r = $", "index.rst:13"),
                    ("l = $", "index.rst:14"),
                    ("f = $", "index.rst:18"),
                ],
            ),
            (
                ".. rubric:: Rub :pyc:`r = $`\n",
                &[("r = $", "index.rst:7")],
            ),
            (
                ".. rubric:: Rub :pyc:`r = $`\n   :class: k\n\nnext\n",
                &[("r = $", "index.rst:")],
            ),
            (
                ".. note::\n\n   .. rubric:: Rub :pyc:`r = $`\n\n   next\n",
                &[("r = $", "index.rst:")],
            ),
            (
                "- x\n\n  .. rubric:: Rub :pyc:`r = $`\n\n  next\n",
                &[("r = $", "index.rst:")],
            ),
            (
                ".. glossary::\n\n   te :pyc:`t = $`\n      def :pyc:`d = $`\n\nnext\n",
                &[("t = $", "index.rst:8"), ("d = $", "index.rst:10")],
            ),
            (
                ".. centered:: C :pyc:`c = $`\n\nnext\n",
                &[("c = $", "index.rst:8")],
            ),
            (
                ".. hlist::\n\n   * a :pyc:`c = $`\n   * b\n\nnext\n",
                &[("c = $", "index.rst:9")],
            ),
            (
                ".. line-block::\n\n   a\n   b :pyc:`c = $`\n\nnext\n",
                &[("c = $", "index.rst:8")],
            ),
            (
                ".. admonition:: T :pyc:`c = $`\n\n   b\n\nnext\n",
                &[("c = $", "index.rst:7")],
            ),
            (
                ".. topic:: T :pyc:`c = $`\n\n   b\n\n.. sidebar:: S :pyc:`s = $`\n   :subtitle: U :pyc:`u = $`\n\n   b\n\nnext\n",
                &[
                    ("c = $", "index.rst:7"),
                    ("s = $", "index.rst:11"),
                    ("u = $", "index.rst:11"),
                ],
            ),
            (
                ".. code-block:: python\n   :caption: c :pyc:`c = $`\n\n   x = 1\n\n.. table:: T :pyc:`s = $`\n\n   == ==\n   a  b\n   == ==\n\nnext\n",
                &[("c = $", "index.rst:7"), ("s = $", "index.rst:12")],
            ),
            (
                ".. figure:: x.png\n\n   Cap\n\n   Leg :pyc:`l = $`\n\n.. epigraph::\n\n   q\n\n   -- at :pyc:`a = $`\n\nnext\n",
                &[("l = $", "index.rst:11"), ("a = $", "index.rst:17")],
            ),
            (
                ".. parsed-literal::\n\n   a :pyc:`l = $`\n\n.. note::\n\n   .. parsed-literal::\n\n      a :pyc:`m = $`\n\nnext\n",
                &[("l = $", "index.rst:9"), ("m = $", "index.rst:15")],
            ),
            (
                "-o  opt :pyc:`o = $`\n\n[1]_ [c]_\n\n.. [1] f :pyc:`f = $`\n.. [c] c :pyc:`c = $`\n",
                &[
                    ("o = $", "index.rst:7"),
                    ("f = $", "index.rst:11"),
                    ("c = $", "index.rst:12"),
                ],
            ),
            (
                ".. seealso:: A :pyc:`a = $`\n\n.. note:: N :pyc:`n = $`\n   more :pyc:`m = $`\n\nnext\n",
                &[
                    ("a = $", "index.rst:7"),
                    ("n = $", "index.rst:9"),
                    ("m = $", "index.rst:9"),
                ],
            ),
            // The text of a Python field whose body is one paragraph goes into
            // a paragraph without a location, and the description around it
            // has none either: the section answers.
            (
                ".. py:function:: f(a)\n\n   :param a: text :pyc:`p = $`\n   :returns: r :pyc:`r = $`\n",
                &[("p = $", "index.rst:2"), ("r = $", "index.rst:2")],
            ),
        ];
        let misplaced = misplaced(&files, rows);
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
    }

    /// Sphinx puts the body of a Python field into a paragraph of its own: the
    /// inline nodes of a body of one paragraph, else the blocks as they are,
    /// each where docutils parsed it.
    //
    // oracle (Sphinx 9.1.0): `get_node_location` of each code role and literal
    //   block after `get_and_resolve_doctree`.
    #[test]
    fn written_locations_in_a_python_field_follow_docutils() {
        let rows: &[(&str, &[(&'static str, &str)])] = &[
            (
                ".. py:function:: f(a)\n\n   :returns: t :pyc:`$ A`\n\n      .. code-block:: python\n\n         $ C\n",
                &[("$ A", "index.rst:9"), ("$ C", "index.rst:11")],
            ),
            (
                ".. py:function:: f(a)\n\n   :returns:\n      .. code-block:: python\n\n         $ C\n",
                &[("$ C", "index.rst:10")],
            ),
            (
                ".. py:function:: f(a)\n\n   :param a: t :pyc:`$ A`\n\n      u :pyc:`$ B`\n      v\n\n      w :pyc:`$ C`\n",
                &[("$ A", "index.rst:9"), ("$ B", "index.rst:11"), ("$ C", "index.rst:14")],
            ),
            (
                ".. py:function:: f(a)\n\n   :param a: t :pyc:`$ A`\n      u :pyc:`$ B`\n   :returns:\n      r :pyc:`$ C`\n",
                &[("$ A", "index.rst:2"), ("$ B", "index.rst:2"), ("$ C", "index.rst:2")],
            ),
            (
                ".. py:function:: f(a)\n\n   :raises E: t\n\n      ::\n\n        $ L\n\n      - i :pyc:`$ A`\n\n      last :pyc:`$ B`\n",
                &[("$ L", "index.rst:13"), ("$ A", "index.rst:15"), ("$ B", "index.rst:17")],
            ),
            (
                ".. csv-table::\n\n   \"a\", \"x\n\n   .. py:function:: f(a)\n\n      :returns: t :pyc:`$ A`\n\n         .. code-block:: python\n\n            $ C\"\n",
                &[("$ A", "index.rst:5"), ("$ C", "index.rst:7")],
            ),
        ];
        let misplaced = misplaced(&[], rows);
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
        // docutils gives these blocks no location there: the section answers.
        for (kind, block) in [
            (kinds::TABLE, "== ==\n      a  b\n      == ==\n"),
            (kinds::COMMENT, ".. A comment.\n"),
        ] {
            let rst = format!("{HEADER}.. py:function:: f(a)\n\n   :returns: t\n\n      {block}");
            let doctree = resolved_beside(&rst, &[]);
            let printed = printed_in(&doctree, &|node: &Node| node.kind == kind);
            assert_eq!(printed, "index.rst:2", "{rst}");
        }
    }

    /// The machine that reads a version change stops on the last line of the
    /// directive's block, and the blank lines after it are the block's, also
    /// where the change ends a list item or another container. Only the
    /// content of a directive ends before them.
    //
    // oracle (Sphinx 9.1.0): `get_node_location` of each code role after
    //   `get_and_resolve_doctree`.
    #[test]
    fn a_version_change_that_ends_its_container_is_located_after_the_blank_lines() {
        let files: [(&str, &[u8]); 1] = [(
            "item.inc",
            b"- a\n\n  .. versionadded:: 1.0\n     Arg :pyc:`$ A`.\n",
        )];
        let rows: &[(&str, &[(&'static str, &str)])] = &[
            (
                "- .. versionadded:: 1.0\n     Arg :pyc:`$ A`.\n\nnext\n",
                &[("$ A", "index.rst:9")],
            ),
            (
                "* a\n\n  .. versionadded:: 1.0\n     Arg :pyc:`$ A`.\n\n\n\nnext\n",
                &[("$ A", "index.rst:13")],
            ),
            (
                "- .. versionadded:: 1.0\n     Arg :pyc:`$ A`.",
                &[("$ A", "index.rst:8")],
            ),
            (
                "- .. versionadded:: 1.0\n     Arg :pyc:`$ A`.\n\n\n",
                &[("$ A", "index.rst:10")],
            ),
            (
                "term\n   Def.\n\n   .. versionadded:: 1.0\n      Arg :pyc:`$ A`.\n\nnext\n",
                &[("$ A", "index.rst:12")],
            ),
            (
                "P.\n\n   Q.\n\n   .. versionadded:: 1.0\n      Arg :pyc:`$ A`.\n\nnext\n",
                &[("$ A", "index.rst:13")],
            ),
            (
                "P.\n\n   Q.\n\n   .. versionadded:: 1.0\n      Arg :pyc:`$ A`.\n\n   -- Me\n\nnext\n",
                &[("$ A", "index.rst:13")],
            ),
            (
                "- a\n\n  .. note::\n\n     b\n\n     .. versionadded:: 1.0\n        Arg :pyc:`$ A`.\n\nnext\n",
                &[("$ A", "index.rst:14")],
            ),
            (
                ".. note::\n\n   - a\n\n     .. versionadded:: 1.0\n        Arg :pyc:`$ A`.\n\nnext\n",
                &[("$ A", "index.rst:12")],
            ),
            (
                ".. note::\n\n   - a\n\n     .. versionadded:: 1.0\n        Arg :pyc:`$ A`.\n\n   more\n\nnext\n",
                &[("$ A", "index.rst:13")],
            ),
            (
                ".. note:: - a\n\n     .. versionadded:: 1.0\n        Arg :pyc:`$ A`.\n\n   more\n\nnext\n",
                &[("$ A", "index.rst:11")],
            ),
            (
                ".. include:: item.inc\n\nnext\n",
                &[("$ A", "item.inc:5")],
            ),
            (
                "- x\n\n  .. include:: item.inc\n\nnext\n",
                &[("$ A", "item.inc:5")],
            ),
            (
                ".. note::\n   .. include:: item.inc\n\nnext\n",
                &[("$ A", "item.inc:5")],
            ),
            // In a csv-table cell, a table cell and a glossary definition the
            // lines are not the document's.
            (
                ".. csv-table:: Cap\n\n   \"a\", \"- b\n\n     .. versionadded:: 1.0\n        Arg :pyc:`$ A`.\n\n   more\"\n",
                &[("$ A", "index.rst:5")],
            ),
            (
                ".. csv-table:: Cap\n\n   \"a\", \"- b\n\n     .. versionadded:: 1.0\n        Arg :pyc:`$ A`.\"\n",
                &[("$ A", "index.rst:4")],
            ),
            (
                ".. csv-table:: Cap\n\n   \"a\", \".. include:: item.inc\n\n   more\"\n",
                &[("$ A", "item.inc:5")],
            ),
            (
                "+------------------------------+\n| - a                          |\n|                              |\n|   .. versionadded:: 1.0      |\n|      Arg :pyc:`$ A`.         |\n|                              |\n| more                         |\n+------------------------------+\n",
                &[("$ A", "index.rst:12")],
            ),
            // The first change ends a definition, the last the directive.
            (
                ".. glossary::\n\n   te\n      d\n\n      .. versionadded:: 1.0\n         Arg :pyc:`$ A`.\n\n\n   tf\n      - e\n\n        .. versionadded:: 1.0\n           Arg :pyc:`$ B`.\n\n      m\n\n   tg\n      - e\n\n        .. versionadded:: 1.0\n           Arg :pyc:`$ C`.\n\nnext\n",
                &[("$ A", "index.rst:15"), ("$ B", "index.rst:21"), ("$ C", "index.rst:28")],
            ),
        ];
        let misplaced = misplaced(&files, rows);
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
    }

    /// A section stands on its underline, with an overline too, and so do its
    /// title and the text of a Python field below it.
    //
    // oracle (Sphinx 9.1.0): `get_node_location` of each code role after
    //   `get_and_resolve_doctree`.
    #[test]
    fn written_locations_at_a_section_are_on_its_underline() {
        let files: [(&str, &[u8]); 1] = [(
            "over.inc",
            b"x\n\n====\nUUUU\n====\n\n.. py:function:: f(a)\n\n   :param a: t :pyc:`$ A`\n",
        )];
        let rows: &[(&str, &[(&'static str, &str)])] = &[
            (
                "====================\nU :pyc:`$ A`\n====================\n\nx\n",
                &[("$ A", "index.rst:9")],
            ),
            (
                "U :pyc:`$ A`\n====================\n\nx\n",
                &[("$ A", "index.rst:8")],
            ),
            (
                "====\nUUUU\n====\n\n.. py:function:: f(a)\n\n   :param a: t :pyc:`$ A`\n   :returns: r :pyc:`$ B`\n\n.. versionadded:: 1.0\n   Arg :pyc:`$ C`.\n\nnext\n",
                &[("$ A", "index.rst:9"), ("$ B", "index.rst:9"), ("$ C", "index.rst:18")],
            ),
            (
                "UUUU\n====\n\n.. py:function:: f(a)\n\n   :param a: t :pyc:`$ A`\n   :returns: r :pyc:`$ B`\n\n.. versionadded:: 1.0\n   Arg :pyc:`$ C`.\n\nnext\n",
                &[("$ A", "index.rst:8"), ("$ B", "index.rst:8"), ("$ C", "index.rst:17")],
            ),
            (
                ".. include:: over.inc\n",
                &[("$ A", "over.inc:5")],
            ),
        ];
        let misplaced = misplaced(&files, rows);
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
    }

    /// The locations go where the read and the resolve take their nodes: out
    /// of an `only`, in from an included file, into a copy of a
    /// substitution's text.
    //
    // oracle (Sphinx 9.1.0): `get_node_location` of each code role after
    //   `get_and_resolve_doctree`.
    #[test]
    fn written_locations_follow_the_nodes_that_move() {
        let files: [(&str, &[u8]); 1] = [(
            "change.inc",
            b"Inc.\n\n.. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n.. csv-table:: Cap\n\n   \"a\", \"x\n\n   y :pyc:`$ B`\"\n\nEnd.\n",
        )];
        let rows: &[(&str, &[(&'static str, &str)])] = &[
            (
                ".. only:: html\n\n   .. versionadded:: 1.0\n      Arg :pyc:`$ A`.\n\n   .. csv-table:: Cap\n\n      \"a\", \"x\n\n      y :pyc:`$ B`\"\n\nnext\n",
                &[("$ A", "index.rst:11"), ("$ B", "index.rst:3")],
            ),
            (
                ".. include:: change.inc\n\nnext\n",
                &[("$ A", "change.inc:5"), ("$ B", "change.inc:3")],
            ),
            (
                ".. note::\n\n   .. include:: change.inc\n\nnext\n",
                &[("$ A", "change.inc:5"), ("$ B", "change.inc:3")],
            ),
            (
                ".. versionadded:: 1.0\n   Arg |s|.\n\nnext\n\n.. |s| replace:: x :pyc:`$ S`\n",
                &[("$ S", "index.rst:9")],
            ),
            (
                ".. csv-table:: Cap\n\n   \"a\", \"x\n\n   y |s|\"\n\n.. |s| replace:: x :pyc:`$ S`\n",
                &[("$ S", "index.rst:3")],
            ),
            (
                ".. glossary::\n\n   term\n      .. versionadded:: 1.0\n         Arg :pyc:`$ A`.\n\n      more\n\nnext\n",
                &[("$ A", "index.rst:12")],
            ),
        ];
        let misplaced = misplaced(&files, rows);
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
    }

    /// The `compound` around a body toctree has no line of its own: docutils
    /// gives it the line its parser stands on when a section or the document
    /// takes it, the source alone after an option block, and nothing in a
    /// container that is not in the document yet, which answers in its place.
    //
    // oracle (Sphinx 9.1.0): `get_node_location` of each `compound` of the
    //   pickled doctree.
    #[test]
    fn a_toctree_wrapper_is_located_where_docutils_takes_it() {
        /// `text`, each line but the empty ones `width` columns in.
        fn indented(width: usize) -> String {
            let toctree = [".. toctree::", "", "b"];
            let lines = toctree
                .iter()
                .zip([0, 0, 3])
                .map(|(line, more)| match *line {
                    "" => "\n".to_string(),
                    line => format!("{}{line}\n", " ".repeat(width + more)),
                });
            lines.collect()
        }
        let (two, three, seven) = (indented(2), indented(3), indented(7));
        let part = format!("Inc.\n\n{}\nEnd of inc.\n", indented(0));
        let files: [(&str, &[u8]); 2] = [
            ("b.rst", b"B\n=\n\nSub\n---\n\ntext\n"),
            ("part.inc", part.as_bytes()),
        ];
        let plain = |rest: &str| format!(".. toctree::\n\n   b\n{rest}");
        let option = |option: &str| format!(".. toctree::\n   {option}\n\n   b\n\nAfter.\n");
        let within = |head: &str, toctree: &str| format!("{head}\n\n{toctree}\nAfter.\n");
        let rows: [(String, &[&str]); 29] = [
            (plain("After.\n"), &["index.rst:6"]),
            (plain("\n\nAfter.\n"), &["index.rst:8"]),
            (
                format!("Sub\n---\n\n{}", plain("\nAfter.\n")),
                &["index.rst:10"],
            ),
            (within(".. note::", &three), &["index.rst:4"]),
            (within("- item", &two), &["index.rst:4"]),
            (within("1. item", &three), &["index.rst:4"]),
            (within("Para.", &three), &["index.rst:6"]),
            (format!("term\n{three}\nAfter.\n"), &["index.rst:5"]),
            (within(":field: x", &three), &["index.rst:4"]),
            (within(".. only:: html", &three), &["index.rst:8"]),
            (within(".. versionadded:: 1.0", &three), &["index.rst:8"]),
            (within(".. container:: c", &three), &["index.rst:4"]),
            (within(".. compound::", &three), &["index.rst:4"]),
            (within(".. topic:: T", &three), &["index.rst:4"]),
            (within(".. sidebar:: S", &three), &["index.rst:4"]),
            (
                format!(".. list-table::\n\n   * - {}\nAfter.\n", seven.trim_start()),
                &["index.rst:2"],
            ),
            (within("Ref [1]_.\n\n.. [1] note", &three), &["index.rst:6"]),
            (
                ".. include:: part.inc\n\nAfter.\n".to_string(),
                &["part.inc:6"],
            ),
            (option(":caption: Cap\n   :name: tt"), &["index.rst:"]),
            (option(":hidden:"), &["index.rst:"]),
            (option(":caption: Cap"), &["index.rst:"]),
            (option(":name: tt"), &["index.rst:"]),
            (option(":maxdepth: 1"), &["index.rst:"]),
            (option(":numbered:"), &["index.rst:"]),
            (option(":titlesonly:"), &["index.rst:"]),
            (
                ".. note::\n\n   .. toctree::\n      :caption: Cap\n\n      b\n\nAfter.\n"
                    .to_string(),
                &["index.rst:4"],
            ),
            (
                ".. toctree::\n\n   Other <b>\n\nAfter.\n".to_string(),
                &["index.rst:7"],
            ),
            (
                format!("{}\n{}", plain(""), plain("\nAfter.\n")),
                &["index.rst:7", "index.rst:11"],
            ),
            (".. toctree::\n\n   b".to_string(), &["index.rst:6"]),
        ];
        let rows = rows
            .into_iter()
            .map(|(rst, expected)| (format!("Root\n====\n\n{rst}"), expected));
        // The document has no title: the wrapper is its first node.
        let untitled: &[&str] = &["index.rst:4"];
        let mut misplaced = Vec::new();
        for (rst, expected) in rows.chain([(plain("\nAfter.\n"), untitled)]) {
            let doctree = post_read_beside(&rst, &files);
            let printed = wrappers(&doctree.root, &mut Vec::new())
                .into_iter()
                .map(|location| printed_in_sources(&doctree, location))
                .collect::<Vec<_>>();
            if printed != expected {
                misplaced.push(format!("{rst}\n{printed:?}, Sphinx {expected:?}"));
            }
        }
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
    }

    /// Puts what the resolve makes of an entry in the place of each toctree
    /// below `node`: a title of another document, whose nodes have the lines
    /// of that document, 18 here. True when there was one.
    fn resolve_toctrees(node: &mut Node) -> bool {
        let line_18 = |kind, children| {
            let span = Span {
                line: 18,
                ..Span::ZERO
            };
            let mut node = Node::elem(kind, span);
            node.children = children;
            node
        };
        let mut found = false;
        for child in &mut node.children {
            if child.kind == kinds::TOCTREE {
                let title = vec![Node::text_node("$ T", Span::ZERO)];
                let mut entry = line_18("literal", title);
                for kind in ["reference", "compact_paragraph", "list_item", "bullet_list"] {
                    entry = line_18(kind, vec![entry]);
                }
                let mut resolved = Node::elem("compact_paragraph", Span::ZERO);
                resolved.set("toctree", AttrValue::Int(1));
                resolved.children = vec![entry];
                *child = resolved;
                found = true;
            } else {
                found |= resolve_toctrees(child);
            }
        }
        found
    }

    // oracle (Sphinx 9.1.0): a project of each source and of `b.rst`, whose
    // title holds a code role with a lexing error on line 13.
    #[test]
    fn nodes_below_a_toctree_wrapper_have_no_location() {
        let part = b"Inc.\n\n.. toctree::\n\n   b\n\nEnd of inc.\n";
        let files: [(&str, &[u8]); 2] = [("b.rst", b"B\n=\n\nx\n"), ("part.inc", part)];
        for (rst, expected) in [
            (".. toctree::\n\n   b\n\nAfter.\n", "index.rst:7"),
            // The wrapper has neither a source nor a line: the note answers.
            (
                ".. note::\n\n   .. toctree::\n\n      b\n\nAfter.\n",
                "index.rst:4",
            ),
            (
                ".. toctree::\n   :maxdepth: 1\n\n   b\n\nAfter.\n",
                "index.rst:",
            ),
            (".. include:: part.inc\n\nAfter.\n", "part.inc:6"),
            (
                ".. compound::\n   :class: toctree-wrapper\n\n   Para.\n\n   .. toctree::\n\n      b\n\nAfter.\n",
                "index.rst:4",
            ),
        ] {
            let mut doctree = post_read_beside(&format!("Root\n====\n\n{rst}"), &files);
            assert!(resolve_toctrees(&mut doctree.root), "{rst}");
            assert_eq!(printed_in(&doctree, &code("$ T")), expected, "{rst}");
            // The report of a crash looks for a line of this document too.
            let (node, ancestors) = find(&doctree.root, &code("$ T")).unwrap();
            let crash = nearest_markup(node, ancestors.into_iter().rev());
            assert_ne!(crash.line, Some(18), "{rst}");
            assert!(crash.line.is_some(), "{rst}");
        }
    }

    /// A `compound` of the wrapper's class that is no toctree's: its nodes
    /// keep their locations.
    //
    // oracle (Sphinx 9.1.0): a project of the source.
    #[test]
    fn a_compound_with_the_class_of_a_wrapper_is_no_wrapper() {
        let rst = ".. compound::\n   :class: toctree-wrapper\n\n   a :pyc:`$ A`\n\n   .. code-block:: python\n\n      b = $\n";
        let rows: [(&str, &[(&str, &str)]); 1] =
            [(rst, &[("$ A", "index.rst:10"), ("b = $", "index.rst:12")])];
        let misplaced = misplaced(&[], &rows);
        assert!(misplaced.is_empty(), "{}", misplaced.join("\n\n"));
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
            (
                None,
                Some(3),
                Location::Verbatim("<unknown>:3".to_string()),
                "own.rst",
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
