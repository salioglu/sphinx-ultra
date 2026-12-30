//! Images and figures: what `StandaloneHTMLBuilder.post_process_images`
//! decides for the images of a page before its translation, and the visitors
//! of `image`, `figure`, `caption` and `legend`.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `H5`
//! `SP/docutils/writers/html5_polyglot/__init__.py`, `SX`
//! `SP/sphinx/writers/html5.py`, `SB`
//! `SP/sphinx/builders/html/__init__.py`, `BB`
//! `SP/sphinx/builders/__init__.py`.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;

use super::escape::encode;
use super::inline::{has_class, reference_href};
use super::tag::Atts;
use super::{attrs, messages, numbering, Close, Translator};
use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Severity};
use crate::doctree::{is_text_element, kinds as node_kinds, AttrValue, Doctree, Node};
use crate::env::collectors::images::FilenameUniqDict;
use crate::html::imagesize::{
    image_size, int_of, measure_file, Measured, SizeAtts, SizeCrash, SizeInput,
};
use crate::html::mime::{classify, MimeClass};
use crate::rst::roles::docutils::PyInt;
use crate::rst::{LogLocation, SphinxCrash};
use crate::utils::{py_repr_str, quote_url_path};

/// `supported_image_types` (`SB:125`): which file of a pattern a page shows,
/// the first type first.
const IMAGE_TYPES: [&str; 4] = ["image/svg+xml", "image/png", "image/gif", "image/jpeg"];

/// `builder.images` (`BB:128`): every image file the pages written so far
/// use, by its path relative to the source directory, with its name in
/// `_images/`, in the order the image pass met them. One per build.
#[derive(Debug, Default)]
pub(crate) struct BuilderImages {
    files: Vec<(String, String)>,
    /// The place of each path in `files`.
    places: BTreeMap<String, usize>,
}

impl BuilderImages {
    /// `images[path] = name`: a path the map holds keeps its place.
    pub(crate) fn insert(&mut self, path: &str, name: &str) {
        if let Some(&place) = self.places.get(path) {
            self.files[place].1 = name.to_string();
        } else {
            self.places.insert(path.to_string(), self.files.len());
            self.files.push((path.to_string(), name.to_string()));
        }
    }

    pub(crate) fn get(&self, path: &str) -> Option<&str> {
        let place = *self.places.get(path)?;
        Some(&self.files[place].1)
    }

    /// Each path and its name.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &str)> + '_ {
        let files = self.files.iter();
        files.map(|(path, name)| (path.as_str(), name.as_str()))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// What the image pass decided for one `image` node. Sphinx's pass changes
/// the tree; this one leaves it alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImagePlan {
    /// `node['uri']` after the pass: the file chosen for a pattern, else the
    /// node's own.
    pub(crate) uri: String,
    /// The `refuri` of the link Sphinx wraps a resized image in; `None` for
    /// an image it leaves alone.
    pub(crate) link: Option<String>,
}

/// The plans of one page, by the address of each `image` node of its
/// doctree.
#[derive(Debug, Default)]
pub(crate) struct ImagePlans {
    by_address: BTreeMap<usize, ImagePlan>,
}

fn address(node: &Node) -> usize {
    std::ptr::from_ref(node) as usize
}

/// What the translation of one page reads of the images.
pub(crate) struct PageImages<'a> {
    /// `builder.images` after this page's pass.
    pub(crate) copied: &'a BuilderImages,
    plans: ImagePlans,
}

impl<'a> PageImages<'a> {
    /// `plans` are those of the doctree the translation walks, which stays
    /// where it is until then.
    pub(crate) fn new(copied: &'a BuilderImages, plans: ImagePlans) -> PageImages<'a> {
        PageImages { copied, plans }
    }

    /// The plan of an `image` node of the page's doctree; `None` for a node
    /// the pass did not see, one of a partial render.
    pub(crate) fn plan(&self, node: &Node) -> Option<&ImagePlan> {
        self.plans.by_address.get(&address(node))
    }
}

/// The images of a page no pass has run over.
pub(crate) static NO_IMAGES: PageImages<'static> = PageImages {
    copied: &BuilderImages {
        files: Vec::new(),
        places: BTreeMap::new(),
    },
    plans: ImagePlans {
        by_address: BTreeMap::new(),
    },
};

/// `post_process_images` (`BB:213-250`, then `SB:961-987`) over every
/// `image` node of `doctree`, those of a `substitution_definition` included.
/// Registers each chosen file `known`, the environment's images, holds in
/// `copied`, and records a pattern no file of which a page can show.
pub(crate) fn post_process_images(
    doctree: &Doctree,
    srcdir: &Path,
    known: &FilenameUniqDict,
    copied: &mut BuilderImages,
    imgpath: &str,
    scaled_link: bool,
    sink: &mut DiagnosticSink,
) -> ImagePlans {
    let mut images = Vec::new();
    collect_images(&doctree.root, false, &mut images);

    let mut plans = ImagePlans::default();
    for (image, _) in &images {
        let uri = attrs::text(image, "uri").unwrap_or_default();
        let uri = match chosen_file(image, uri) {
            Ok(None) => uri.to_string(),
            Ok(Some(file)) => {
                if let Some((_, name)) = known.get(&file) {
                    copied.insert(&file, name);
                }
                file
            }
            Err(message) => {
                // An image has a location of its own: no ancestor is asked.
                let at = messages::nearest_location(image, std::iter::empty());
                sink.push_next(Diagnostic {
                    location: LogLocation::render_node(
                        &doctree.sources,
                        srcdir,
                        at.source.unwrap_or(0),
                        at.line.unwrap_or(0),
                    ),
                    severity: Severity::Warning,
                    message,
                    category: Category::None,
                });
                uri.to_string()
            }
        };
        let plan = ImagePlan { uri, link: None };
        plans.by_address.insert(address(image), plan);
    }

    // After the choices: a later image of the page can register the file.
    for (image, in_reference) in images {
        let resized = ["scale", "width", "height"]
            .iter()
            .any(|key| image.get(key).is_some());
        if !scaled_link || !resized || in_reference || has_class(image, "no-scaled-link") {
            continue;
        }
        if let Some(plan) = plans.by_address.get_mut(&address(image)) {
            plan.link = Some(match copied.get(&plan.uri) {
                Some(name) => format!("{imgpath}/{name}"),
                None => plan.uri.clone(),
            });
        }
    }
    plans
}

/// The `image` nodes of the tree in document order, each with whether its
/// parent is a `reference`.
fn collect_images<'t>(node: &'t Node, in_reference: bool, images: &mut Vec<(&'t Node, bool)>) {
    if node.kind == node_kinds::IMAGE {
        images.push((node, in_reference));
    }
    for child in &node.children {
        collect_images(child, node.kind == node_kinds::REFERENCE, images);
    }
}

/// The file a page shows for an image; `None` for one that keeps its URI and
/// has no file to copy. The error is the message for a pattern no file of
/// which has a type a page can show.
fn chosen_file(image: &Node, uri: &str) -> Result<Option<String>, String> {
    let Some(mut candidates) = attrs::candidates(image) else {
        return Ok(None);
    };
    let has = |key: &str| candidates.iter().any(|(candidate, _)| candidate == key);
    if has("?") {
        return Ok(None);
    }
    if has("*") {
        return Ok(Some(uri.to_string()));
    }
    for image_type in IMAGE_TYPES {
        let mut files = candidates.iter();
        if let Some((_, file)) = files.find(|(key, file)| key == image_type && !file.is_empty()) {
            return Ok(Some(file.clone()));
        }
    }
    let not_found = "a suitable image for html builder not found";
    if candidates.is_empty() {
        return Err(format!("{not_found}: {uri}"));
    }
    candidates.sort();
    let types: Vec<String> = candidates.iter().map(|(key, _)| py_repr_str(key)).collect();
    Err(format!("{not_found}: [{}] ({uri})", types.join(", ")))
}

/// A message the image visitor hands to the writer's messages.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ImageMessage<'a> {
    /// Sphinx's `Could not obtain image size. :scale: option is ignored.`
    ScaleIgnored,
    /// docutils' `Cannot scale image!`: the element's URI and whether it is
    /// a video's.
    CannotScale { uri: &'a str, video: bool },
    /// docutils' `Cannot embed image`: the element's URI.
    CannotEmbed { uri: &'a str },
}

/// The state of the translator this file keeps.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The NOTICE texts of the walk, repeated ones too.
    pub(crate) notices: Vec<String>,
}

/// `SX:771-797`, then `B:1153-1217`.
pub(crate) fn visit_image<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let cx = tr.cx;
    let plan = cx.images.plan(node);
    let file = match plan {
        Some(plan) => &plan.uri,
        None => attrs::text(node, "uri").unwrap_or_default(),
    };
    let uri: Cow<'_, str> = match cx.images.copied.get(file) {
        Some(name) => format!("{}/{}", cx.imgpath, quote_url_path(name)).into(),
        None => file.into(),
    };
    let alt = attrs::text(node, "alt").unwrap_or(&uri);
    let class = classify(&uri);
    let size = size_of(tr, node, file, &uri, class == MimeClass::Video)?;

    let align = attrs::text(node, "align").map(|align| format!("align-{align}"));
    let mut atts = Atts::new();
    if let Some(align) = &align {
        atts = atts.classes(&[align]);
    }
    match attrs::text(node, "loading") {
        Some("lazy") => atts = atts.attr("loading", "lazy"),
        // The image is linked all the same, whatever its type.
        Some("embed") => image_message(tr, node, ImageMessage::CannotEmbed { uri: &uri }),
        _ => {}
    }
    let sizes = [
        ("width", size.width),
        ("height", size.height),
        ("style", size.style),
    ];
    for (name, value) in sizes {
        if let Some(value) = value {
            atts = atts.attr(name, value);
        }
    }

    let is_text = |node: Option<&Node>| node.is_some_and(|node| is_text_element(node.kind));
    let parent = tr.parent();
    let block = !is_text(parent)
        || (parent.is_some_and(|parent| parent.kind == node_kinds::REFERENCE)
            && !is_text(tr.ancestor(2)));
    let suffix = if block { "\n" } else { "" };

    // Sphinx's `reference` around the image, which has the image's ids and
    // classes too.
    let link = plan.and_then(|plan| plan.link.as_deref());
    if let Some(link) = link {
        let href = reference_href(tr, link);
        let class = if block {
            "reference internal image-reference"
        } else {
            "reference internal"
        };
        tr.starttag(node, "a", "", Atts::new().class(class).attr("href", href));
    }

    match class {
        MimeClass::Video => {
            let mut video = node.shallow_copy();
            let classes = &mut video.attrs.classes;
            if let Some(controls) = classes.iter().position(|class| class == "controls") {
                classes.remove(controls);
                atts = atts.attr("controls", "controls");
            }
            let atts = atts.attr("title", alt).attr("src", &*uri);
            tr.starttag(&video, "video", suffix, atts);
            // The pinned docutils 0.22.4 encodes neither the URI nor the
            // text, 0.23.1 the text only (GHSA-v94f-35v7-v735).
            let (uri, alt) = (encode(&uri), encode(alt));
            tr.body.push_str(&format!(
                "<a href=\"{uri}\">{alt}</a>{suffix}</video>{suffix}"
            ));
        }
        MimeClass::Flash => {
            let atts = atts.attr("type", "application/x-shockwave-flash");
            tr.starttag(node, "object", "", atts.attr("data", &*uri));
            // The text is encoded as a video's is.
            tr.body
                .push_str(&format!("{}</object>{suffix}", encode(alt)));
        }
        MimeClass::Svg | MimeClass::Other => {
            let atts = atts.attr("alt", alt).attr("src", &*uri);
            tr.emptytag(node, "img", suffix, atts);
        }
    }
    if block {
        // The parent of a linked image is its new `reference`.
        report_messages(tr, parent.filter(|_| link.is_none()));
    }
    if link.is_some() {
        tr.body.push_str("</a>");
        tr.body.push_str(suffix);
        tr.in_mailto = false;
    }
    Ok(Close::None)
}

/// The size attributes of the element of `node`, whose image is `file` below
/// the source directory and `uri` on the page.
fn size_of(
    tr: &mut Translator<'_>,
    node: &Node,
    file: &str,
    uri: &str,
    video: bool,
) -> Result<SizeAtts, SphinxCrash> {
    let width = attrs::text(node, "width");
    let height = attrs::text(node, "height");
    let scale = match node.get("scale") {
        Some(AttrValue::Int(scale)) => Some(int_of(*scale)),
        Some(AttrValue::Str(scale)) => PyInt::parse(scale),
        _ => None,
    };
    let mut measured = Measured::NoSize;
    if scale.is_some() && (width.is_none() || height.is_none()) {
        measured = measure_file(&tr.cx.srcdir.join(file));
        match measured {
            Measured::Size(..) => {}
            Measured::NoSize => image_message(tr, node, ImageMessage::ScaleIgnored),
            Measured::Unported(family) => tr.media.notices.push(format!(
                "image '{file}': sphinx-ultra does not read the size of a {} file, so :scale: \
                 scales only a :width: or :height: the directive gives",
                family.label()
            )),
        }
    }
    let input = SizeInput {
        width,
        height,
        scale: scale.as_ref(),
        measured: match &measured {
            Measured::Size(width, height) => Some((width, height)),
            Measured::NoSize | Measured::Unported(_) => None,
        },
    };
    let mut unmeasured = || {
        // Sphinx has the size of an unported file.
        if measured == Measured::NoSize {
            image_message(tr, node, ImageMessage::CannotScale { uri, video });
        }
    };
    image_size(&input, &mut unmeasured)
        .map_err(|SizeCrash { exception, message }| tr.crash(exception, message))
}

/// Logs the record of `message` and queues its system message.
fn image_message(tr: &mut Translator<'_>, node: &Node, message: ImageMessage<'_>) {
    messages::image_message(tr, node, &message);
}

/// docutils' `report_messages(node)` (`B:620-625`) for a node with this
/// parent.
fn report_messages(tr: &mut Translator<'_>, parent: Option<&Node>) {
    messages::report_messages(tr, parent.map(|parent| parent.kind));
}

/// `SX:764-768`, `H5:204-215`. docutils closes a `figcaption` after any
/// second child, also after one that opened none.
pub(crate) fn visit_figure<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let align = attrs::text(node, "align").unwrap_or("default");
    let class = format!("align-{align}");
    let mut atts = Atts::new().class(&class);
    if let Some(width) = attrs::text(node, "width") {
        atts = atts.attr("style", format!("width: {width}"));
    }
    tr.starttag(node, "figure", "\n", atts);
    Ok(Close::Tag(if node.children.len() > 1 {
        "</figcaption>\n</figure>\n"
    } else {
        "</figure>\n"
    }))
}

/// `SX:632-655`, `H5:154-161`. The `figcaption` of a figure stays open for
/// the legend.
pub(crate) fn visit_caption<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let parent = tr.parent();
    let of_code = parent
        .is_some_and(|parent| parent.kind == "container" && attrs::flag(parent, "literal_block"));
    let of_figure = parent.is_some_and(|parent| parent.kind == "figure");
    let (open, title, close) = if of_code {
        let open = "<div class=\"code-block-caption\">";
        (open, Some("Link to this code"), "</div>\n")
    } else if of_figure {
        tr.starttag(node, "figcaption", "\n", Atts::new());
        ("<p>", Some("Link to this image"), "</p>\n")
    } else {
        // `Link to this toctree` (`SX:654-655`) is left out: no core directive
        // reaches it, the caption of a `toctree` being a `title`.
        ("<p>", None, "</p>\n")
    };
    tr.body.push_str(open);
    numbering::add_fignumber(tr)?;
    tr.starttag(node, "span", "", Atts::new().class("caption-text"));

    let permalink = parent.zip(title);
    let permalink = permalink.map(|(parent, title)| permalink_to(tr, parent, title));
    let permalink = permalink.unwrap_or_default();
    Ok(Close::Text(format!("</span>{permalink}{close}")))
}

/// `SX:461-467`. Sphinx encodes neither the id nor the icon.
fn permalink_to(tr: &Translator<'_>, node: &Node, title: &str) -> String {
    let config = tr.cx.config;
    match node.attrs.ids.first() {
        Some(id) if config.html_permalinks => {
            let icon = &config.html_permalinks_icon;
            format!("<a class=\"headerlink\" href=\"#{id}\" title=\"{title}\">{icon}</a>")
        }
        _ => String::new(),
    }
}

/// `H5:279-287`. The depart half of the figure closes the `figcaption`.
pub(crate) fn visit_legend<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let after_caption = tr
        .previous_sibling()
        .is_some_and(|sibling| sibling.kind == "caption");
    if !after_caption {
        tr.body.push_str("<figcaption>\n");
    }
    tr.starttag(node, "div", "\n", Atts::new().class("legend"));
    Ok(Close::Tag("</div>\n"))
}

#[cfg(test)]
mod tests {
    use super::super::golden::{mismatches, translate_project, translated, Translated};
    use super::*;
    use crate::diagnostics::Diagnostic;
    use crate::doctree::{AttrValue, Span};
    use crate::html::imagesize::Family;

    /// The start of a PNG file of this size: its signature and its header
    /// chunk, without a checksum.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    fn rendered(records: &[Diagnostic]) -> Vec<String> {
        records.iter().map(|record| record.render(true)).collect()
    }

    #[test]
    fn builder_images_keep_insertion_order() {
        let mut images = BuilderImages::default();
        assert!(images.is_empty());
        images.insert("z.png", "z.png");
        images.insert("a/p.png", "p.png");
        images.insert("z.png", "z.png");
        let files: Vec<_> = images.iter().collect();
        assert_eq!(files, [("z.png", "z.png"), ("a/p.png", "p.png")]);
        assert_eq!(images.get("a/p.png"), Some("p.png"));
        assert_eq!(images.get("p.png"), None);
        assert!(!images.is_empty());
    }

    // oracle: `S5b/plan5b2/probes/p07_e2e.out`, E1.
    #[test]
    fn the_image_pass_records_patterns_without_a_usable_file() {
        let x: &[u8] = b"x";
        let translated = translate_project(
            "T\n=\n\n.. image:: only.*\n\n.. image:: nothing.*\n\n.. figure:: multi.*\n\n   Caption.\n\n.. image:: both.*\n\nB |sub| C\n\n.. |sub| image:: only.*\n",
            "",
            &[
                ("only.pdf", x),
                ("multi.pdf", x),
                ("multi.xyz", x),
                ("both.pdf", x),
                ("both.png", x),
            ],
        )
        .unwrap();
        assert_eq!(
            rendered(&translated.records),
            [
                "<SRCDIR>/index.rst:4: WARNING: a suitable image for html builder not found: ['application/pdf'] (only.*)",
                "<SRCDIR>/index.rst:6: WARNING: a suitable image for html builder not found: nothing.*",
                "<SRCDIR>/index.rst:8: WARNING: a suitable image for html builder not found: ['application/pdf', 'image/x-xyz'] (multi.*)",
                "<SRCDIR>/index.rst:16: WARNING: a suitable image for html builder not found: ['application/pdf'] (only.*)",
                "<SRCDIR>/index.rst:16: WARNING: a suitable image for html builder not found: ['application/pdf'] (only.*)",
            ]
        );
        let body = translated.output.body;
        for part in [
            "<img alt=\"only.*\" src=\"only.*\" />\n<img alt=\"nothing.*\" src=\"nothing.*\" />\n",
            "<img alt=\"_images/both.png\" src=\"_images/both.png\" />\n",
            "<p>B <img alt=\"sub\" src=\"only.*\" /> C</p>\n",
        ] {
            assert!(body.contains(part), "{part}\n{body}");
        }
    }

    /// An image of a csv-table cell is on its line of the cell.
    //
    // oracle (Sphinx 9.1.0): the stream of the same document.
    #[test]
    fn the_image_pass_locates_an_image_in_a_csv_cell_by_the_line_of_the_cell() {
        let rst = "T\n=\n\n.. csv-table:: Cap\n\n   \"f\", \"x\n\n   .. image:: only.*\"\n";
        let translated = translate_project(rst, "", &[("only.pdf", b"x")]).unwrap();
        assert_eq!(
            rendered(&translated.records),
            ["<SRCDIR>/index.rst:3: WARNING: a suitable image for html builder not found: ['application/pdf'] (only.*)"]
        );
    }

    // oracle: `S5b/t25a/cx-verbose.out`, "types out of order": the candidates
    // are in the order of the file names.
    #[test]
    fn the_image_pass_sorts_the_types_it_names() {
        let files: [(&str, &[u8]); 2] = [("m.a", b"x"), ("m.pdf", b"x")];
        let translated = translate_project(".. image:: m.*\n", "", &files).unwrap();
        assert_eq!(
            rendered(&translated.records),
            ["<SRCDIR>/index.rst:1: WARNING: a suitable image for html builder not found: ['application/pdf', 'image/x-a'] (m.*)"]
        );
    }

    fn image(uri: &str, candidates: &str, options: &[(&'static str, AttrValue)]) -> Node {
        let mut node = Node::elem(node_kinds::IMAGE, Span::ZERO);
        node.set("uri", AttrValue::Str(uri.to_string()));
        node.set("candidates", AttrValue::Str(candidates.to_string()));
        for (name, value) in options {
            node.set(name, value.clone());
        }
        node
    }

    // oracle: `S5b/plan5b2/probes/p07_copy.out` and `p07_visit.out`.
    #[test]
    fn the_image_pass_plans_links_and_candidates() {
        let text = |value: &str| AttrValue::Str(value.to_string());
        let chart = image(
            "img/chart.*",
            "{'image/png': 'img/chart.png', 'image/svg+xml': 'img/chart.svg'}",
            &[("width", text("64"))],
        );
        let remote = image(
            "https://example.org/r.png",
            "{'?': 'https://example.org/r.png'}",
            &[("scale", AttrValue::Int(50))],
        );
        let known_x = || image("x.png", "{'*': 'x.png'}", &[("height", text("3em"))]);
        let mut target = Node::elem(node_kinds::REFERENCE, Span::ZERO);
        target.children.push(known_x());
        let mut unlinked = known_x();
        unlinked.attrs.classes.push("no-scaled-link".to_string());

        let mut root = Node::elem(node_kinds::DOCUMENT, Span::ZERO);
        root.children = vec![chart, remote, target, unlinked];
        let doctree = Doctree {
            root,
            sources: vec!["index.rst".to_string()],
        };
        let mut known = FilenameUniqDict::default();
        for file in ["img/chart.png", "img/chart.svg", "x.png"] {
            known.add_file("sub/deep", file);
        }

        for scaled_link in [true, false] {
            let mut copied = BuilderImages::default();
            let mut sink = DiagnosticSink::default();
            let plans = post_process_images(
                &doctree,
                Path::new("src"),
                &known,
                &mut copied,
                "../_images",
                scaled_link,
                &mut sink,
            );
            assert_eq!(sink.into_ordered(), []);
            let files: Vec<_> = copied.iter().collect();
            assert_eq!(
                files,
                [("img/chart.svg", "chart.svg"), ("x.png", "x.png")],
                "neither chart.png nor the remote image"
            );
            let images = PageImages::new(&copied, plans);
            let children = &doctree.root.children;
            for (node, uri, link) in [
                (&children[0], "img/chart.svg", Some("../_images/chart.svg")),
                (
                    &children[1],
                    "https://example.org/r.png",
                    Some("https://example.org/r.png"),
                ),
                (&children[2].children[0], "x.png", None),
                (&children[3], "x.png", None),
            ] {
                let plan = ImagePlan {
                    uri: uri.to_string(),
                    link: link.filter(|_| scaled_link).map(str::to_string),
                };
                assert_eq!(images.plan(node), Some(&plan), "{uri}");
            }
            assert_eq!(images.plan(&children[2]), None, "no image");
        }
    }

    const CASES: [&str; 37] = [
        "core/docutils_snippets/docutils-0425",
        "core/docutils_snippets/docutils-0426",
        "core/docutils_snippets/docutils-0427",
        "core/docutils_snippets/docutils-0428",
        "core/docutils_snippets/docutils-0434",
        "core/docutils_snippets/docutils-0435",
        "core/docutils_snippets/docutils-0437",
        "core/docutils_snippets/docutils-0438",
        "core/docutils_snippets/docutils-0442",
        "core/docutils_snippets/docutils-0443",
        "core/docutils_snippets/docutils-0446",
        "core/docutils_snippets/docutils-0448",
        "core/docutils_snippets/docutils-0451",
        "core/docutils_snippets/docutils-0489",
        "core/docutils_snippets/docutils-0490",
        "core/docutils_snippets/docutils-0491",
        "core/docutils_snippets/docutils-0492",
        "core/docutils_snippets/docutils-0493",
        "core/docutils_snippets/docutils-0494",
        "core/docutils_snippets/docutils-0496",
        "core/docutils_snippets/docutils-0497",
        "core/docutils_snippets/docutils-0498",
        "core/docutils_snippets/docutils-0499",
        "core/docutils_snippets/docutils-0501",
        "core/docutils_snippets/docutils-0502",
        "core/docutils_snippets/docutils-0685",
        "core/docutils_snippets/docutils-0707",
        "core/docutils_snippets/docutils-0708",
        "core/docutils_snippets/docutils-0716",
        "core/docutils_snippets/docutils-0788",
        "core/docutils_snippets/docutils-0789",
        "core/docutils_snippets/docutils-0790",
        "core/sphinx_read_snippets/sphinx_read-0493",
        "core/sphinx_read_snippets/sphinx_read-0762",
        "core/sphinx_read_snippets/sphinx_read-0763",
        "core/sphinx_read_snippets/sphinx_read-0764",
        "core/sphinx_read_snippets/sphinx_read-0765",
    ];

    #[test]
    fn image_cases() {
        let mismatches = mismatches(&CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));

        let body = |case: &str| translated(&format!("core/{case}"), "index").output.body;
        assert_eq!(
            body("docutils_snippets/docutils-0428"),
            "<a class=\"reference internal image-reference\" href=\"picture.png\"><img alt=\"alt text\" class=\"align-left\" src=\"picture.png\" style=\"width: 100px; height: 50px;\" />\n</a>\n"
        );
        assert_eq!(
            body("docutils_snippets/docutils-0491"),
            "<figure class=\"align-default\">\n<img alt=\"pic.png\" src=\"pic.png\" />\n<figcaption>\n<div class=\"legend\">\n<p>Legend after empty comment.</p>\n</div>\n</figcaption>\n</figure>\n"
        );
        for (case, part) in [
            (
                "docutils_snippets/docutils-0448",
                "<img alt=\"x.png\" src=\"x.png\" style=\"width: 1e+20px;\" />\n</a>\n",
            ),
            (
                "docutils_snippets/docutils-0435",
                "<img alt=\"pic.png\" src=\"pic.png\" width=\"120\" />\n</a>\n",
            ),
            (
                "docutils_snippets/docutils-0493",
                "<figure class=\"myfigclass align-right\" id=\"id1\" style=\"width: 300px\">\n",
            ),
            (
                "sphinx_read_snippets/sphinx_read-0762",
                "<figcaption class=\"cap\">\n<p><span class=\"cap caption-text\">The caption.</span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this image\">¶</a></p>\n",
            ),
            (
                "sphinx_read_snippets/sphinx_read-0765",
                "<figcaption id=\"t1\">\n<p><span class=\"caption-text\" id=\"t1\">",
            ),
        ] {
            let body = body(case);
            assert!(body.contains(part), "{case}: {part}\n{body}");
        }
    }

    /// The translation of a project with these files, `pic.png` of 40 by 20
    /// pixels among them.
    fn with_files(rst: &str, conf: &str) -> Translated {
        let pic = png(40, 20);
        let files: [(&str, &[u8]); 5] = [
            ("pic.png", &pic),
            ("pïc.png", &pic),
            ("movie.mp4", b"x"),
            ("clip.webm", b"x"),
            ("flash.swf", b"x"),
        ];
        translate_project(rst, conf, &files).unwrap()
    }

    const LINKED: &str = "<a class=\"reference internal image-reference\" href=\"_images/pic.png\"><img alt=\"_images/pic.png\"";

    // oracle: `S5b/plan5b2/probes/p07_visit.out`; the image in a title,
    // `p07_copy.out`; the captions, the two classes and the mailto URI,
    // `S5b/t25a/cx-verbose.out`. The alt text inside `video` and `object` is
    // encoded, as docutils 0.23.1 writes it, and so is the URI of the link
    // inside `video`, which no docutils encodes: the probes, of 0.22.4, have
    // both as they stand.
    #[rustfmt::skip]
    const ROWS: &[(&str, &str, &str, &str)] = &[
        ("width and scale", "",
         ".. image:: pic.png\n   :width: 25\n   :scale: 50%\n",
         "{LINKED} height=\"10\" src=\"_images/pic.png\" width=\"12\" />\n</a>\n"),
        ("a width with a unit and scale", "",
         ".. image:: pic.png\n   :width: 2.5em\n   :scale: 33%\n",
         "{LINKED} height=\"7\" src=\"_images/pic.png\" style=\"width: 0.825em;\" />\n</a>\n"),
        ("scale", "",
         ".. image:: pic.png\n   :scale: 50\n",
         "{LINKED} height=\"10\" src=\"_images/pic.png\" width=\"20\" />\n</a>\n"),
        ("scale without links", "html_scaled_image_link = False\n",
         ".. image:: pic.png\n   :scale: 50\n",
         "<img alt=\"_images/pic.png\" height=\"10\" src=\"_images/pic.png\" width=\"20\" />\n"),
        ("no-scaled-link", "",
         ".. image:: pic.png\n   :width: 10\n   :class: no-scaled-link\n",
         "<img alt=\"_images/pic.png\" class=\"no-scaled-link\" src=\"_images/pic.png\" width=\"10\" />\n"),
        ("ids", "",
         ".. image:: pic.png\n   :name: my pic\n   :width: 10\n   :class: big\n",
         "<a class=\"big reference internal image-reference\" href=\"_images/pic.png\" id=\"my-pic\"><img alt=\"_images/pic.png\" class=\"big\" id=\"my-pic\" src=\"_images/pic.png\" width=\"10\" />\n</a>\n"),
        ("quoting", "",
         ".. image:: pïc.png\n   :scale: 50\n",
         "<a class=\"reference internal image-reference\" href=\"_images/pïc.png\"><img alt=\"_images/p%C3%AFc.png\" height=\"10\" src=\"_images/p%C3%AFc.png\" width=\"20\" />\n</a>\n"),
        ("inline", "",
         "Inline |s| end.\n\n.. |s| image:: pic.png\n   :height: 5\n   :class: inl\n",
         "<p>Inline <a class=\"inl reference internal\" href=\"_images/pic.png\"><img alt=\"s\" class=\"inl\" height=\"5\" src=\"_images/pic.png\" /></a> end.</p>\n"),
        ("video", "",
         ".. image:: movie.mp4\n",
         "<video src=\"_images/movie.mp4\" title=\"_images/movie.mp4\">\n<a href=\"_images/movie.mp4\">_images/movie.mp4</a>\n</video>\n"),
        ("video with options", "",
         ".. image:: movie.mp4\n   :alt: A <movie> & \"more\"\n   :class: controls wide\n   :width: 320\n   :align: center\n",
         "<a class=\"controls wide reference internal image-reference\" href=\"_images/movie.mp4\"><video class=\"align-center wide\" controls=\"controls\" src=\"_images/movie.mp4\" title=\"A &lt;movie&gt; &amp; &quot;more&quot;\" width=\"320\">\n<a href=\"_images/movie.mp4\">A &lt;movie&gt; &amp; &quot;more&quot;</a>\n</video>\n</a>\n"),
        ("lazy video", "",
         ".. image:: clip.webm\n   :loading: lazy\n",
         "<video loading=\"lazy\" src=\"_images/clip.webm\" title=\"_images/clip.webm\">\n<a href=\"_images/clip.webm\">_images/clip.webm</a>\n</video>\n"),
        ("Flash", "",
         ".. image:: flash.swf\n   :alt: Flash <alt>\n   :height: 10\n",
         "<a class=\"reference internal image-reference\" href=\"_images/flash.swf\"><object data=\"_images/flash.swf\" height=\"10\" type=\"application/x-shockwave-flash\">Flash &lt;alt&gt;</object>\n</a>\n"),
        ("inline video and Flash", "",
         "Inline |v| video and |f| flash.\n\n.. |v| image:: movie.mp4\n.. |f| image:: flash.swf\n",
         "<p>Inline <video src=\"_images/movie.mp4\" title=\"v\"><a href=\"_images/movie.mp4\">v</a></video> video and <object data=\"_images/flash.swf\" type=\"application/x-shockwave-flash\">f</object> flash.</p>\n"),
        ("data URI", "",
         ".. image:: data:video/mp4;base64,AAAA\n",
         "<video src=\"data:video/mp4;base64,AAAA\" title=\"data:video/mp4;base64,AAAA\">\n<a href=\"data:video/mp4;base64,AAAA\">data:video/mp4;base64,AAAA</a>\n</video>\n"),
        ("video with markup in the URI", "",
         ".. image:: https://example.org/a\"><b>&c.mp4\n   :alt: V\n",
         "<video src=\"https://example.org/a&quot;&gt;&lt;b&gt;&amp;c.mp4\" title=\"V\">\n<a href=\"https://example.org/a&quot;&gt;&lt;b&gt;&amp;c.mp4\">V</a>\n</video>\n"),
        ("query", "",
         ".. image:: https://example.org/a.mp4?x=1\n",
         "<img alt=\"https://example.org/a.mp4?x=1\" src=\"https://example.org/a.mp4?x=1\" />\n"),
        ("captions", "",
         ".. code-block:: none\n   :caption: Cap *x*\n   :name: cb\n\n   a\n\n.. figure:: pic.png\n\n   C\n",
         "<div class=\"literal-block-wrapper docutils container\" id=\"cb\">\n<div class=\"code-block-caption\"><span class=\"caption-text\">Cap <em>x</em></span><a class=\"headerlink\" href=\"#cb\" title=\"Link to this code\">¶</a></div>\n<div class=\"highlight-none notranslate\"><div class=\"highlight\"><pre><span></span>a\n</pre></div>\n</div>\n</div>\n<figure class=\"align-default\" id=\"id1\">\n<img alt=\"_images/pic.png\" src=\"_images/pic.png\" />\n<figcaption>\n<p><span class=\"caption-text\">C</span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this image\">¶</a></p>\n</figcaption>\n</figure>\n"),
        ("captions without permalinks", "html_permalinks = False\n",
         ".. code-block:: none\n   :caption: Cap *x*\n   :name: cb\n\n   a\n\n.. figure:: pic.png\n\n   C\n",
         "<div class=\"literal-block-wrapper docutils container\" id=\"cb\">\n<div class=\"code-block-caption\"><span class=\"caption-text\">Cap <em>x</em></span></div>\n<div class=\"highlight-none notranslate\"><div class=\"highlight\"><pre><span></span>a\n</pre></div>\n</div>\n</div>\n<figure class=\"align-default\" id=\"id1\">\n<img alt=\"_images/pic.png\" src=\"_images/pic.png\" />\n<figcaption>\n<p><span class=\"caption-text\">C</span></p>\n</figcaption>\n</figure>\n"),
        ("two classes controls", "",
         ".. image:: movie.mp4\n   :class: controls controls x language-fr\n   :width: 3\n",
         "<a class=\"controls x reference internal image-reference\" href=\"_images/movie.mp4\" lang=\"fr\"><video class=\"controls x\" controls=\"controls\" lang=\"fr\" src=\"_images/movie.mp4\" title=\"_images/movie.mp4\" width=\"3\">\n<a href=\"_images/movie.mp4\">_images/movie.mp4</a>\n</video>\n</a>\n"),
        ("the link of a mailto URI", "",
         ".. image:: mailto://a.b@c.org/x.png\n   :width: 5\n\nafter a.b\n",
         "<a class=\"reference internal image-reference\" href=\"mailto://a&#46;b&#37;&#52;&#48;c&#46;org/x&#46;png\"><img alt=\"mailto://a&#46;b&#64;c&#46;org/x&#46;png\" src=\"mailto://a&#46;b&#64;c&#46;org/x&#46;png\" width=\"5\" />\n</a>\n<p>after a.b</p>\n"),
        ("figure", "",
         ".. figure:: pic.png\n   :figwidth: 50%\n   :figclass: myfig\n   :align: right\n   :name: fig-named\n\n   Caption *here*.\n\n   Legend paragraph.\n",
         "<figure class=\"myfig align-right\" id=\"fig-named\" style=\"width: 50%\">\n<img alt=\"_images/pic.png\" src=\"_images/pic.png\" />\n<figcaption>\n<p><span class=\"caption-text\">Caption <em>here</em>.</span><a class=\"headerlink\" href=\"#fig-named\" title=\"Link to this image\">¶</a></p>\n<div class=\"legend\">\n<p>Legend paragraph.</p>\n</div>\n</figcaption>\n</figure>\n"),
    ];

    #[test]
    fn image_rows() {
        for (row, conf, rst, expected) in ROWS {
            let translated = with_files(rst, conf);
            let expected = expected.replace("{LINKED}", LINKED);
            assert_eq!(translated.output.body, expected, "{row}");
            assert_eq!(translated.records, [], "{row}");
            assert_eq!(translated.notices, [""; 0], "{row}");
        }

        let translated = with_files(
            "T |t|\n=====\n\n.. |t| image:: pic.png\n   :height: 1\n",
            "",
        );
        let body = translated.output.body;
        let start = "<section id=\"t-t\">\n<h1>T <a class=\"reference internal\" href=\"_images/pic.png\"><img alt=\"t\" height=\"1\" src=\"_images/pic.png\" /></a><a class=\"headerlink\"";
        assert!(body.starts_with(start), "{body}");
    }

    /// An image file of each family Sphinx measures and the port does not:
    /// the size options of the directive are scaled, and a NOTICE tells the
    /// rest.
    #[test]
    fn a_file_of_an_unported_family_is_a_notice() {
        let families: [(Family, &str, &[u8]); 6] = [
            (
                Family::Jpeg2000,
                "JPEG 2000",
                b"\0\0\0\x0cjP  \r\n\x87\n\0\0\0\0",
            ),
            (
                Family::IsoBmff,
                "HEIF or AVIF",
                b"\0\0\0\x18ftypavif\0\0\0\0mif1avif",
            ),
            (Family::Tiff, "TIFF", b"II*\0\x08\0\0\0\0\0"),
            (Family::Netpbm, "Netpbm", b"P6\n1 1\n255\n"),
            (Family::WebP, "WebP", b"RIFF\0\0\0\0WEBPVP8 "),
            (Family::Bmp, "BMP", b"BM\0\0\0\0\0\0\0\0\0\0\0\0"),
        ];
        for (family, label, bytes) in families {
            assert_eq!(family.label(), label);
            let files = [("sub/pic", bytes)];
            let notice = format!("image 'sub/pic': sphinx-ultra does not read the size of a {label} file, so :scale: scales only a :width: or :height: the directive gives");
            for (option, size) in [("", ""), ("   :width: 10\n", " width=\"5\"")] {
                let rst = format!(".. image:: sub/pic\n   :scale: 50\n{option}");
                let translated = translate_project(&rst, "", &files).unwrap();
                let body = format!("<a class=\"reference internal image-reference\" href=\"_images/pic\"><img alt=\"_images/pic\" src=\"_images/pic\"{size} />\n</a>\n");
                assert_eq!(translated.output.body, body, "{label}");
                assert_eq!(translated.notices, [notice.as_str()]);
                assert_eq!(translated.records, [], "{label}");
            }
            // Nothing is read from the file.
            let rst = ".. image:: sub/pic\n   :scale: 50\n   :width: 10\n   :height: 10\n";
            let translated = translate_project(rst, "", &files).unwrap();
            assert_eq!(translated.notices, [""; 0]);
        }
    }

    // oracle: `S5b/plan5b2/probes/p07_crash.out`.
    #[test]
    fn an_image_measure_python_cannot_scale_is_its_crash() {
        let pic = png(40, 20);
        let files: [(&str, &[u8]); 1] = [("pic.png", &pic)];
        let huge = format!(
            ".. image:: pic.png\n   :scale: 1{}\n   :width: 10\n   :height: 10\n",
            "0".repeat(400)
        );
        for (rst, exception, message) in [
            (
                ".. image:: pic.png\n   :width: 0.00001em\n",
                "ValueError",
                "\"1e-05em\" is no valid measure.",
            ),
            (
                huge.as_str(),
                "OverflowError",
                "integer division result too large for a float",
            ),
        ] {
            let crash = translate_project(rst, "", &files).unwrap_err();
            assert_eq!(crash.exception, exception);
            assert_eq!(crash.message, message);
            let location = crash.rendered_location.unwrap();
            assert!(location.ends_with("index.rst:1"), "{location}");
        }

        // No visitor reaches the definition.
        let rst = "x\n\n.. |s| image:: pic.png\n   :width: 0.00001em\n";
        let translated = translate_project(rst, "", &files).unwrap();
        assert_eq!(translated.output.body, "<p>x</p>\n");
    }
}
