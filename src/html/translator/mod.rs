//! The body writer: the port of docutils' `html5_polyglot` translator and of
//! Sphinx's `HTML5Translator` over it, pinned against Sphinx 9.1.0 and
//! docutils 0.22.4.

pub(crate) mod attrs;
pub(crate) mod blocks;
pub(crate) mod code;
pub(crate) mod core;
pub(crate) mod desc;
pub(crate) mod escape;
#[cfg(test)]
pub(crate) mod golden;
pub(crate) mod inline;
pub(crate) mod kinds;
pub(crate) mod lists;
pub(crate) mod math;
pub(crate) mod media;
pub(crate) mod messages;
pub(crate) mod notes;
pub(crate) mod numbering;
pub(crate) mod tables;
pub(crate) mod tag;

use std::path::Path;

use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Location, Severity};
use crate::doctree::kinds as node_kinds;
use crate::doctree::{Doctree, Node, Span};
use crate::env::BuildEnvironment;
use crate::html::config::WriterConfig;
use crate::rst::{LogLocation, SphinxCrash};
use tag::Atts;
use KindState::{Never, Ported};

/// What one translation reads.
pub(crate) struct WriteCx<'a> {
    pub(crate) config: &'a WriterConfig,
    pub(crate) docname: &'a str,
    pub(crate) doctree: &'a Doctree,
    /// The absolute path of the document's source.
    pub(crate) source_path: &'a Path,
    /// The source directory (`builder.srcdir`).
    pub(crate) srcdir: &'a Path,
    pub(crate) env: &'a BuildEnvironment,
    /// The URI of `_images` relative to the page
    /// (`SP/sphinx/builders/html/__init__.py:655`).
    pub(crate) imgpath: &'a str,
    /// The images of the page and the files the build has met.
    pub(crate) images: &'a media::PageImages<'a>,
    /// The URI of `_downloads` relative to the page (`:656`).
    pub(crate) dlpath: &'a str,
}

/// What differs between a page and a partial render: two docutils settings,
/// and which of the two it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Settings {
    pub(crate) cloak_email_addresses: bool,
    pub(crate) compact_lists: bool,
    /// Whether the translation is a partial render.
    pub(crate) partial: bool,
}

impl Settings {
    /// `builder.docsettings` (`SP/sphinx/builders/html/__init__.py:442-445`).
    pub(crate) fn page(config: &WriterConfig) -> Settings {
        Settings {
            cloak_email_addresses: true,
            compact_lists: config.html_compact_lists,
            partial: false,
        }
    }

    /// `builder._settings` (`:155-160`).
    pub(crate) fn partial() -> Settings {
        Settings {
            cloak_email_addresses: false,
            compact_lists: true,
            partial: true,
        }
    }
}

/// What a page takes from its translation.
#[derive(Debug)]
pub(crate) struct Output {
    /// `visitor.fragment`.
    pub(crate) body: String,
    /// `visitor.meta[2:]`: [`VIEWPORT_META`], then one line per `meta` node.
    pub(crate) metatags: String,
    /// `visitor._has_maths_elements`.
    pub(crate) has_maths: bool,
    /// The NOTICE texts of the page, repeated ones too.
    pub(crate) notices: Vec<String>,
    /// [`Translator::unvisited`]. The page is not to be written with one.
    pub(crate) unvisited: Option<(String, &'static str)>,
}

/// The line docutils appends to `self.meta` after the charset and generator
/// entries (`SP/docutils/writers/html5_polyglot/__init__.py:131-132`). The
/// page template writes a viewport line of its own above it.
pub(crate) const VIEWPORT_META: &str =
    "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n";

/// The translation of the page's doctree.
pub(crate) fn translate(
    cx: &WriteCx<'_>,
    sink: &mut DiagnosticSink,
) -> Result<Output, SphinxCrash> {
    let mut tr = Translator::new(cx, Settings::page(cx.config), sink);
    tr.walk(&cx.doctree.root, 0)?;
    Ok(Output {
        body: tr.body,
        metatags: format!("{VIEWPORT_META}{}", tr.meta),
        has_maths: tr.has_maths,
        notices: tr.notices,
        unvisited: tr.unvisited,
    })
}

/// `StandaloneHTMLBuilder.render_partial`
/// (`SP/sphinx/builders/html/__init__.py:409-425`) of a copy of `node` under
/// a new `document`: its `title` part for a `title`, its `fragment` part for
/// any other node.
pub(crate) fn render_partial(
    cx: &WriteCx<'_>,
    node: &Node,
    sink: &mut DiagnosticSink,
) -> Result<String, SphinxCrash> {
    let mut document = Node::elem(node_kinds::DOCUMENT, Span::ZERO);
    document.children.push(node.clone());
    let mut tr = Translator::new(cx, Settings::partial(), sink);
    tr.walk(&document, 0)?;
    Ok(if node.kind == node_kinds::TITLE {
        tr.title
    } else {
        tr.body
    })
}

/// The visit half of one kind.
pub(crate) type VisitFn = for<'t> fn(&mut Translator<'t>, &'t Node) -> Result<Close, SphinxCrash>;

/// What a visit half returns: whether the children are walked, and what
/// closes the element after them. A depart half that reads the node, the
/// path or the state has a variant of its own.
pub(crate) enum Close {
    /// `raise nodes.SkipNode`: no child is walked, nothing departs.
    Skip,
    /// The children are walked; nothing is written after them.
    None,
    /// The children are walked, then this text is appended.
    Tag(&'static str),
    /// The same, for a text the visit half computed.
    Text(String),
    /// [`core::depart_section`].
    Section,
    /// [`core::depart_heading`], of `<h1>` to `<h6>`.
    Heading { tag: u8, backref: bool },
    /// [`core::depart_paragraph`].
    Paragraph,
    /// [`inline::depart_literal`].
    Literal,
    /// [`inline::depart_reference`].
    Reference,
    /// [`lists::depart_bullet_list`], with the flag to restore.
    BulletList { compact_simple: bool },
    /// [`lists::depart_field_list`].
    FieldList,
    /// [`desc::depart_desc_signature`].
    DescSignature,
    /// [`desc::depart_parameter_list`], with the closing bracket.
    DescParameterList { close: &'static str },
    /// [`desc::depart_desc_parameter`].
    DescParameter,
    /// [`desc::depart_desc_optional`].
    DescOptional,
    /// [`tables::depart_table`].
    Table,
    /// [`tables::depart_caption`].
    TableCaption,
    /// [`notes::depart_note`], of a footnote or a citation.
    Note,
    /// [`notes::depart_label`].
    Label,
    /// The body is cut back to `start`: what the children wrote is dropped,
    /// what they changed elsewhere stays.
    Discard { start: usize },
    /// What the children wrote, the body from `start` on, moves to
    /// [`Translator::title`].
    DocumentTitle { start: usize },
}

/// One walk over a tree, and the state docutils' and Sphinx's translators
/// keep on themselves.
pub(crate) struct Translator<'t> {
    pub(crate) cx: &'t WriteCx<'t>,
    pub(crate) settings: Settings,
    /// `self.body`. Visitors append to it; nothing scans it again.
    pub(crate) body: String,
    /// `self.meta[3:]`: the lines of the `meta` nodes.
    pub(crate) meta: String,
    /// `visitor.title` of a partial render.
    pub(crate) title: String,
    /// `_has_maths_elements`.
    pub(crate) has_maths: bool,
    /// `section_level`: 0 outside any section.
    pub(crate) section_level: usize,
    /// The NOTICE texts of the walk, repeated ones too.
    notices: Vec<String>,
    /// The first kind of the walk that has no visitor, and why it has none:
    /// the reason of its row, or [`NO_ROW`].
    unvisited: Option<(String, &'static str)>,
    /// `in_mailto`: inside a reference whose address is cloaked.
    pub(crate) in_mailto: bool,
    /// Sphinx's `protect_literal_text`, a counter.
    pub(crate) protect_literal_text: usize,
    pub(crate) lists: lists::State,
    pub(crate) desc: desc::State,
    pub(crate) tables: tables::State,
    pub(crate) messages: messages::Queue,
    /// From the root to the node being visited, each node with its index
    /// among its parent's children.
    path: Vec<(&'t Node, usize)>,
    sink: &'t mut DiagnosticSink,
}

impl<'t> Translator<'t> {
    pub(crate) fn new(
        cx: &'t WriteCx<'t>,
        settings: Settings,
        sink: &'t mut DiagnosticSink,
    ) -> Translator<'t> {
        Translator {
            cx,
            settings,
            body: String::new(),
            meta: String::new(),
            title: String::new(),
            has_maths: false,
            section_level: 0,
            notices: Vec::new(),
            in_mailto: false,
            protect_literal_text: 0,
            lists: lists::State::default(),
            desc: desc::State::default(),
            tables: tables::State::default(),
            messages: messages::Queue::default(),
            path: Vec::new(),
            unvisited: None,
            sink,
        }
    }

    /// Visits `node`, its parent's child number `index` (0 for the root),
    /// walks its children and departs. The only recursion of the walk: its
    /// frame bounds the nesting a stack can hold.
    pub(crate) fn walk(&mut self, node: &'t Node, index: usize) -> Result<(), SphinxCrash> {
        self.path.push((node, index));
        let close = self.visit(node)?;
        if !matches!(close, Close::Skip) {
            for (index, child) in node.children.iter().enumerate() {
                self.walk(child, index)?;
            }
            self.depart(node, close)?;
        }
        self.path.pop();
        Ok(())
    }

    /// A kind that never reaches the writer, or has no row, is noted in
    /// [`Self::unvisited`] and skipped with its children.
    fn visit(&mut self, node: &'t Node) -> Result<Close, SphinxCrash> {
        let reason = match kind_state(node.kind) {
            Some(Ported(visit)) => return visit(self, node),
            Some(Never(reason)) => reason,
            None => NO_ROW,
        };
        self.unvisited
            .get_or_insert_with(|| (node.kind.to_string(), reason));
        Ok(Close::Skip)
    }

    fn depart(&mut self, node: &'t Node, close: Close) -> Result<(), SphinxCrash> {
        match close {
            Close::Skip | Close::None => {}
            Close::Tag(text) => self.body.push_str(text),
            Close::Text(text) => self.body.push_str(&text),
            Close::Section => core::depart_section(self, node)?,
            Close::Heading { tag, backref } => core::depart_heading(self, node, tag, backref)?,
            Close::Paragraph => core::depart_paragraph(self, node)?,
            Close::Literal => inline::depart_literal(self, node)?,
            Close::Reference => inline::depart_reference(self, node)?,
            Close::BulletList { compact_simple } => lists::depart_bullet_list(self, compact_simple),
            Close::FieldList => lists::depart_field_list(self),
            Close::DescSignature => desc::depart_desc_signature(self, node)?,
            Close::DescParameterList { close } => desc::depart_parameter_list(self, node, close)?,
            Close::DescParameter => desc::depart_desc_parameter(self, node)?,
            Close::DescOptional => desc::depart_desc_optional(self, node)?,
            Close::Table => tables::depart_table(self, node)?,
            Close::TableCaption => tables::depart_caption(self, node)?,
            Close::Note => notes::depart_note(self, node)?,
            Close::Label => notes::depart_label(self, node)?,
            Close::Discard { start } => self.body.truncate(start),
            Close::DocumentTitle { start } => self.title = self.body.split_off(start),
        }
        Ok(())
    }

    /// docutils' `node.parent` of the node being visited.
    pub(crate) fn parent(&self) -> Option<&'t Node> {
        self.ancestor(1)
    }

    /// The parent for 1, the parent's parent for 2.
    pub(crate) fn ancestor(&self, n: usize) -> Option<&'t Node> {
        let (node, _) = self.path.iter().rev().nth(n)?;
        Some(node)
    }

    /// The parent first, the root last.
    pub(crate) fn ancestors(&self) -> impl Iterator<Item = &'t Node> + '_ {
        self.path.iter().rev().skip(1).map(|(node, _)| *node)
    }

    /// The index of the node being visited in `parent.children`.
    pub(crate) fn index(&self) -> usize {
        self.path.last().map_or(0, |(_, index)| *index)
    }

    /// The child of the parent before the node being visited, of any kind.
    pub(crate) fn previous_sibling(&self) -> Option<&'t Node> {
        self.parent()?.children.get(self.index().checked_sub(1)?)
    }

    /// The child of the parent after the node being visited, of any kind.
    pub(crate) fn next_sibling(&self) -> Option<&'t Node> {
        self.parent()?.children.get(self.index() + 1)
    }

    /// Appends [`tag::starttag`] to the body.
    pub(crate) fn starttag(&mut self, node: &Node, tagname: &str, suffix: &str, atts: Atts<'_>) {
        let tag = tag::starttag(node, tagname, suffix, atts, self.in_mailto);
        self.body.push_str(&tag);
    }

    /// Appends [`tag::emptytag`] to the body.
    pub(crate) fn emptytag(&mut self, node: &Node, tagname: &str, suffix: &str, atts: Atts<'_>) {
        let tag = tag::emptytag(node, tagname, suffix, atts, self.in_mailto);
        self.body.push_str(&tag);
    }

    /// `get_node_location(node)` of the node being visited
    /// ([`messages::written_location`]); in a partial render, that of its
    /// document, whatever the node.
    pub(crate) fn node_location(&self) -> Location {
        if self.settings.partial {
            return partial_location();
        }
        match self.path.last() {
            Some((node, _)) => messages::written_location(self, node).logger(self.cx),
            None => Location::None,
        }
    }

    /// Where a crash at the node being visited is reported
    /// ([`messages::markup_location`]).
    pub(crate) fn crash_location(&self) -> Location {
        match self.path.last() {
            Some((node, _)) => messages::markup_location(self, node).logger(self.cx),
            None => Location::None,
        }
    }

    /// `logger.warning(message, location=node)` for the node being visited.
    pub(crate) fn warn_at_node(&mut self, message: String, category: Category) {
        let location = self.node_location();
        self.push_warning(location, message, category);
    }

    /// `logger.warning(message)`.
    pub(crate) fn warn(&mut self, message: String, category: Category) {
        self.push_warning(Location::None, message, category);
    }

    fn push_warning(&mut self, location: Location, message: String, category: Category) {
        self.record(Diagnostic {
            location,
            severity: Severity::Warning,
            message,
            category,
        });
    }

    /// Adds `record` to the page's stream, as it is.
    pub(crate) fn record(&mut self, record: Diagnostic) {
        self.sink.push_next(record);
    }

    /// Keeps a NOTICE for the page. A partial render keeps none: what it
    /// renders is on a page too, which gives the same ones.
    pub(crate) fn notice(&mut self, text: String) {
        if !self.settings.partial {
            self.notices.push(text);
        }
    }

    /// A Python exception raised at the node being visited.
    pub(crate) fn crash(&self, exception: &'static str, message: String) -> SphinxCrash {
        SphinxCrash::python(exception, message, LogLocation::None)
            .rendered_at(self.crash_location())
    }
}

/// Where Sphinx locates a record of a partial render: at the source of the
/// document `render_partial` makes (`new_document('<partial node>')`), a
/// relative path that the logger joins to the working directory, with no line.
fn partial_location() -> Location {
    let source = Path::new("<partial node>");
    let source = match std::env::current_dir() {
        Ok(dir) => dir.join(source),
        Err(_) => source.to_path_buf(),
    };
    Location::Verbatim(format!("{}:", source.display()))
}

/// What the writer does with a kind.
#[derive(Clone, Copy)]
pub(crate) enum KindState {
    /// Ported: its visit half.
    Ported(VisitFn),
    /// Never reaches the writer: why. A page with such a node is refused
    /// with this reason ([`Output::unvisited`]).
    Never(&'static str),
}

/// The reason of a kind that is not in [`KINDS`].
const NO_ROW: &str = "no row in KINDS";

const DOCINFO: &str = "docinfo and its children: the metadata collector pops the docinfo";
const C_DOMAINS: &str = "no producer: the C and C++ domains are M5";

/// One row per kind, sorted by kind. The only place where a node's kind
/// selects code.
pub(crate) const KINDS: &[(&str, KindState)] = &[
    ("#text", Ported(core::visit_text)),
    ("abbreviation", Ported(core::visit_abbreviation)),
    ("acks", Ported(lists::visit_transparent)),
    ("acronym", Ported(core::visit_acronym)),
    ("address", Never(DOCINFO)),
    ("admonition", Ported(blocks::visit_admonition)),
    ("attention", Ported(blocks::visit_admonition)),
    ("attribution", Ported(lists::visit_attribution)),
    ("author", Never(DOCINFO)),
    ("authors", Never(DOCINFO)),
    ("block_quote", Ported(lists::visit_block_quote)),
    ("bullet_list", Ported(lists::visit_bullet_list)),
    ("caption", Ported(media::visit_caption)),
    ("caution", Ported(blocks::visit_admonition)),
    ("centered", Ported(blocks::visit_centered)),
    ("citation", Ported(notes::visit_citation)),
    (
        "citation_reference",
        Never("the citation domain turns it into a pending_xref at read time"),
    ),
    ("classifier", Ported(lists::visit_classifier)),
    ("colspec", Ported(tables::visit_colspec)),
    ("comment", Ported(inline::visit_skipped)),
    ("compact_paragraph", Ported(lists::visit_transparent)),
    ("compound", Ported(blocks::visit_compound)),
    ("contact", Never(DOCINFO)),
    ("container", Ported(blocks::visit_container)),
    ("copyright", Never(DOCINFO)),
    ("danger", Ported(blocks::visit_admonition)),
    ("date", Never(DOCINFO)),
    ("decoration", Ported(inline::visit_decoration)),
    ("definition", Ported(lists::visit_definition)),
    ("definition_list", Ported(lists::visit_definition_list)),
    (
        "definition_list_item",
        Ported(lists::visit_definition_list_item),
    ),
    ("desc", Ported(desc::visit_desc)),
    ("desc_addname", Ported(desc::visit_desc_span)),
    ("desc_annotation", Ported(desc::visit_desc_annotation)),
    ("desc_content", Ported(desc::visit_desc_content)),
    ("desc_inline", Never(C_DOMAINS)),
    ("desc_name", Ported(desc::visit_desc_span)),
    ("desc_optional", Ported(desc::visit_desc_optional)),
    ("desc_parameter", Ported(desc::visit_desc_parameter)),
    ("desc_parameterlist", Ported(desc::visit_desc_parameterlist)),
    ("desc_returns", Ported(desc::visit_desc_returns)),
    ("desc_sig_element", Never(C_DOMAINS)),
    ("desc_sig_keyword", Ported(core::visit_inline)),
    ("desc_sig_keyword_type", Never(C_DOMAINS)),
    ("desc_sig_literal_char", Never(C_DOMAINS)),
    ("desc_sig_literal_number", Ported(core::visit_inline)),
    ("desc_sig_literal_string", Ported(core::visit_inline)),
    ("desc_sig_name", Ported(core::visit_inline)),
    ("desc_sig_operator", Ported(core::visit_inline)),
    ("desc_sig_punctuation", Ported(core::visit_inline)),
    ("desc_sig_space", Ported(core::visit_inline)),
    ("desc_signature", Ported(desc::visit_desc_signature)),
    ("desc_signature_line", Never(C_DOMAINS)),
    ("desc_type", Never(C_DOMAINS)),
    ("desc_type_parameter", Ported(desc::visit_desc_parameter)),
    (
        "desc_type_parameter_list",
        Ported(desc::visit_desc_type_parameter_list),
    ),
    ("description", Ported(lists::visit_description)),
    ("docinfo", Never(DOCINFO)),
    ("doctest_block", Ported(blocks::visit_literal_block)),
    ("document", Ported(core::visit_document)),
    (
        "download_reference",
        Ported(numbering::visit_download_reference),
    ),
    ("emphasis", Ported(core::visit_emphasis)),
    ("entry", Ported(tables::visit_entry)),
    ("enumerated_list", Ported(lists::visit_enumerated_list)),
    ("error", Ported(blocks::visit_admonition)),
    ("field", Ported(lists::visit_field)),
    ("field_body", Ported(lists::visit_field_body)),
    ("field_list", Ported(lists::visit_field_list)),
    ("field_name", Ported(lists::visit_field_name)),
    ("figure", Ported(media::visit_figure)),
    ("footer", Ported(inline::visit_discarded)),
    ("footnote", Ported(notes::visit_footnote)),
    (
        "footnote_reference",
        Ported(notes::visit_footnote_reference),
    ),
    ("generated", Ported(inline::visit_generated)),
    ("glossary", Ported(lists::visit_transparent)),
    ("header", Ported(inline::visit_discarded)),
    (
        "highlightlang",
        Never("HighlightLanguageTransform removes it (src/transforms/post.rs)"),
    ),
    ("hint", Ported(blocks::visit_admonition)),
    ("hlist", Ported(blocks::visit_hlist)),
    ("hlistcol", Ported(blocks::visit_hlistcol)),
    ("image", Ported(media::visit_image)),
    ("important", Ported(blocks::visit_admonition)),
    ("index", Ported(inline::visit_skipped)),
    ("inline", Ported(core::visit_inline)),
    ("label", Ported(notes::visit_label)),
    ("legend", Ported(media::visit_legend)),
    ("line", Ported(lists::visit_line)),
    ("line_block", Ported(lists::visit_line_block)),
    ("list_item", Ported(lists::visit_list_item)),
    ("literal", Ported(inline::visit_literal)),
    ("literal_block", Ported(blocks::visit_literal_block)),
    ("literal_emphasis", Ported(core::visit_emphasis)),
    ("literal_strong", Ported(core::visit_strong)),
    ("manpage", Ported(core::visit_emphasis)),
    ("math", Ported(math::visit_math)),
    ("math_block", Ported(math::visit_math_block)),
    ("meta", Ported(inline::visit_meta)),
    ("note", Ported(blocks::visit_admonition)),
    ("number_reference", Ported(inline::visit_reference)),
    (
        "only",
        Never("OnlyNodeTransform removes it (src/transforms/post.rs)"),
    ),
    ("option", Ported(lists::visit_option)),
    ("option_argument", Ported(lists::visit_option_argument)),
    ("option_group", Ported(lists::visit_option_group)),
    ("option_list", Ported(lists::visit_option_list)),
    ("option_list_item", Ported(lists::visit_transparent)),
    ("option_string", Ported(lists::visit_transparent)),
    ("organization", Never(DOCINFO)),
    ("paragraph", Ported(core::visit_paragraph)),
    ("pending", Never("the read transforms resolve every one")),
    (
        "pending_xref",
        Never("the resolver replaces every one (src/env/resolve.rs)"),
    ),
    (
        "pending_xref_condition",
        Never("a child of pending_xref only; the resolver takes its children"),
    ),
    ("problematic", Ported(inline::visit_problematic)),
    ("production", Ported(lists::visit_transparent)),
    ("productionlist", Ported(blocks::visit_productionlist)),
    ("raw", Ported(inline::visit_raw)),
    ("reference", Ported(inline::visit_reference)),
    ("revision", Never(DOCINFO)),
    ("row", Ported(tables::visit_row)),
    ("rubric", Ported(blocks::visit_rubric)),
    ("section", Ported(core::visit_section)),
    ("seealso", Ported(blocks::visit_admonition)),
    ("sidebar", Ported(blocks::visit_sidebar)),
    ("status", Never(DOCINFO)),
    ("strong", Ported(core::visit_strong)),
    ("subscript", Ported(core::visit_subscript)),
    ("substitution_definition", Ported(inline::visit_skipped)),
    (
        "substitution_reference",
        Never("the Substitutions transform replaces every one"),
    ),
    ("subtitle", Ported(blocks::visit_subtitle)),
    ("superscript", Ported(core::visit_superscript)),
    ("system_message", Ported(messages::visit_system_message)),
    ("table", Ported(tables::visit_table)),
    ("tabular_col_spec", Ported(inline::visit_skipped)),
    ("target", Ported(inline::visit_target)),
    ("tbody", Ported(tables::visit_tbody)),
    ("term", Ported(lists::visit_term)),
    ("tgroup", Ported(tables::visit_tgroup)),
    ("thead", Ported(tables::visit_thead)),
    ("tip", Ported(blocks::visit_admonition)),
    ("title", Ported(core::visit_title)),
    ("title_reference", Ported(core::visit_title_reference)),
    ("toctree", Ported(inline::visit_skipped)),
    ("topic", Ported(blocks::visit_topic)),
    ("transition", Ported(core::visit_transition)),
    ("version", Never(DOCINFO)),
    ("versionmodified", Ported(blocks::visit_versionmodified)),
    ("warning", Ported(blocks::visit_admonition)),
];

pub(crate) fn kind_state(kind: &str) -> Option<KindState> {
    let row = KINDS.binary_search_by_key(&kind, |(kind, _)| *kind).ok()?;
    Some(KINDS[row].1)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::Path;

    use regex::Regex;

    use super::golden::{partial, translate_source, translate_tree, translated};
    use super::*;
    use crate::doctree::{AttrValue, Span};
    use crate::html::config::HtmlConfig;
    use crate::html::context::test_config;

    fn writer_config(conf: &str) -> WriterConfig {
        let (dir, config) = test_config(conf, &[]);
        WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config)
    }

    /// Runs `check` over a page translator that has not begun its walk, and
    /// returns what it logged.
    fn with_translator(
        doctree: &Doctree,
        check: impl for<'t> FnOnce(&mut Translator<'t>, &'t Node),
    ) -> Vec<Diagnostic> {
        let config = writer_config("");
        let cx = WriteCx {
            config: &config,
            docname: "index",
            doctree,
            source_path: Path::new("<SRCDIR>/index.rst"),
            srcdir: Path::new("<SRCDIR>"),
            env: &BuildEnvironment::default(),
            imgpath: "_images",
            images: &media::NO_IMAGES,
            dlpath: "_downloads",
        };
        let mut sink = DiagnosticSink::default();
        let mut tr = Translator::new(&cx, Settings::page(&config), &mut sink);
        check(&mut tr, &cx.doctree.root);
        sink.into_ordered()
    }

    fn at_line(kind: &'static str, line: u32, children: Vec<Node>) -> Node {
        let span = Span { line, ..Span::ZERO };
        let mut node = Node::elem(kind, span);
        node.children = children;
        node
    }

    fn index_tree(root: Node) -> Doctree {
        Doctree {
            root,
            sources: vec!["<SRCDIR>/index.rst".to_string()],
        }
    }

    /// Puts `node` and the first child of each node below it on the path.
    fn enter_first_children<'t>(tr: &mut Translator<'t>, node: &'t Node) {
        let mut next = Some(node);
        while let Some(node) = next {
            tr.path.push((node, 0));
            next = node.children.first();
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn an_empty_document_gives_the_viewport_meta_line() {
        for translated in [
            translated("core/docutils_snippets/docutils-0002", "index"),
            translate_source("", "").unwrap(),
            translate_source(".. a comment\n", "").unwrap(),
        ] {
            assert_eq!(translated.output.body, "");
            assert_eq!(translated.output.metatags, VIEWPORT_META);
            assert!(!translated.output.has_maths);
            assert_eq!(translated.records, []);
        }
    }

    /// The page names the first one of the walk; a partial render names none.
    /// Neither prints the node or its children.
    #[test]
    fn a_kind_without_a_visitor_is_an_internal_error() {
        let around = |kind, child| at_line(kind, 1, vec![child]);
        let paragraph = || around("paragraph", text("x"));
        let removed = "OnlyNodeTransform removes it (src/transforms/post.rs)";
        let no_row = "no row in KINDS";
        let rows = [
            (vec![around("only", paragraph())], "only", removed),
            (
                vec![around("nosuchkind", paragraph())],
                "nosuchkind",
                no_row,
            ),
            (
                vec![around("nosuchkind", paragraph()), around("only", text("x"))],
                "nosuchkind",
                no_row,
            ),
            (
                vec![around("only", around("nosuchkind", paragraph()))],
                "only",
                removed,
            ),
        ];
        for (children, kind, reason) in rows {
            let root = at_line("document", 0, children);
            let (html, records) = partial("", &root.children[0]).unwrap();
            assert_eq!((html.as_str(), records), ("", vec![]), "{kind}");
            let translated = translate_tree(root).unwrap();
            assert_eq!(
                translated.output.unvisited,
                Some((kind.to_string(), reason))
            );
            assert_eq!(translated.output.body, "", "{kind}");
            assert_eq!(translated.output.metatags, VIEWPORT_META, "{kind}");
            assert_eq!(translated.records, [], "{kind}");
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn settings_of_a_page_and_of_a_partial() {
        let settings = |cloak_email_addresses, compact_lists, partial| Settings {
            cloak_email_addresses,
            compact_lists,
            partial,
        };
        assert_eq!(
            Settings::page(&writer_config("")),
            settings(true, true, false)
        );
        assert_eq!(
            Settings::page(&writer_config("html_compact_lists = False\n")),
            settings(true, false, false)
        );
        assert_eq!(Settings::partial(), settings(false, true, true));

        let doctree = index_tree(at_line("document", 0, vec![]));
        let records = with_translator(&doctree, |tr, root| {
            let mut sink = DiagnosticSink::default();
            assert_eq!(render_partial(tr.cx, root, &mut sink), Ok(String::new()));
            assert_eq!(sink.into_ordered(), []);
        });
        assert_eq!(records, []);
    }

    // oracle (Sphinx 9.1.0): the records of a title in the relation bars, the
    // page title, the local toc and the sidebar toctree.
    #[test]
    fn a_partial_render_is_located_at_the_partial_node() {
        let mut literal = at_line("literal", 7, vec![Node::text_node("z", Span::ZERO)]);
        literal.attrs.classes = vec!["code".to_string()];
        literal.set("language", AttrValue::Str("nosuch".to_string()));
        let title = at_line("title", 7, vec![literal]);
        let doctree = index_tree(at_line("document", 0, vec![]));
        let page_records = with_translator(&doctree, |tr, _| {
            let mut sink = DiagnosticSink::default();
            let html = render_partial(tr.cx, &title, &mut sink).unwrap();
            assert_eq!(
                html,
                "<code class=\"code docutils literal highlight highlight-nosuch\">z</code>"
            );
            let place = std::env::current_dir().unwrap().join("<partial node>");
            assert_eq!(
                sink.into_ordered(),
                [Diagnostic {
                    location: Location::Verbatim(format!("{}:", place.display())),
                    severity: Severity::Warning,
                    message: "Pygments lexer name 'nosuch' is not known".to_string(),
                    category: Category::TypeSub(
                        "misc".to_string(),
                        "highlighting_failure".to_string()
                    ),
                }]
            );
        });
        assert_eq!(page_records, []);
    }

    /// The page's own render gives each notice; a partial render of a part
    /// of it gives none.
    #[test]
    fn a_partial_render_has_no_notices() {
        let doctree = index_tree(at_line("document", 0, vec![]));
        with_translator(&doctree, |tr, _| {
            tr.notice("n".to_string());
            tr.notice("n".to_string());
            assert_eq!(tr.notices, ["n", "n"]);
            let mut sink = DiagnosticSink::default();
            let mut partial = Translator::new(tr.cx, Settings::partial(), &mut sink);
            partial.notice("n".to_string());
            assert!(partial.notices.is_empty());
        });
    }

    #[test]
    fn the_class_predicates_cover_the_table() {
        let count = |is: fn(&str) -> bool| KINDS.iter().filter(|(kind, _)| is(kind)).count();
        assert_eq!(count(kinds::is_sequential), 5);
        assert_eq!(count(kinds::is_admonition), 14);
        assert_eq!(count(kinds::is_invisible), 5);
    }

    #[test]
    fn the_node_location_is_the_nearest_stamped_ancestor() {
        let paragraph = at_line("paragraph", 7, vec![at_line("emphasis", 0, vec![])]);
        let stamped = index_tree(at_line("document", 0, vec![paragraph]));
        let content = at_line("desc_content", 4, vec![at_line("emphasis", 0, vec![])]);
        let desc = at_line("desc", 3, vec![content]);
        let unstamped = index_tree(at_line("document", 1, vec![desc]));
        let line_7 = Location::Path {
            path: "<SRCDIR>/index.rst".to_string(),
            line: Some(7),
        };
        let rows = [
            (stamped, line_7, Some("<SRCDIR>/index.rst:7")),
            (unstamped, Location::None, None),
        ];
        for (doctree, location, rendered) in rows {
            with_translator(&doctree, |tr, root| {
                enter_first_children(tr, root);
                assert_eq!(tr.node_location(), location);
                let crash = tr.crash("AssertionError", String::new());
                assert_eq!(crash.exception, "AssertionError");
                assert_eq!(crash.message, "");
                assert_eq!(crash.category, None);
                assert!(!crash.deliberate);
                assert_eq!(crash.rendered_location.as_deref(), rendered);
            });
        }
    }

    #[test]
    fn records_keep_their_order_and_their_location() {
        let doctree = index_tree(at_line(
            "document",
            0,
            vec![at_line("paragraph", 7, vec![])],
        ));
        let category = Category::Type("image".to_string());
        let records = with_translator(&doctree, |tr, root| {
            enter_first_children(tr, root);
            tr.warn_at_node("first".to_string(), category.clone());
            tr.warn("second".to_string(), Category::None);
        });
        let warning = |location, message: &str, category| Diagnostic {
            location,
            severity: Severity::Warning,
            message: message.to_string(),
            category,
        };
        let line_7 = Location::Path {
            path: "<SRCDIR>/index.rst".to_string(),
            line: Some(7),
        };
        assert_eq!(
            records,
            [
                warning(line_7, "first", category),
                warning(Location::None, "second", Category::None),
            ]
        );
    }

    #[test]
    fn the_path_gives_the_ancestors_and_the_siblings() {
        let item = at_line(
            "list_item",
            3,
            vec![
                at_line("comment", 3, vec![]),
                at_line("paragraph", 4, vec![]),
                at_line("target", 5, vec![]),
            ],
        );
        let doctree = index_tree(at_line("document", 0, vec![item]));
        with_translator(&doctree, |tr, root| {
            let kind = |node: Option<&Node>| node.map(|node| node.kind);
            tr.path.push((root, 0));
            assert_eq!(kind(tr.parent()), None);
            assert_eq!(kind(tr.previous_sibling()), None);
            assert_eq!(kind(tr.next_sibling()), None);
            let item = &root.children[0];
            tr.path.push((item, 0));
            tr.path.push((&item.children[1], 1));
            assert_eq!(tr.index(), 1);
            assert_eq!(kind(tr.parent()), Some("list_item"));
            assert_eq!(kind(tr.ancestor(1)), Some("list_item"));
            assert_eq!(kind(tr.ancestor(2)), Some("document"));
            assert_eq!(kind(tr.ancestor(3)), None);
            let ancestors: Vec<_> = tr.ancestors().map(|node| node.kind).collect();
            assert_eq!(ancestors, ["list_item", "document"]);
            assert_eq!(kind(tr.previous_sibling()), Some("comment"));
            assert_eq!(kind(tr.next_sibling()), Some("target"));
        });
    }

    fn text(text: &str) -> Node {
        Node::text_node(text, Span::ZERO)
    }

    #[test]
    fn the_walk_visits_each_child_and_closes_as_the_visit_half_says() {
        let rows = [
            (at_line("comment", 1, vec![text("x")]), ""),
            (
                at_line("caption", 1, vec![text("x")]),
                "<p><span class=\"caption-text\">x</span></p>\n",
            ),
            (at_line("emphasis", 1, vec![text("x")]), "<em>x</em>"),
            (
                at_line("compound", 1, vec![text("x")]),
                "<div class=\"compound\">\nx</div>\n",
            ),
        ];
        for (node, expected) in rows {
            let kind = node.kind;
            // The text after the node shows that the walk goes on.
            let root = at_line("document", 0, vec![node, text("|")]);
            let body = translate_tree(root).unwrap().output.body;
            assert_eq!(body, format!("{expected}|"), "{kind}");
        }
    }

    /// A `title` gives the translator's `title`, any other node the body.
    #[test]
    fn a_partial_render_returns_the_title_or_the_fragment() {
        let doctree = index_tree(at_line("document", 0, vec![]));
        for (kind, expected) in [("title", "x"), ("paragraph", "<p>x</p>\n")] {
            let node = at_line(kind, 1, vec![text("x")]);
            with_translator(&doctree, |tr, _| {
                let mut sink = DiagnosticSink::default();
                let rendered = render_partial(tr.cx, &node, &mut sink).unwrap();
                assert_eq!(rendered, expected, "{kind}");
            });
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn the_state_protects_or_cloaks_text() {
        let doctree = index_tree(at_line("document", 0, vec![text("a  b.c@d")]));
        for (protect_literal_text, in_mailto, expected) in [
            (0, false, "a  b.c&#64;d"),
            (0, true, "a  b<span>&#46;</span>c<span>&#64;</span>d"),
            (
                1,
                true,
                "<span class=\"pre\">a</span>&#160; <span class=\"pre\">b.c&#64;d</span>",
            ),
        ] {
            with_translator(&doctree, |tr, root| {
                tr.protect_literal_text = protect_literal_text;
                tr.in_mailto = in_mailto;
                tr.walk(root, 0).unwrap();
                assert_eq!(tr.body, expected);
            });
        }
    }

    #[test]
    fn a_500_level_nested_block_quote_translates_on_a_16_mib_stack() {
        const DEPTH: usize = 500;
        let output = crate::html::on_render_stack(|| {
            let mut node = at_line("paragraph", 1, vec![Node::text_node("x", Span::ZERO)]);
            for _ in 0..DEPTH {
                node = at_line("block_quote", 1, vec![node]);
            }
            translate_tree(at_line("document", 0, vec![node])).map(|translated| translated.output)
        });
        let output = output.unwrap();
        let opened = output.body.matches("<blockquote").count();
        assert_eq!(opened, DEPTH);
        assert_eq!(output.body.matches("</blockquote>").count(), DEPTH);
    }

    /// The names of the element classes of `docutils.nodes` and
    /// `sphinx.addnodes` that name a node.
    //
    // oracle: docutils 0.22.4 and Sphinx 9.1.0.
    const NODE_CLASSES: &str = "\
        abbreviation acks acronym address admonition attention attribution \
        author authors block_quote bullet_list caption caution centered \
        citation citation_reference classifier colspec comment \
        compact_paragraph compound contact container copyright danger date \
        decoration definition definition_list definition_list_item desc \
        desc_addname desc_annotation desc_content desc_inline desc_name \
        desc_optional desc_parameter desc_parameterlist desc_returns \
        desc_sig_element desc_sig_keyword desc_sig_keyword_type \
        desc_sig_literal_char desc_sig_literal_number \
        desc_sig_literal_string desc_sig_name desc_sig_operator \
        desc_sig_punctuation desc_sig_space desc_signature \
        desc_signature_line desc_type desc_type_parameter \
        desc_type_parameter_list description docinfo doctest_block \
        document download_reference emphasis entry enumerated_list error \
        field field_body field_list field_name figure footer footnote \
        footnote_reference generated glossary header highlightlang hint \
        hlist hlistcol image important index inline label legend line \
        line_block list_item literal literal_block literal_emphasis \
        literal_strong manpage math math_block meta note number_reference \
        only option option_argument option_group option_list \
        option_list_item option_string organization paragraph pending \
        pending_xref pending_xref_condition problematic production \
        productionlist raw reference revision row rubric section seealso \
        sidebar start_of_file status strong subscript \
        substitution_definition substitution_reference subtitle \
        superscript system_message table tabular_col_spec target tbody \
        term tgroup thead tip title title_reference toctree topic \
        transition version versionmodified warning";

    /// Lines of the fixtures that look like an element's: text of raw HTML
    /// and of an option list.
    const TEXT_LINES: [&str; 4] = ["b", "file", "hr", "port"];

    /// The text of every `.rs` file below `dir`, the directory `skipped`
    /// left out.
    fn rust_sources(dir: &Path, skipped: &Path) -> Vec<String> {
        let mut sources = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path != skipped {
                    sources.extend(rust_sources(&path, skipped));
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                sources.push(fs::read_to_string(path).unwrap());
            }
        }
        sources
    }

    /// The kinds the crate's producers name where they make a node or change
    /// its kind: a literal or a constant of `src/doctree/kinds.rs`. A
    /// variable is not followed.
    fn produced_kinds(
        sources: &[String],
        constants: &BTreeMap<String, String>,
    ) -> BTreeSet<String> {
        let made = Regex::new(r"(?:Node::elem|new_node)\(\s*([^,()]+?)\s*[,)]").unwrap();
        let assigned = Regex::new(r"\.kind\s*=\s*([^;=]+?)\s*;").unwrap();
        let literal = Regex::new(r#"^"([^"]+)"$"#).unwrap();
        let constant = Regex::new(r"^(?:crate::doctree::)?kinds::(\w+)$").unwrap();
        let mut kinds = BTreeSet::new();
        for source in sources {
            for found in made
                .captures_iter(source)
                .chain(assigned.captures_iter(source))
            {
                if let Some(name) = literal.captures(&found[1]) {
                    kinds.insert(name[1].to_string());
                } else if let Some(name) = constant.captures(&found[1]) {
                    kinds.extend(constants.get(&name[1]).cloned());
                }
            }
        }
        kinds
    }

    /// The element names of the trees the six doctree fixtures expect.
    fn fixture_elements(fixtures: &Path) -> BTreeSet<String> {
        const CASES: [(&str, &[&str]); 5] = [
            ("doctree_differential.json", &["pseudo_xml"]),
            ("sphinx_doctree_differential.json", &["pseudo_xml"]),
            (
                "sphinx_docutils_doctree_differential.json",
                &["post_read", "resolved"],
            ),
            ("read_state_differential.json", &["pseudo_xml"]),
            (
                "sphinx_smartquotes_differential.json",
                &["pseudo_xml", "pseudo_xml_off"],
            ),
        ];
        let read = |name: &str| -> serde_json::Value {
            serde_json::from_slice(&fs::read(fixtures.join(name)).unwrap()).unwrap()
        };
        let element = Regex::new(r"(?m)^ *<([A-Za-z_][A-Za-z0-9_]*)( [^\n]*)?>$").unwrap();
        let mut elements = BTreeSet::new();
        let mut scan = |tree: &serde_json::Value| {
            let tree = tree.as_str().unwrap();
            elements.extend(
                element
                    .captures_iter(tree)
                    .map(|found| found[1].to_string()),
            );
        };
        for (name, trees) in CASES {
            for case in read(name)["cases"].as_array().unwrap() {
                trees.iter().for_each(|tree| scan(&case[tree]));
            }
        }
        for project in read("env_differential.json")["projects"]
            .as_array()
            .unwrap()
        {
            let trees = project["expect"]["resolved_pformat"].as_object().unwrap();
            trees.values().for_each(&mut scan);
        }
        elements
    }

    /// The table has a row for each kind a tree can hold, from three
    /// sources: the producers, the expected trees of the fixtures, and the
    /// node-class names among the string literals of `src/`, for a kind that
    /// reaches its producer through a variable.
    #[test]
    fn every_kind_has_a_row() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let src = root.join("src");
        let constants = fs::read_to_string(src.join("doctree").join("kinds.rs")).unwrap();
        let constants: BTreeMap<String, String> =
            Regex::new(r#"pub const (\w+): &str = "([^"]+)";"#)
                .unwrap()
                .captures_iter(&constants)
                .map(|found| (found[1].to_string(), found[2].to_string()))
                .collect();
        let sources = rust_sources(&src, &src.join("html"));

        let produced = produced_kinds(&sources, &constants);
        for kind in ["hlist", "glossary", "productionlist"] {
            assert!(produced.contains(kind), "no producer of {kind} found");
        }

        let mut in_fixtures = fixture_elements(&root.join("tests").join("fixtures"));
        for text in TEXT_LINES {
            assert!(in_fixtures.remove(text), "no line <{text}> in the fixtures");
            assert!(kind_state(text).is_none(), "{text} has a row");
        }

        let classes: BTreeSet<&str> = NODE_CLASSES.split_whitespace().collect();
        let literal = Regex::new(r#""([a-z_]+)""#).unwrap();
        let named: BTreeSet<String> = sources
            .iter()
            .flat_map(|source| literal.captures_iter(source))
            .filter(|found| classes.contains(&found[1]))
            .map(|found| found[1].to_string())
            .collect();

        let rows: Vec<&str> = KINDS.iter().map(|(kind, _)| *kind).collect();
        let unsorted: Vec<_> = rows.windows(2).filter(|pair| pair[0] >= pair[1]).collect();
        assert!(unsorted.is_empty(), "not in order: {unsorted:?}");
        let found = [
            ("made in src/", &produced),
            ("in the fixtures", &in_fixtures),
            ("named in src/", &named),
        ];
        for (source, kinds) in found {
            let missing: Vec<_> = kinds
                .iter()
                .filter(|kind| kind_state(kind).is_none())
                .collect();
            assert!(missing.is_empty(), "{source}, without a row: {missing:?}");
        }
        let unfounded: Vec<_> = rows
            .iter()
            .filter(|kind| **kind != "#text")
            .filter(|kind| !found.iter().any(|(_, kinds)| kinds.contains(**kind)))
            .collect();
        assert!(unfounded.is_empty(), "rows of no known kind: {unfounded:?}");
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn partial_renders_follow_sphinx() {
        let elem = |kind: &'static str, children: Vec<Node>| {
            let mut node = Node::elem(kind, Span::ZERO);
            node.children = children;
            node
        };
        let text = |text: &str| Node::text_node(text, Span::ZERO);
        let item = |words: &str| {
            let paragraph = elem(node_kinds::PARAGRAPH, vec![text(words)]);
            elem(node_kinds::LIST_ITEM, vec![paragraph])
        };
        let mut mail = elem(node_kinds::REFERENCE, vec![text("a.b@c.org")]);
        mail.set("refuri", AttrValue::Str("mailto:a.b@c.org".to_string()));
        let mut section = elem(
            node_kinds::SECTION,
            vec![
                elem(node_kinds::TITLE, vec![text("Sec")]),
                elem(node_kinds::PARAGRAPH, vec![text("p")]),
            ],
        );
        section.attrs.ids.push("s".to_string());
        let marked = vec![
            text("Title with "),
            elem(node_kinds::EMPHASIS, vec![text("emph")]),
            text(" and "),
            elem(node_kinds::LITERAL, vec![text("code")]),
            text(" & <amp>"),
        ];
        const NOT_COMPACT: &str = "html_compact_lists = False\n";
        for (node, conf, expected) in [
            (
                elem(
                    node_kinds::PARAGRAPH,
                    vec![text("Write "), mail, text(" x@y & <z>")],
                ),
                "",
                "<p>Write <a class=\"reference external\" href=\"mailto:a.b&#64;c.org\">\
                 a.b&#64;c.org</a> x&#64;y &amp; &lt;z&gt;</p>\n",
            ),
            (
                elem(node_kinds::BULLET_LIST, vec![item("one"), item("two")]),
                NOT_COMPACT,
                "<ul class=\"simple\">\n<li><p>one</p></li>\n<li><p>two</p></li>\n</ul>\n",
            ),
            (
                section,
                "",
                "<section id=\"s\">\n<h1>Sec<a class=\"headerlink\" href=\"#s\" \
                 title=\"Link to this heading\">¶</a></h1>\n<p>p</p>\n</section>\n",
            ),
            (
                elem(node_kinds::TITLE, marked),
                "",
                "Title with <em>emph</em> and <code class=\"docutils literal notranslate\">\
                 <span class=\"pre\">code</span></code> &amp; &lt;amp&gt;",
            ),
            (
                elem(node_kinds::TITLE, vec![text("<no title>")]),
                "",
                "&lt;no title&gt;",
            ),
            (elem(node_kinds::PARAGRAPH, vec![]), "", "<p></p>\n"),
            (
                elem(node_kinds::BULLET_LIST, vec![]),
                NOT_COMPACT,
                "<ul class=\"simple\">\n</ul>\n",
            ),
        ] {
            let (html, records) = partial(conf, &node).unwrap();
            assert_eq!(html, expected);
            assert_eq!(records, []);
        }
    }
}
