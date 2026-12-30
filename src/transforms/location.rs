//! docutils' `get_source_line` over the transforms' arena ([DS §6.1,
//! §8.2]).
//!
//! A transform locates a message about a node where docutils locates the
//! node: `reporter.system_message(..., base_node=node)` takes
//! `utils.get_source_line(node)` (`SP/docutils/utils/__init__.py:645-654`),
//! the `(source, line)` of the first of the node and its ancestors that
//! has either, and Sphinx's `location=node` warnings walk the same way
//! (`get_node_location`, `SP/sphinx/util/logging.py:554-562`). docutils
//! keeps `source` and `line` on its node objects, where the parser stamps
//! most nodes with their span. A node's location here is the one docutils'
//! parse leaves it ([`parse_location`]: [DS §8.2]'s rules over the span,
//! unless the parse recorded it, [`DocumentState::loc_overrides`]) as
//! Sphinx's `ApplySourceWorkaround` (010) completes it
//! ([`apply_source_workaround`]).
//!
//! Neither the parse's records nor the arena outlive the read, and the
//! writer locates its own warnings at nodes. So the read ends with
//! [`stamp_locations`], which writes a node's location on the node when
//! [`span_rule`], all the writer has, gives another.

use crate::doctree::{is_text_element, kinds, Span, Stamped};
use crate::rst::block::is_inline_kind;
use crate::transforms::state::{DocLoc, DocumentState, SourceRef};
use crate::transforms::tree::{TxId, TxTree};

/// docutils `get_source_line(node)` for the node at `id`: the location of
/// the node, or of its nearest ancestor that has a source or a line, up
/// the parent links (for a detached node, up its detached subtree).
/// `DocLoc::default()` when none has either; the reporter then locates the
/// message at the state machine's final position ([DS §6.2]). The test is
/// Python's `node.source or node.line`, so a node at line 0 with no source,
/// where 010 puts a node it finds no located ancestor for, has neither.
pub fn get_source_line(tree: &TxTree, id: TxId, state: &DocumentState) -> DocLoc {
    let mut node = Some(id);
    while let Some(current) = node {
        let loc = own_location(tree, current, state);
        if loc.source.is_some() || loc.line.is_some_and(|line| line != 0) {
            return loc;
        }
        node = tree.parent(current);
    }
    DocLoc::default()
}

/// The kinds docutils never gives a location ([DS §6.1]'s census).
pub(crate) const UNLOCATED: &[&str] = &[
    kinds::DOCUMENT,
    kinds::ENTRY,
    kinds::ROW,
    kinds::TBODY,
    kinds::TGROUP,
    kinds::THEAD,
    kinds::COLSPEC,
    kinds::FIELD_BODY,
    kinds::LABEL,
    kinds::OPTION,
    kinds::OPTION_GROUP,
    kinds::DESCRIPTION,
];

/// The body elements docutils makes without a location of their own and
/// locates only where their container is in the document, which the body of
/// a field is not while it is filled.
const UNLOCATED_IN_A_FIELD: &[&str] = &[
    kinds::TABLE,
    kinds::COMMENT,
    kinds::FIELD_LIST,
    "glossary",
    "highlightlang",
];

/// Where docutils locates a node of kind `kind` at `span`, a child of
/// `parent`, as far as those three tell: what the writer takes for a node
/// without a stamp, and what [`stamp_locations`] compares the read's
/// answer with, so that the two cannot drift. `None` when docutils gives
/// the node no location of its own.
///
/// It is [`own_location`] for a node the parse recorded nothing about, but
/// for a csv-table cell, whose lines only the read knows: a title has its
/// section's, topic's or sidebar's location, and a field name and a
/// classifier the source of theirs and no line. A description and its
/// content have none, as in most containers.
pub(crate) fn span_rule(kind: &str, span: Span, parent: Option<(&str, Span)>) -> Option<Stamped> {
    let (at, line) = match (kind, parent) {
        (kinds::TITLE, Some((kinds::SECTION | "topic" | "sidebar", parent))) => {
            (parent, Some(parent.line))
        }
        (kinds::FIELD_NAME | kinds::CLASSIFIER, _) => (span, None),
        ("desc" | "desc_content", _) => return None,
        (kind, parent) if span_places(kind, parent.map(|(kind, _)| kind)) => {
            (span, Some(span.line))
        }
        _ => return None,
    };
    (at.line != 0).then_some(Stamped {
        source: Some(at.source),
        line,
    })
}

/// Whether a node of kind `kind` in a `parent` stands at its span: rules 1
/// to 3 of [`parse_location`].
fn span_places(kind: &str, parent: Option<&str>) -> bool {
    if kind == kinds::IMAGE {
        return true;
    }
    let inline_position = parent.is_some_and(|parent| match parent {
        "versionmodified" => false,
        kinds::PARAGRAPH => {
            is_inline_kind(kind) || kind == kinds::TEXT || UNLOCATED_IN_A_FIELD.contains(&kind)
        }
        _ => is_text_element(parent),
    });
    !inline_position
        && !matches!(kind, kinds::TEXT | kinds::FIELD_NAME | kinds::CLASSIFIER)
        && !UNLOCATED.contains(&kind)
        && !(kind == kinds::TITLE && matches!(parent, Some(kinds::SECTION | "topic" | "sidebar")))
}

/// Writes on each node of the document its docutils location
/// ([`crate::doctree::NodeExt::stamped`]) where [`span_rule`] gives
/// another. The last step of the read: the locations are those Sphinx
/// pickles with the doctree, which its writer reads.
pub(crate) fn stamp_locations(tree: &mut TxTree, state: &DocumentState) {
    let stamps: Vec<(TxId, Stamped)> = tree
        .findall(tree.root(), |_| true)
        .into_iter()
        .filter_map(|id| {
            let node = tree.node(id);
            let pickled = node.uid().and_then(|uid| state.pickled_locs.get(&uid));
            let loc = match pickled {
                Some(&loc) => through_remaps(loc, state),
                // The content of a description has the description's
                // location, or none as that has none: asking the parent
                // gives either. The read's own records still take its span
                // ([`parse_location`]), and so would the names of the
                // fields Sphinx makes in it, which have no span.
                None if node.kind == "desc_content" => DocLoc::default(),
                None if node.kind == kinds::FIELD_NAME && node.span.line == 0 => DocLoc::default(),
                None => own_location(tree, id, state),
            };
            let own = Stamped {
                source: loc.source.map(|SourceRef::Table(source)| source),
                line: loc.line.filter(|&line| line != 0),
            };
            let parent = tree.parent(id).map(|parent| tree.node(parent));
            let parent = parent.map(|parent| (parent.kind, parent.span));
            let ruled = span_rule(node.kind, node.span, parent).unwrap_or(Stamped {
                source: None,
                line: None,
            });
            (own != ruled).then_some((id, own))
        })
        .collect();
    for (id, stamped) in stamps {
        let ext = &mut tree.node_mut(id).ext;
        ext.get_or_insert_with(Box::default).stamped = Some(stamped);
    }
}

/// docutils' `(node.source, node.line)` of the node at `id` once Sphinx's
/// ApplySourceWorkaround (010) has run: the location docutils' parse
/// leaves it, as 010 completes it. Unlike [`get_source_line`], the node's
/// own, as a transform reading `node.line` reads it (ClassAttribute's
/// `line=pending.line`).
pub fn own_location(tree: &TxTree, id: TxId, state: &DocumentState) -> DocLoc {
    let parsed = parse_location(tree, id, state);
    apply_source_workaround(tree, id, state, parsed)
}

/// Freezes the locations ApplySourceWorkaround (010) gives the nodes of
/// the subtree at `id`, ahead of a transform that moves it under other
/// ancestors. Sphinx applies 010 once, at priority 10, and a node keeps
/// what it got there wherever it moves; this model applies 010 at every
/// lookup ([`own_location`]), reading the ancestors the node has then. A
/// node 010 completed from an ancestor that does not move with it would
/// read its new ancestors instead: DocInfo (340) moves a field body's
/// content into a topic it makes, which has no location, so a rubric 010
/// gave the field's source and line 0 would have neither. Each node 010
/// completes takes the completed location as its override
/// ([`DocumentState::loc_overrides`]), which stays what 010 made it: an
/// override with a source is final, and one without, a rubric with no
/// located ancestor, completes to the same under ancestors that have no
/// location either, as DocInfo's have none.
pub fn freeze_workaround(tree: &mut TxTree, id: TxId, state: &mut DocumentState) {
    let completed: Vec<(TxId, DocLoc)> = tree
        .findall(id, |_| true)
        .into_iter()
        .filter_map(|node| {
            let parsed = parse_location(tree, node, state);
            let done = apply_source_workaround(tree, node, state, parsed);
            (done != parsed).then_some((node, done))
        })
        .collect();
    for (node, loc) in completed {
        let uid = tree.assign_uid(node, state);
        state.loc_overrides.insert(uid, loc);
    }
}

/// docutils' `(node.source, node.line)` of the node at `id` once the parse
/// has ended, before 010: the location the parse recorded for it, if any
/// ([`DocumentState::loc_overrides`]); otherwise [DS §8.2]'s rules:
///
/// 1. a node in inline position, a child of a `TextElement`, has none, as
///    has a Text node. An `image` is the exception: docutils' Image
///    directive stamps every image it makes with its source and line
///    (`SP/docutils/parsers/rst/directives/images.py:99-101`), so an image
///    in inline position (a substitution's copy in a paragraph, or one a
///    `:target:` wraps in a `reference`) has a location of its own: its
///    override, or its span's by rule 4, both of which a deep copy keeps.
///    [DS §8.2] has it take its parent's from 010, but 010's image branch
///    applies only to an image without a source
///    (`SP/sphinx/util/nodes.py:146`). Sphinx stamps some inline kinds
///    too, through `set_source_info` (`SP/sphinx/util/docutils.py:691-695`):
///    `pending_xref` and `download_reference` (`XRefRole`,
///    `SP/sphinx/roles.py:138-139`) and `index` (`IndexRole`,
///    `SP/sphinx/domains/index.py:113-116`). Those are mixed kinds, which
///    this rule leaves without a location (the census in [DS §6.1] has
///    102 `pending_xref`s with a source and a line and 65 with neither):
///    they need overrides before anything relies on their location, as
///    the `download` role records one for each `download_reference`, which
///    the `DownloadFileCollector`'s warnings are located at. The
///    children of a `versionmodified` are not in inline position: it
///    holds body elements, the content its directive parses
///    (`SP/sphinx/domains/changeset.py:82`), and they stand where that
///    parse puts them. Nor are the body elements in the `paragraph` Sphinx
///    makes of a Python field's body of more than one paragraph
///    (`SP/sphinx/util/docfields.py`), but for those docutils leaves
///    without a location there ([`UNLOCATED_IN_A_FIELD`]);
/// 2. so has a node of a kind docutils never locates ([`UNLOCATED`]);
/// 3. so has a node docutils makes without a location and puts in a
///    parent that is not yet in the document, where `setup_child` does
///    not stamp it either (`SP/docutils/nodes.py:150-157`): a field name
///    (`SP/docutils/parsers/rst/states.py:1587-1591`, and Sphinx's doc
///    fields), a classifier (`:3018-3019`), and the title of a topic or a
///    sidebar (`SP/docutils/parsers/rst/directives/body.py:53-68`). A
///    section's title is stamped as its section is, by `setup_child`, or,
///    in a container without `document`, not at all (`states.py:495-503`);
///    as 010 gives an unstamped title its parent's location, it is counted
///    with them;
/// 4. any other node has its span's source and line, and none when the
///    line is unknown (0).
///
/// Either is a line of the csv source in a csv-table cell
/// ([`through_remaps`]).
fn parse_location(tree: &TxTree, id: TxId, state: &DocumentState) -> DocLoc {
    let node = tree.node(id);
    if let Some(&loc) = node.uid().and_then(|uid| state.loc_overrides.get(&uid)) {
        // The line of these two is one the machine counted, which docutils
        // reads back through the document's own input: in a csv-table cell
        // too it is a line of the document.
        let counted = matches!(node.kind, kinds::DOWNLOAD_REFERENCE | kinds::TARGET);
        return if counted {
            loc
        } else {
            through_remaps(loc, state)
        };
    }
    let parent = tree.parent(id).map(|parent| tree.node(parent).kind);
    if span_places(node.kind, parent) {
        span_location(node.span, state)
    } else {
        DocLoc::default()
    }
}

/// The location half of Sphinx's ApplySourceWorkaround (010,
/// `apply_source_workaround`, `SP/sphinx/util/nodes.py:127-216`) for the
/// node at `id`, whose parse location is `loc`. 010 visits the tree in
/// pre-order, so each ancestor it reads stands as 010 has left it
/// ([`own_location`]). Every branch fills in a node without a source:
///
/// - a classifier takes its item's source (`:143-145`); one docutils
///   makes with an empty rawsource also takes the line before its item's
///   (`:133-142`), which only the parse knows, so that one's location is
///   recorded there, source included;
/// - an image, a title or a topic takes its parent's source and line
///   (`:146-159`, `:171-178`). The Image directive stamps every image it
///   makes and the Topic directive every topic, so the branch serves the
///   titles of topics, sidebars and sections, each taking its parent's
///   location as this model gives it;
/// - a literal block takes its nearest located ancestor's source, its
///   line unchanged (`:182-184`): a `parsed-literal` in a container
///   without `document`;
/// - a rubric, a line, an image or a field name still without one takes
///   its nearest located ancestor's source, or none (`''`), and line 0
///   (`:187-216`). The branch also takes a node whose rawsource is still
///   empty, which is a `line` with no text: nothing is located through a
///   node with no children, so that one is not modelled.
fn apply_source_workaround(tree: &TxTree, id: TxId, state: &DocumentState, loc: DocLoc) -> DocLoc {
    if loc.source.is_some() {
        return loc;
    }
    let kind = tree.node(id).kind;
    let parent = tree.parent(id);
    let parent_location =
        || parent.map_or_else(DocLoc::default, |up| own_location(tree, up, state));
    let mut loc = loc;
    match kind {
        kinds::CLASSIFIER => loc.source = parent_location().source,
        kinds::IMAGE | kinds::TITLE | "topic" => loc = parent_location(),
        kinds::LITERAL_BLOCK => loc.source = nearest_source(tree, parent, state),
        _ => {}
    }
    if loc.source.is_none()
        && matches!(
            kind,
            "rubric" | kinds::LINE | kinds::IMAGE | kinds::FIELD_NAME
        )
    {
        loc = DocLoc {
            source: nearest_source(tree, parent, state),
            line: Some(0),
        };
    }
    loc
}

/// Sphinx's `copy_source_info(src, dst)` (`SP/sphinx/util/nodes.py:691-694`):
/// the location the node at `id` hands a node made to stand in for it. Its
/// source and its line are found separately: the source of the nearest of
/// the node and its ancestors that has one (`get_node_source`) and the line
/// of the nearest that has a non-zero one (`get_node_line`,
/// `:357-362`), so a rubric 010 left at line 0 gives its own source and an
/// ancestor's line. With no source found, Python's `ValueError` is
/// suppressed before either is set: no location; with no line found, the
/// source alone.
pub fn copy_source_info(tree: &TxTree, id: TxId, state: &DocumentState) -> DocLoc {
    let Some(source) = nearest_source(tree, Some(id), state) else {
        return DocLoc::default();
    };
    let mut node = Some(id);
    let mut line = None;
    while let Some(current) = node {
        line = own_location(tree, current, state)
            .line
            .filter(|&line| line != 0);
        if line.is_some() {
            break;
        }
        node = tree.parent(current);
    }
    DocLoc {
        source: Some(source),
        line,
    }
}

/// Sphinx's `get_node_source` (`SP/sphinx/util/nodes.py:349-354`) for a
/// node without a source whose parent is `from`: the source of its
/// nearest ancestor that has one, as 010 has left it; `None` where Python
/// raises `ValueError`, which 010 turns into `''`.
fn nearest_source(tree: &TxTree, from: Option<TxId>, state: &DocumentState) -> Option<SourceRef> {
    let mut node = from;
    while let Some(current) = node {
        if let Some(source) = own_location(tree, current, state).source {
            return Some(source);
        }
        node = tree.parent(current);
    }
    None
}

/// [DS §8.2] rule 4: the span's source and line; nothing for an unknown
/// line. A span in a csv-table cell stands at the csv source's line `1 +`
/// its index in the cell ([`DocumentState::span_remaps`]).
fn span_location(span: Span, state: &DocumentState) -> DocLoc {
    if span.line == 0 {
        return DocLoc::default();
    }
    through_remaps(DocLoc::at(span.source, span.line), state)
}

/// `loc` where docutils has it: a line of a csv-table cell is the csv
/// source's line `1 +` its index in the cell
/// ([`DocumentState::span_remaps`]). The csv source of a table that is
/// itself in a cell is that cell's.
fn through_remaps(loc: DocLoc, state: &DocumentState) -> DocLoc {
    let remap = |source: SourceRef| {
        let SourceRef::Table(entry) = source;
        state.span_remaps.get(&entry).copied()
    };
    let Some((mut source, first)) = loc.source.and_then(remap) else {
        return loc;
    };
    while let Some((outer, _)) = remap(source) {
        source = outer;
    }
    DocLoc {
        source: Some(source),
        line: loc.line.map(|line| line.saturating_sub(first) + 1),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::doctree::{kinds, AttrValue, Doctree, Node};
    use crate::read::{read_standalone, ReadSettings};
    use crate::rst::{parse_rst_full, ParseOptions, ParseOutput};
    use crate::transforms::state::SourceRef;
    use crate::transforms::test_support::{harness_settings, index_rst, read_beside, srcdir_with};
    use crate::transforms::tree::TxNode;
    use crate::transforms::{TransformCx, TransformId, TransformKey};

    /// `node[key]` for a string attribute.
    fn attr<'a>(node: &'a TxNode, key: &str) -> Option<&'a str> {
        node.attrs
            .extra
            .iter()
            .find(|(name, _)| *name == key)
            .and_then(|(_, value)| match value {
                AttrValue::Str(value) => Some(value.as_str()),
                _ => None,
            })
    }

    /// Substitutions (220) over the parse of `index.rst`: each defined
    /// reference replaced by a deep copy of its definition's children.
    fn substitute(tree: &mut TxTree, state: &mut DocumentState) {
        let settings = ReadSettings::sphinx_defaults();
        TransformId::Substitutions
            .transform()
            .apply(&mut TransformCx {
                tree,
                state,
                settings: &settings,
                key: TransformKey {
                    priority: 220,
                    serial: 4,
                },
                docname: "index",
                srcdir: std::path::Path::new("<SRCDIR>"),
            });
    }

    /// A location as Sphinx's warning stream prints it: `path:line`, or
    /// `path:` with no line.
    fn render(loc: DocLoc, sources: &[String]) -> String {
        let path = match loc.source {
            Some(SourceRef::Table(source)) => sources[usize::from(source)].as_str(),
            None => "",
        };
        match loc.line {
            Some(line) => format!("{path}:{line}"),
            None => format!("{path}:"),
        }
    }

    /// The locations of the nodes `pred` accepts in `rst`, parsed as
    /// Sphinx parses `index.rst`, once Substitutions (220) has copied the
    /// definitions in: in the tree's pre-order, as Sphinx prints them.
    fn locate(rst: &str, pred: impl Fn(&TxNode) -> bool) -> Vec<String> {
        let ParseOutput {
            doctree, mut state, ..
        } = parse_rst_full(
            rst,
            &ParseOptions {
                source_path: "<SRCDIR>/index.rst".to_string(),
                sphinx: true,
                docname: "index".to_string(),
                ..ParseOptions::default()
            },
        );
        let sources = doctree.sources.clone();
        let mut tree = TxTree::from_parse(doctree, &mut state);
        substitute(&mut tree, &mut state);
        tree.findall(tree.root(), pred)
            .into_iter()
            .map(|node| render(get_source_line(&tree, node, &state), &sources))
            .collect()
    }

    /// Where docutils locates a message about a node ([DS §6.1]): the
    /// read-state fixture's `state.location.*` cases, [DS §6.1]'s probe
    /// rows and the contexts T6 added, each a `bad_` reference that
    /// SphinxDanglingReferences reports as `Unknown target name: "bad"`.
    /// The locations it prints are the walk-up from each reference, in the
    /// order it reports them: the tree's pre-order once Substitutions
    /// (220) has copied the definition's reference in. An inline node has
    /// no location of its own, a paragraph has its first line, a section
    /// title its section's, a classifier its item's source and no line,
    /// an image's `:target:` reference has the source only, a
    /// parsed-literal block its first content line, and a rubric the line
    /// its container's `setup_child` or 010 gives it.
    ///
    /// An image has its own line wherever it is, and Sphinx's
    /// ImageCollector locates `image file not readable` there
    /// (`location=node`, `SP/sphinx/environment/collectors/asset.py:96-103`):
    /// the strict aux-gate cases `docutils-0438` and `docutils-0685` expect
    /// `<SRCDIR>/index.rst:1` for an image a `:target:` wraps, while its
    /// reference has the source only. A substituted image, plain or
    /// wrapped, is a deep copy of the definition's image and is located at
    /// the definition's line, as that image is; the substituted reference
    /// has no location, so it takes the paragraph's.
    //
    // oracle (Sphinx 9.1.0, docutils 0.22.4): each snippet built as
    //   `index.rst` with the HTML oracle's `conf.py` and a `doctree-read`
    //   handler printing `utils.get_source_line(node)` for every image and
    //   reference of `doctree.findall()`; the `-w` stream prints each image
    //   at its line (the substituted ones twice, the copy and the
    //   definition's).
    #[test]
    fn location_rules_match_docutils() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/read_state_differential.json");
        let text = std::fs::read_to_string(path).expect("fixture readable");
        let fixture: Value = serde_json::from_str(&text).expect("fixture parses");
        let mut rows = 0;
        let mut mismatches = Vec::new();
        for case in fixture["cases"].as_array().expect("cases") {
            let name = case["name"].as_str().expect("name");
            if !name.starts_with("state.location.") {
                continue;
            }
            let expected: Vec<&str> = case["warnings"]
                .as_array()
                .expect("warnings")
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|line| {
                    line.strip_suffix(": ERROR: Unknown target name: \"bad\". [docutils]")
                })
                .collect();
            assert!(!expected.is_empty(), "{name}");
            let ours = locate(case["rst"].as_str().expect("rst"), |node| {
                node.kind == kinds::REFERENCE && attr(node, "refname") == Some("bad")
            });
            if ours != expected {
                mismatches.push(format!("{name}: {ours:?}, docutils {expected:?}"));
            }
            rows += 1;
        }
        assert!(rows >= 36, "only {rows} location cases");
        // Every image and reference, in pre-order.
        let images: [(&str, &str, &[&str]); 3] = [
            (
                "docutils-0438",
                ".. image:: pic.png\n   :target: https://example.com/page\n",
                &["<SRCDIR>/index.rst:", "<SRCDIR>/index.rst:1"],
            ),
            (
                "docutils-0685",
                ".. image:: p.png\n   :target: http://x\u{1f}y\n",
                &["<SRCDIR>/index.rst:", "<SRCDIR>/index.rst:1"],
            ),
            (
                "substituted images",
                "Title\n=====\n\nPara |img| text and |img2|.\n\n\
                 .. |img| image:: pic.png\n\n\
                 .. |img2| image:: pic2.png\n   :target: http://x.org\n\n\
                 .. image:: pic3.png\n   :target: http://y.org\n",
                &[
                    // The copies in the paragraph: `|img|`'s image, then
                    // `|img2|`'s reference and image.
                    "<SRCDIR>/index.rst:6",
                    "<SRCDIR>/index.rst:4",
                    "<SRCDIR>/index.rst:8",
                    // The definitions' own, in the same order.
                    "<SRCDIR>/index.rst:6",
                    "<SRCDIR>/index.rst:8",
                    "<SRCDIR>/index.rst:8",
                    // The last image's reference, then the image.
                    "<SRCDIR>/index.rst:",
                    "<SRCDIR>/index.rst:11",
                ],
            ),
        ];
        for (name, rst, expected) in images {
            let ours = locate(rst, |node| {
                node.kind == kinds::IMAGE || node.kind == kinds::REFERENCE
            });
            if ours != expected {
                mismatches.push(format!("{name}: {ours:?}, docutils {expected:?}"));
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    /// Where Sphinx prints `Unknown target name` for a reference in each
    /// kind of node ApplySourceWorkaround (010) locates
    /// ([`apply_source_workaround`]), and in the lines a `line-block`
    /// directive stamps: the walk-up from every unresolved reference, in
    /// pre-order, once Substitutions (220) has copied the definitions in,
    /// as `:line` after the document's path (`:` for the path alone). A
    /// field name stands at line 0 of its field's source; a classifier at
    /// its item's source, and, made with an empty rawsource (markup right
    /// after ` : `), at the line before its item's; a directive's line `i`
    /// at the directive's line plus `i`; the title of a topic or sidebar
    /// at its parent's location. Rows (i)-(iv) are the controller's probes.
    //
    // oracle (Sphinx 9.1.0, docutils 0.22.4): each snippet built as
    //   `index.rst` with the HTML oracle's `conf.py`, its `-w` stream; a
    //   substituted reference reported in the paragraph and again in the
    //   definition (the copy Substitutions, 220, makes).
    #[test]
    fn workaround_locations_match_sphinx() {
        // A one-cell grid table holding `content`'s lines.
        let cell = |content: &str| {
            format!(
                "+------------------------+\n{}+------------------------+\n",
                content
                    .split('\n')
                    .map(|line| format!("| {line:<22} |\n"))
                    .collect::<String>()
            )
        };
        let rows: &[(&str, String, &[&str])] = &[
            (
                "(i) field name",
                "Title\n=====\n\nPara.\n\n:See fieldref_: body\n".into(),
                &[":0"],
            ),
            (
                "(ii) line-block directive",
                "Title\n=====\n\n.. line-block::\n\n   First bad1_ line\n   Second bad2_ line\n"
                    .into(),
                &[":4", ":5"],
            ),
            (
                "(iii) line block",
                "Title\n=====\n\n| First bad3_ line\n| Second bad4_ line\n".into(),
                &[":4", ":5"],
            ),
            (
                "(iv) substituted image target",
                "Title\n=====\n\nPara |i| x.\n\n.. |i| image:: p.png\n   :target: nope_\n".into(),
                &[":4", ":6"],
            ),
            // Field names: their field's source and line 0, wherever the
            // field list stands; a field body is located as before.
            ("field at the start", ":Field bad1_: body\n".into(), &[":0"]),
            (
                "fields after a paragraph",
                "Para.\n\n:Field bad1_: body\n:Other: x bad2_\n".into(),
                &[":0", ":4"],
            ),
            (
                "fields over several lines",
                "Para.\n\n:Field bad1_: body\n   more\n:B bad2_: y\n".into(),
                &[":0", ":0"],
            ),
            (
                "field in a list item",
                "- item\n\n  :Field bad1_: body\n".into(),
                &[":0"],
            ),
            (
                "field in a note",
                ".. note::\n\n   :Field bad1_: body\n".into(),
                &[":0"],
            ),
            (
                "field in only",
                ".. only:: html\n\n   :Field bad1_: body\n".into(),
                &[":0"],
            ),
            ("field in a table cell", cell(":Field bad1_: body"), &[":0"]),
            (
                "unknown doc field",
                ".. py:function:: f(x)\n\n   :foo bad2_: body\n".into(),
                &[":0"],
            ),
            // `line-block` directive lines: the directive's line plus the
            // line's index in the content, blank lines and nesting counted.
            (
                "line-block with an option",
                ".. line-block::\n   :class: x\n\n   First bad1_\n   Second bad2_\n".into(),
                &[":1", ":2"],
            ),
            (
                "line-block with blank lines",
                ".. line-block::\n   :class: x\n\n   a bad1_\n\n\n   b bad2_\n".into(),
                &[":1", ":4"],
            ),
            (
                "nested line-block",
                ".. line-block::\n\n   a bad1_\n      b bad2_\n   c bad3_\n".into(),
                &[":1", ":2", ":3"],
            ),
            (
                "line-block in a list item",
                "- item\n\n  .. line-block::\n\n     a bad1_\n     b bad2_\n".into(),
                &[":3", ":4"],
            ),
            (
                "line-block in a note",
                ".. note::\n\n   .. line-block::\n\n      a bad1_\n      b bad2_\n".into(),
                &[":3", ":4"],
            ),
            (
                "line-block in a table cell",
                cell(".. line-block::\n\n   a bad1_\n   b bad2_"),
                &[":2", ":3"],
            ),
            (
                "line block with a continuation",
                "| a\n  cont bad1_\n| b bad2_\n".into(),
                &[":1", ":3"],
            ),
            (
                "nested line block",
                "| a bad1_\n|    b bad2_\n| c bad3_\n".into(),
                &[":1", ":2", ":3"],
            ),
            // Classifiers: the item's source; with an empty rawsource also
            // the line before the item's, line 0 for an item on line 1.
            ("classifier", "term : cls bad1_\n   Def.\n".into(), &[":"]),
            (
                "classifier opening with markup",
                "Para.\n\nterm : *cls* bad1_\n   Def.\n".into(),
                &[":2"],
            ),
            (
                "classifier opening with a reference",
                "Para.\n\nterm : bad1_ x\n   Def.\n".into(),
                &[":2"],
            ),
            (
                "two classifiers",
                "Para.\n\nterm : *a* bad1_ : b bad2_\n   Def.\n".into(),
                &[":2", ":"],
            ),
            (
                "classifier on line 1",
                "term : *c* bad1_\n   Def.\n".into(),
                &[":0"],
            ),
            (
                "classifier of a second item",
                "Para.\n\nt1\n   D1.\n\nt2 : *c* bad1_\n   D2.\n".into(),
                &[":5"],
            ),
            (
                "classifier in a list item",
                "- item\n\n  term : *c* bad1_\n     Def.\n".into(),
                &[":2"],
            ),
            (
                "classifier in a table cell",
                cell("term : *c* bad1_\n   Def."),
                &[":1"],
            ),
            // Titles: a topic's and a sidebar's take their parent's
            // location, a section's its section's; an admonition's and a
            // table's are stamped at the directive's line.
            (
                "topic title",
                ".. topic:: T bad1_\n\n   Body.\n".into(),
                &[":1"],
            ),
            (
                "sidebar title and subtitle",
                ".. sidebar:: S bad1_\n   :subtitle: Sub bad2_\n\n   Body.\n".into(),
                &[":1", ":1"],
            ),
            (
                "sidebar title in a section",
                "Title\n=====\n\n.. sidebar:: S bad1_\n\n   Body.\n".into(),
                &[":4"],
            ),
            (
                "section title",
                "Title bad1_\n===========\n\nPara.\n".into(),
                &[":2"],
            ),
            (
                "admonition title",
                ".. admonition:: A bad1_\n\n   Body.\n".into(),
                &[":1"],
            ),
            (
                "table title",
                ".. table:: T bad1_\n\n   ===  ===\n   a    b\n   ===  ===\n".into(),
                &[":1"],
            ),
            (
                "figure caption and legend",
                ".. figure:: p.png\n\n   Caption bad1_\n\n   Legend bad2_\n".into(),
                &[":3", ":5"],
            ),
            // Rubrics and parsed-literal blocks in more containers without
            // `document`: the nearest located ancestor's source.
            (
                "rubric in a block quote",
                "Para.\n\n   .. rubric:: R bad1_\n\n   Text.\n".into(),
                &[":0"],
            ),
            (
                "rubric in a table cell",
                cell(".. rubric:: R bad1_\n\nText."),
                &[":0"],
            ),
            (
                "parsed-literal in a block quote",
                "Para.\n\n   .. parsed-literal::\n\n      code bad1_\n".into(),
                &[":5"],
            ),
            (
                "parsed-literal ending a table cell",
                format!(
                    "{}\nAfter.\n",
                    cell("Text.\n\n.. parsed-literal::\n\n   code bad1_")
                ),
                &[":7"],
            ),
        ];
        let mut mismatches = Vec::new();
        for (name, rst, expected) in rows {
            let ours = locate(rst, |node| {
                node.kind == kinds::REFERENCE && attr(node, "refname").is_some()
            });
            let ours: Vec<&str> = ours
                .iter()
                .map(|loc| loc.strip_prefix("<SRCDIR>/index.rst").unwrap_or(loc))
                .collect();
            if ours != *expected {
                mismatches.push(format!("{name}: {ours:?}, Sphinx {expected:?}"));
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    /// Across an include, 010 gives a rubric or a parsed-literal block the
    /// source of its nearest located ancestor: a rubric under a note in the
    /// document takes the note's (`index.rst`, line 0), one in a list item
    /// of the included file takes the item's (`inc.rst`, line 0), both as
    /// Sphinx prints them. A parsed-literal block in the document's list
    /// item, read from the included file, takes the item's source, but its
    /// line is docutils' `content_offset + 1` in the top-level input with
    /// the included lines spliced in, which Sphinx prints (`index.rst:8`)
    /// and Ultra does not: Ultra prints the line in the included file
    /// (`index.rst:3`), the documented parsed-literal divergence (ledger
    /// L509).
    //
    // oracle (Sphinx 9.1.0, docutils 0.22.4): each row built as a project
    //   with `exclude_patterns = ['inc.rst']`, run from its source directory
    //   (docutils spells an included file relative to the current
    //   directory); the `-w` stream.
    #[test]
    fn rubrics_and_parsed_literals_across_an_include_take_the_nearest_located_source() {
        let bad = "ERROR: Unknown target name: \"bad\". [docutils]";
        /// The document, the included file and where the record is located.
        type Row<'a> = (&'a str, &'a str, &'a str);
        let rows: [Row; 3] = [
            (
                "Title\n=====\n\n.. include:: inc.rst\n\n.. note::\n\n   .. rubric:: R bad_\n",
                "Inc.\n",
                "<SRCDIR>/index.rst:0",
            ),
            (
                "Title\n=====\n\n.. include:: inc.rst\n",
                "Inc.\n\n- .. rubric:: R bad_\n",
                "inc.rst:0",
            ),
            // Sphinx: `<SRCDIR>/index.rst:8` (ledger L509).
            (
                "Title\n=====\n\n- .. include:: inc.rst\n",
                ".. parsed-literal::\n\n   code bad_\n",
                "<SRCDIR>/index.rst:3",
            ),
        ];
        let mut mismatches = Vec::new();
        for (index, inc, location) in rows {
            let records = crate::transforms::test_support::read_beside(index, &[("inc.rst", inc)]);
            let expected = [format!("{location}: {bad}")];
            if records != expected {
                mismatches.push(format!("{index:?}\n{records:#?}\n{expected:#?}"));
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n\n"));
    }

    /// Six lines that define a code role, before each source below.
    const HEADER: &str = "I\n=\n\n.. role:: pyc(code)\n   :language: python\n\n";

    /// The doctree of `rst` read by Sphinx in a directory with `files`.
    fn read_document(rst: &str, files: &[(&str, &str)]) -> Doctree {
        let srcdir = srcdir_with(files);
        let parse = ParseOptions {
            source_path: srcdir.path().join("index.rst").display().to_string(),
            srcdir: Some(srcdir.path().to_path_buf()),
            ..index_rst()
        };
        let read = read_standalone(rst, &parse, &harness_settings(false));
        read.outcome.output.doctree
    }

    /// The nodes of kind `kind` below `node`, in pre-order.
    fn of_kind<'t>(node: &'t Node, kind: &str) -> Vec<&'t Node> {
        let below = node.children.iter().flat_map(|child| of_kind(child, kind));
        let own = (node.kind == kind).then_some(node);
        own.into_iter().chain(below).collect()
    }

    /// The first paragraph of a version change stands where the parser was
    /// when Sphinx put it there: on the last line of the directive's block,
    /// the blank ones included, or, after content, in the source and on no
    /// line. The span has the directive's line.
    //
    // oracle (Sphinx 9.1.0): `get_source_line` of the first child of each
    //   `versionmodified` of the pickled doctree.
    #[test]
    fn a_version_change_keeps_where_docutils_stamps_its_first_paragraph() {
        let rows: [(&str, &[Option<u32>]); 10] = [
            (".. versionadded:: 1.0\n   Arg.\n\nnext\n", &[Some(9)]),
            (".. versionadded:: 1.0\n   Arg.\n\n\n\nnext\n", &[Some(11)]),
            (".. versionadded:: 1.0\n   Arg.", &[Some(8)]),
            (".. versionadded:: 1.0 Arg.\n\nnext\n", &[Some(8)]),
            (".. versionadded:: 1.0\n   Arg.\nnext\n", &[Some(8)]),
            (
                "* item\n\n  .. versionadded:: 1.0\n     Arg.\n\n  more\n\nnext\n",
                &[Some(11)],
            ),
            (
                ".. note::\n\n   .. versionadded:: 1.0\n      Arg.\n\n   more\n\nnext\n",
                &[Some(11)],
            ),
            (
                ".. versionadded:: 1.0\n   Arg.\n\n   Content.\n\nnext\n",
                &[None],
            ),
            (".. versionadded:: 1.0\n\n   Content.\n\nnext\n", &[None]),
            (
                ".. deprecated:: 1.0\n   Arg.\n\n.. versionchanged:: 2.0\n\n   Content.\n\nnext\n",
                &[Some(9), None],
            ),
        ];
        for (rst, lines) in rows {
            let doctree = read_document(&format!("{HEADER}{rst}"), &[]);
            let changes = of_kind(&doctree.root, "versionmodified");
            let stamps: Vec<_> = changes.iter().map(|n| n.children[0].stamped()).collect();
            let expected: Vec<_> = lines
                .iter()
                .map(|&line| {
                    Some(Stamped {
                        source: Some(0),
                        line,
                    })
                })
                .collect();
            assert_eq!(stamps, expected, "{rst}");
            // Only that paragraph: the others stand at their spans.
            let stamped = of_kind(&doctree.root, kinds::PARAGRAPH)
                .into_iter()
                .filter(|paragraph| paragraph.stamped().is_some());
            assert_eq!(stamped.count(), lines.len(), "{rst}");
        }
    }

    /// A node of a csv-table cell stands on its line of the cell, in the
    /// document or in the `:file:`.
    //
    // oracle (Sphinx 9.1.0): `get_source_line` of the nodes of the pickled
    //   doctree.
    #[test]
    fn the_nodes_of_a_csv_cell_keep_the_cell_line() {
        const DATA: &str = "\"a\", \"b\"\n\"c\", \"para\n\n.. code-block:: python\n\n   a = 1\n\nlast :pyc:`i`\nline\"\n";
        let inline = DATA.replace('\n', "\n   ").replace("\n   \n", "\n\n");
        let inline = format!(".. csv-table:: Cap\n\n   {}\n", inline.trim_end());
        let file = ".. csv-table:: Cap\n   :file: data.csv\n".to_string();
        for (rst, source) in [(inline, "index.rst"), (file, "data.csv")] {
            let doctree = read_document(&format!("{HEADER}{rst}"), &[("data.csv", DATA)]);
            let line_of = |node: &Node| {
                let Stamped { source: at, line } = node.stamped().expect("a stamp");
                let path = &doctree.sources[usize::from(at.expect("a source"))];
                assert!(path.ends_with(source), "{path}\n{rst}");
                line
            };
            let cells = of_kind(&doctree.root, kinds::ENTRY);
            assert_eq!(cells.len(), 4, "{rst}");
            assert_eq!(line_of(&cells[0].children[0]), Some(1), "{rst}");
            let last: Vec<_> = cells[3]
                .children
                .iter()
                .map(|node| (node.kind, line_of(node)))
                .collect();
            let expected = [
                (kinds::PARAGRAPH, Some(1)),
                (kinds::LITERAL_BLOCK, Some(3)),
                (kinds::PARAGRAPH, Some(7)),
            ];
            assert_eq!(last, expected, "{rst}");
        }
    }

    /// The location and the severity of each record.
    fn located(records: &[String]) -> Vec<&str> {
        let end = |record: &str| record.match_indices(": ").nth(1).map(|(end, _)| end);
        records
            .iter()
            .map(|record| &record[..end(record).unwrap_or(record.len())])
            .collect()
    }

    /// The location the parse records for a node of a csv-table cell counts
    /// in the cell, as a span does, and the csv source of a table in a cell
    /// is the outer one's. A download's line is one of the document.
    //
    // oracle (Sphinx 9.1.0): the `-w` stream of each source.
    #[test]
    fn a_recorded_location_in_a_csv_cell_is_on_the_cell_line() {
        let cell = |body: &str| format!(".. csv-table:: Cap\n\n   \"a\", \"x\n\n{body}\"\n");
        let nested = "\"a\", \"x\n\n.. csv-table:: In\n   :quote: '\n\n   'p', 'q\n\n   \
                      bad_ ref'\n\ny worse_\"\n";
        let rows: [(String, &[&str]); 4] = [
            (
                cell("   .. line-block::\n\n      a\n      b bad_"),
                &["<SRCDIR>/index.rst:4: ERROR"],
            ),
            (
                cell("   .. glossary::\n\n      te bad_\n         def worse_"),
                &["<SRCDIR>/index.rst:4: ERROR", "<SRCDIR>/index.rst:6: ERROR"],
            ),
            (
                ".. csv-table:: Cap\n   :file: d.csv\n".to_string(),
                &["d.csv:3: ERROR", "d.csv:10: ERROR"],
            ),
            (
                cell("   dl :download:`no.txt`"),
                &["<SRCDIR>/index.rst:5: WARNING"],
            ),
        ];
        for (rst, expected) in rows {
            let records = read_beside(&rst, &[("d.csv", nested)]);
            assert_eq!(located(&records), expected, "{rst}");
        }
    }

    /// The read's own records at a section are on its underline, and those in
    /// the blocks of a Python field on the lines of the blocks.
    //
    // oracle (Sphinx 9.1.0): the `-w` stream of each source.
    #[test]
    fn a_record_at_a_section_or_in_a_block_of_a_field_is_where_sphinx_has_it() {
        const FIELD: &str = "T\n=\n\n.. py:function:: f()\n\n   :returns: t bad_\n\n";
        for (rst, expected) in [
            (
                "=========\nUUUU bad_\n=========\n\nx\n".to_string(),
                &["<SRCDIR>/index.rst:3: ERROR"][..],
            ),
            (
                "UUUU bad_\n=========\n\nx\n".to_string(),
                &["<SRCDIR>/index.rst:2: ERROR"],
            ),
            (
                format!("{FIELD}      worse_\n"),
                &["<SRCDIR>/index.rst:6: ERROR", "<SRCDIR>/index.rst:8: ERROR"],
            ),
            (
                format!("{FIELD}      .. [#f] note\n"),
                &[
                    "<SRCDIR>/index.rst:8: WARNING",
                    "<SRCDIR>/index.rst:6: ERROR",
                ],
            ),
        ] {
            assert_eq!(located(&read_beside(&rst, &[])), expected, "{rst}");
        }
    }

    /// A stamp is the exception: the nodes the parser makes at their own
    /// markup, a section's title and a field's name among them, have none.
    #[test]
    fn the_nodes_of_an_ordinary_document_have_no_stamp() {
        fn stamped(node: &Node, out: &mut Vec<&'static str>) {
            out.extend(node.stamped().map(|_| node.kind));
            node.children.iter().for_each(|child| stamped(child, out));
        }
        let rst = "Title\n=====\n\nSub\n---\n\nPara *em* ``lit`` [1]_ `Sub`_ :ref:`x <sub>`.\n\n\
                   - item\n\n  more\n\n1. one\n\nterm : classifier\n   def\n\n:field: body\n\n\
                   .. _sub:\n\n.. note::\n\n   text\n\n.. code-block:: python\n\n   x = 1\n\n\
                   Block::\n\n   lit\n\n>>> 1\n1\n\n.. math:: x\n\n+---+---+\n| a | b |\n+---+---+\n\n\
                   .. [1] foot\n\n| line\n| line\n\n-o OPT  text\n\n.. only:: html\n\n   html\n\n\
                   .. image:: https://example.org/i.png\n\n\
                   .. py:function:: f(a)\n\n   :param int a: one\n   :returns: two\n\nLast.\n";
        let mut kinds = Vec::new();
        stamped(&read_document(rst, &[]).root, &mut kinds);
        assert_eq!(kinds, [""; 0]);
    }
}
