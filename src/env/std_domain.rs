//! The `std` domain: cross-reference labels, glossary terms, program
//! options and generic objects — Sphinx's `StandardDomain`
//! (`domains/std/__init__.py`).
//!
//! This module owns the *collection* half (Sphinx's `process_doc`,
//! `note_object`, `_note_term`, `add_program_option`); the *resolution*
//! half lives in [`crate::env::resolve`].
//!
//! See `docs/plans/2026-08-31-m2-wave4-research-spec-sphinx-env-toctree-domains.md`
//! §4 for the attribute-by-attribute mapping this port is drawn from.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::diagnostics::Location;
use crate::doctree::{kinds, AttrValue, Doctree, Node};
use crate::env::numbers::{clean_astext, std_numfig_title};
use crate::env::BuildEnvironment;
use crate::error::{BuildWarning, WarningType};
use crate::rst::RegistryExport;
use crate::transforms::state::NameTable;

/// The std object type of a `productionlist`'s named production
/// (`note_object('token', ...)`, `SP/sphinx/domains/std/__init__.py:692`):
/// the block parser registers it, and a duplicate of it is located as its
/// directive's source spells it.
pub(crate) const TOKEN_OBJTYPE: &str = "token";

/// Standard-domain (`std`) registries: cross-reference labels, generic
/// objects (`:option:`, `:envvar:`, ...), program options, and glossary
/// terms. Field shapes mirror Sphinx's `StandardDomain.data` exactly
/// (`domains/std/__init__.py:768-781`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StdDomainData {
    /// labelname -> (docname, labelid, sectionname).
    pub labels: BTreeMap<String, (String, String, String)>,
    /// labelname -> (docname, labelid).
    pub anonlabels: BTreeMap<String, (String, String)>,
    /// (objtype, name) -> (docname, labelid).
    pub objects: BTreeMap<(String, String), (String, String)>,
    /// (program, optname) -> (docname, labelid).
    pub progoptions: BTreeMap<(Option<String>, String), (String, String)>,
    /// lowercased term -> (docname, labelid).
    pub terms: BTreeMap<String, (String, String)>,
}

/// The three virtual pages Sphinx's `initial_data` preseeds
/// (`domains/std/__init__.py:768-781`), plus `py-modindex`, which the
/// *python* domain adds on top through `Domain.setup`
/// (`domains/__init__.py:136-142`: every domain index gets a hyperlink
/// target named `{domain}-{index}`). All four are part of the oracle
/// contract — a `:ref:` to any of them resolves in an otherwise empty
/// project.
const PRESEEDED_LABELS: &[(&str, &str, &str)] = &[
    ("genindex", "genindex", "Index"),
    ("modindex", "py-modindex", "Module Index"),
    ("py-modindex", "py-modindex", "Python Module Index"),
    ("search", "search", "Search Page"),
];

/// The preseeded labels as the `std:label` inventory records a builder
/// with no environment behind it (the direct `HTMLBuilder`) writes for
/// them — the same four `StdDomainData::default` seeds.
pub(crate) fn preseeded_label_objects() -> Vec<crate::inventory::InvObject> {
    PRESEEDED_LABELS
        .iter()
        .map(|(name, docname, title)| crate::inventory::InvObject {
            name: (*name).to_string(),
            objtype: "label".to_string(),
            priority: -1,
            docname: (*docname).to_string(),
            anchor: String::new(),
            dispname: (*title).to_string(),
        })
        .collect()
}

impl Default for StdDomainData {
    fn default() -> Self {
        let mut labels = BTreeMap::new();
        let mut anonlabels = BTreeMap::new();
        for (name, docname, title) in PRESEEDED_LABELS {
            labels.insert(
                (*name).to_string(),
                ((*docname).to_string(), String::new(), (*title).to_string()),
            );
            anonlabels.insert((*name).to_string(), ((*docname).to_string(), String::new()));
        }
        Self {
            labels,
            anonlabels,
            objects: BTreeMap::new(),
            progoptions: BTreeMap::new(),
            terms: BTreeMap::new(),
        }
    }
}

impl StdDomainData {
    /// `StandardDomain.note_object` (`:848-864`). Returns the docname of a
    /// previous description of the same object, which the caller reports as
    /// warning [ENV §8 #2] — note Sphinx names the *docname* here, not
    /// `doc2path`, and offers no `:no-index:` hint (unlike the py domain).
    pub fn note_object(
        &mut self,
        objtype: &str,
        name: &str,
        docname: &str,
        labelid: &str,
    ) -> Option<String> {
        let key = (objtype.to_string(), name.to_string());
        let previous = self.objects.get(&key).map(|(doc, _)| doc.clone());
        self.objects
            .insert(key, (docname.to_string(), labelid.to_string()));
        previous
    }

    /// `StandardDomain._note_term` (`:871-878`): a glossary term is an
    /// object *and* a lowercased entry in `terms`, which is what makes
    /// `:term:` resolution case-insensitive.
    pub fn note_term(&mut self, term: &str, docname: &str, labelid: &str) -> Option<String> {
        let previous = self.note_object("term", term, docname, labelid);
        self.terms.insert(
            term.to_lowercase(),
            (docname.to_string(), labelid.to_string()),
        );
        previous
    }

    /// `StandardDomain.add_program_option` (`:995-1000`) — **first entry
    /// wins**, unlike every other registry here.
    pub fn add_program_option(
        &mut self,
        program: Option<&str>,
        name: &str,
        docname: &str,
        labelid: &str,
    ) {
        self.progoptions
            .entry((program.map(str::to_string), name.to_string()))
            .or_insert_with(|| (docname.to_string(), labelid.to_string()));
    }
}

/// One document's read, as [`process_doc`] consumes it.
pub struct DocumentSource<'a> {
    pub docname: &'a str,
    /// The doctree as `SphinxDomains` (850-040) sees it, after stage R.
    pub doctree: &'a Doctree,
    /// The registrations the parse recorded ([`RegistryExport`]).
    pub registry: &'a RegistryExport,
    /// docutils `document.nameids` and `nametypes`, in the order the names
    /// were first bound ([`NameTable`]).
    pub names: &'a NameTable,
    pub path: &'a Path,
    /// The project's source directory (`env.srcdir`), against which a
    /// warning about a node names the node's source.
    pub source_dir: &'a Path,
    /// Where Sphinx's `get_node_location` locates the node each of these
    /// ids names, by id: the nodes a `duplicate label` warning is about,
    /// located through the location model while the document is held as
    /// the transforms' arena ([`crate::transforms`]). A label whose node
    /// it does not hold is located at the node's span.
    pub label_locations: &'a HashMap<String, Location>,
    /// The subtrees the parse dropped whose nodes docutils' `document.ids`
    /// still holds (`DocumentState::dropped`): the label pass finds an
    /// explicit target's node there when the tree has none.
    pub dropped: &'a [Node],
}

/// The path a warning about a node of source-table entry `source` names
/// (`location=node`, `get_node_location`): the table's path made absolute
/// against the source directory ([`crate::rst::node_source_path`]), so an
/// included file's node names `<srcdir>/part.rst`; the document's own
/// path for an id the table doesn't know.
pub(crate) fn source_path_of(doc: &DocumentSource<'_>, source: u16) -> PathBuf {
    doc.doctree
        .sources
        .get(source as usize)
        .map(|path| PathBuf::from(crate::rst::node_source_path(path, doc.source_dir)))
        .unwrap_or_else(|| doc.path.to_path_buf())
}

/// The path a `source:line` location string names, which Sphinx prints as
/// it is (`SphinxDirective.get_location()`): source-table entry `source`
/// as the input spells its lines, which is how the reporter's records name
/// it too ([`crate::transforms::reporter::render_records`]), so an
/// included file stays `part.rst`; the document's own path for an id the
/// table doesn't know.
fn source_spelling_of(doc: &DocumentSource<'_>, source: u16) -> PathBuf {
    doc.doctree
        .sources
        .get(source as usize)
        .map(PathBuf::from)
        .unwrap_or_else(|| doc.path.to_path_buf())
}

/// What [`process_doc`] warns about, in the two places Sphinx warns.
#[derive(Debug, Default)]
pub struct DomainWarnings {
    /// The duplicates the parse-time registrations find (`duplicate %s
    /// description`, `duplicate object description`), each with the seq the
    /// parse drew when it registered: Sphinx warns while it parses, so
    /// these are parse records, ordered among the parse's by that seq.
    pub parse_time: Vec<(u32, BuildWarning)>,
    /// `process_doc`'s own `duplicate label` warnings, in the order it
    /// raised them, each with the location [`DocumentSource::label_locations`]
    /// holds for its node.
    pub labels: Vec<(BuildWarning, Option<Location>)>,
}

/// `StandardDomain.process_doc` (`domains/std/__init__.py:937-993`) plus the
/// registrations Sphinx performs from directives at parse time, which the
/// parse layer has no domain callbacks to run and records instead
/// ([`RegistryExport`]): glossary terms (`make_glossary_term` ->
/// `_note_term`), the `option`/`envvar`/`confval` descriptions
/// (`ObjectDescription.add_target_and_index`; see
/// [`RegistryExport::program_options`] for why the doctree cannot carry
/// them) and the **py domain's** ([`crate::env::py_domain::collect_registrations`]).
/// They replay here, against the environment the documents merge into in
/// docname order, and their duplicate warnings come back with the seqs the
/// parse drew for them ([`DomainWarnings::parse_time`]): in Sphinx they
/// interleave with the parse's own records in the order the parse made
/// them, across domains too, and precede every transform's — the label
/// pass's among them.
///
/// `doc2path` renders another document's source path for the duplicate-label
/// warning [ENV §8 #1], which names the *path*, not the docname.
pub fn process_doc(
    env: &mut BuildEnvironment,
    doc: &DocumentSource<'_>,
    doc2path: &dyn Fn(&str) -> PathBuf,
) -> DomainWarnings {
    let mut warnings = DomainWarnings::default();
    collect_parse_time(env, doc, &mut warnings.parse_time);
    collect_labels(env, doc, doc2path, &mut warnings.labels);
    warnings
}

/// The parse-time half of [`process_doc`]: the glossary terms', the object
/// descriptions' and the py domain's registrations, replayed into `env`,
/// each duplicate warning with the seq the parse drew for it. A crashed
/// read replays these alone, into a scratch environment
/// ([`crate::read::merge_document`]).
pub(crate) fn collect_parse_time(
    env: &mut BuildEnvironment,
    doc: &DocumentSource<'_>,
    warnings: &mut Vec<(u32, BuildWarning)>,
) {
    collect_glossary_terms(env, doc, warnings);
    collect_descriptions(env, doc, warnings);
    crate::env::py_domain::collect_registrations(env, doc, warnings);
}

/// The label half of `process_doc` (`:938-993`): every explicit name, in
/// `document.nametypes` order — the order the names were first bound, not
/// the tree's ([DS §7.4]) — whose id still names a node.
fn collect_labels(
    env: &mut BuildEnvironment,
    doc: &DocumentSource<'_>,
    doc2path: &dyn Fn(&str) -> PathBuf,
    warnings: &mut Vec<(BuildWarning, Option<Location>)>,
) {
    let ids = DocumentIds::of(doc.doctree).with_dropped(doc.dropped);
    for (name, entry) in doc.names.iter() {
        // `if not explicit: continue` / `if labelid is None: continue`.
        if !entry.explicit {
            continue;
        }
        let Some(labelid) = entry.id.as_deref() else {
            continue;
        };
        // Sphinx indexes `document.ids[labelid]` unconditionally, which
        // holds a node the parse dropped too. A name whose id names no node
        // in the tree or in a dropped subtree names one only the detached
        // forest held (stage R took it over and kept the root's tree): not
        // modelled, skipped rather than crashed on.
        let Some(mut node) = ids.node(labelid) else {
            continue;
        };
        let located = labelid;
        // "indirect hyperlink targets" (`:947-950`): a label on `.. _alias:
        // real_`, whose target 460 gave the real target's `refid`, labels
        // the node that id names, under that node's first *name* (Sphinx's
        // own quirk: `labelid = node['names'][0]`). Sphinx indexes both
        // blindly; a missing node or name is skipped rather than crashed on.
        let mut labelid = labelid.to_string();
        if node.kind == kinds::TARGET {
            if let Some(AttrValue::Str(refid)) = node.get("refid") {
                let Some(real) = ids.node(refid) else {
                    continue;
                };
                let Some(name) = real.attrs.names.first() else {
                    continue;
                };
                node = real;
                labelid = name.clone();
            }
        }
        // "ignore footnote labels, labels automatically generated from a
        // link and object descriptions" (`:951-958`).
        if node.kind == kinds::FOOTNOTE
            || node.get("refuri").is_some()
            || node.kind.starts_with("desc_")
        {
            continue;
        }
        if let Some((other, _, _)) = env.std.labels.get(name) {
            // `location=node`: `get_node_location(node)`, which the
            // location model gave for the node's id.
            warnings.push((
                BuildWarning::new(
                    source_path_of(doc, node.span.source),
                    Some(node.span.line as usize),
                    format!(
                        "duplicate label {name}, other instance in {}",
                        doc2path(other).display()
                    ),
                    WarningType::DuplicateLabel,
                )
                // `logger.warning(...)` with no `type=`/`subtype=`: this one
                // carries no `[type.subtype]` suffix.
                .with_category(None),
                doc.label_locations.get(located).cloned(),
            ));
        }
        env.std
            .anonlabels
            .insert(name.to_string(), (doc.docname.to_string(), labelid.clone()));

        let Some(sectname) = section_name(node) else {
            // "anonymous-only labels": an anonlabel, but nothing `:ref:`
            // can title itself from.
            continue;
        };
        env.std.labels.insert(
            name.to_string(),
            (doc.docname.to_string(), labelid, sectname),
        );
    }
}

/// The `sectname` ladder of `process_doc` (`:967-992`). `None` is Sphinx's
/// `continue` — the label stays anonymous-only.
fn section_name(node: &Node) -> Option<String> {
    if node.kind == kinds::SECTION {
        // `title = node[0]` — Sphinx indexes blindly; a section always has
        // its title first.
        return Some(clean_astext(node.children.first()?));
    }
    if node.kind == "rubric" {
        return Some(clean_astext(node));
    }
    if is_enumerable_node(node) {
        let title = numfig_title(node).unwrap_or_default();
        // "if not sectname: continue" — an uncaptioned figure/table/code
        // block is not titled by its label.
        return (!title.is_empty()).then_some(title);
    }

    let mut node = node;
    if matches!(node.kind, kinds::DEFINITION_LIST | kinds::FIELD_LIST) && !node.children.is_empty()
    {
        node = &node.children[0];
    }
    if matches!(node.kind, kinds::FIELD | kinds::DEFINITION_LIST_ITEM) {
        node = node.children.first()?;
    }
    if matches!(node.kind, kinds::TERM | kinds::FIELD_NAME) {
        return Some(clean_astext(node));
    }
    // `next(node.findall(addnodes.toctree), None)` with a caption —
    // `if toctree and toctree.get('caption')`, so a captionless toctree
    // leaves the label anonymous-only.
    let toctree = find_first(node, kinds::TOCTREE)?;
    match toctree.get("caption") {
        Some(AttrValue::Str(caption)) if !caption.is_empty() && !is_none_sentinel(caption) => {
            Some(caption.clone())
        }
        _ => None,
    }
}

/// docutils renders a `None` attribute value as the string `True`
/// (`nodes.Element.starttag`: a value of `None` prints as `name="True"`),
/// and our parse layer stores that rendering directly — `toctree[caption]`,
/// `math_block[label]`/`[number]`, `pending_xref[py:class]`/`[py:module]`
/// and `pending_xref[std:program]`. A consumer testing such an attribute for
/// Python truthiness has to treat the sentinel as absent, or a captionless
/// toctree ends up named "True" and every `:option:` written outside a
/// `.. program::` looks scoped to a program called "True".
///
/// The other attributes read across this crate are not affected: `refuri`,
/// `refid` and `refname` are presence-tested on `target` nodes, which never
/// carry the sentinel (our parser sets them only to real values), and the
/// `desc` attributes are string-valued by construction. Any *new* read of a
/// possibly-`None` attribute belongs behind this test.
///
/// The encoding cannot tell a missing value from the literal string
/// `"True"`, so `:caption: True` is read as no caption. Fixing that means
/// giving the parse layer an optional attribute value rather than the
/// rendered sentinel — a doctree-wide change, not one this module can make.
pub(crate) fn is_none_sentinel(value: &str) -> bool {
    value == "True"
}

/// `StandardDomain.is_enumerable_node` over `enumerable_nodes` (`:798-803`).
fn is_enumerable_node(node: &Node) -> bool {
    matches!(node.kind, "figure" | kinds::TABLE | "container")
}

/// `StandardDomain.get_numfig_title` (`:1366-1378`).
fn numfig_title(node: &Node) -> Option<String> {
    is_enumerable_node(node)
        .then(|| std_numfig_title(node).map(clean_astext))
        .flatten()
}

/// Glossary terms: `make_glossary_term` (`domains/std/__init__.py:375-407`)
/// calls `_note_term(termtext, node_id, location=term)` while the directive
/// runs, which the parse recorded ([`RegistryExport::glossary_terms`]); the
/// registration replays from the records, in parse order, each duplicate
/// warning located at its term ([`crate::rst::GlossaryTermRecord`]) and
/// keyed by its seq.
fn collect_glossary_terms(
    env: &mut BuildEnvironment,
    doc: &DocumentSource<'_>,
    warnings: &mut Vec<(u32, BuildWarning)>,
) {
    for record in &doc.registry.glossary_terms {
        if let Some(other) = env.std.note_term(&record.term, doc.docname, &record.id) {
            warnings.push((
                record.seq,
                duplicate_object_warning(
                    source_path_of(doc, record.source),
                    record.line as usize,
                    "term",
                    &record.term,
                    &other,
                ),
            ));
        }
    }
}

/// Object descriptions: Sphinx registers these from inside the directive
/// (`ObjectDescription.add_target_and_index` → `note_object` /
/// `add_program_option`, `domains/std/__init__.py:226-330`), against state
/// the finished doctree does not carry — see
/// [`RegistryExport::program_options`] — so the parse layer records the
/// calls and this replays them, each duplicate warning keyed by the
/// record's seq. So do a `productionlist`'s tokens
/// (`ProductionList.make_name_target`, `:677-693`).
///
/// `describe`/`object` produce no records at all: the base
/// `add_target_and_index` is a no-op, so they contribute neither an object
/// nor an id.
fn collect_descriptions(
    env: &mut BuildEnvironment,
    doc: &DocumentSource<'_>,
    warnings: &mut Vec<(u32, BuildWarning)>,
) {
    for record in &doc.registry.program_options {
        env.std.add_program_option(
            record.program.as_deref(),
            &record.name,
            doc.docname,
            &record.node_id,
        );
    }
    for record in &doc.registry.std_objects {
        if let Some(other) =
            env.std
                .note_object(&record.objtype, &record.name, doc.docname, &record.node_id)
        {
            // An object description is located at its signature node
            // (`location=signode`); a `productionlist` token, the only
            // `token` object, at its directive's `self.get_location()`
            // string (`SP/sphinx/domains/std/__init__.py:616`, `:692`).
            let path = if record.objtype == TOKEN_OBJTYPE {
                source_spelling_of(doc, record.source)
            } else {
                source_path_of(doc, record.source)
            };
            warnings.push((
                record.seq,
                duplicate_object_warning(
                    path,
                    record.line as usize,
                    &record.objtype,
                    &record.name,
                    &other,
                ),
            ));
        }
    }
}

/// Warning [ENV §8 #2]: `duplicate %s description of %s, other instance in %s`.
fn duplicate_object_warning(
    source_path: PathBuf,
    line: usize,
    objtype: &str,
    name: &str,
    other: &str,
) -> BuildWarning {
    BuildWarning::new(
        source_path,
        Some(line),
        format!("duplicate {objtype} description of {name}, other instance in {other}"),
        WarningType::DuplicateLabel,
    )
    .with_category(None)
}

/// docutils `document.ids` as `process_doc` indexes it: each id of the
/// post-read doctree, with the node that holds it. The read's transforms
/// have run, so a `.. _label:` above a section already labels the section
/// (`PropagateTargets`, 260) and a `py:module` target that opens a section
/// has given it its id (`MoveModuleTargets`, 210).
pub(crate) struct DocumentIds<'a> {
    map: HashMap<&'a str, &'a Node>,
}

impl<'a> DocumentIds<'a> {
    pub(crate) fn of(doctree: &'a Doctree) -> Self {
        fn walk<'a>(node: &'a Node, map: &mut HashMap<&'a str, &'a Node>) {
            for id in &node.attrs.ids {
                map.insert(id.as_str(), node);
            }
            for child in &node.children {
                walk(child, map);
            }
        }
        let mut map = HashMap::new();
        walk(&doctree.root, &mut map);
        Self { map }
    }

    /// The same map, with the ids of `dropped`'s nodes the tree does not
    /// hold: the subtrees the parse dropped, whose nodes docutils'
    /// `document.ids` keeps ([`DocumentSource::dropped`]).
    pub(crate) fn with_dropped(mut self, dropped: &'a [Node]) -> Self {
        fn walk<'a>(node: &'a Node, map: &mut HashMap<&'a str, &'a Node>) {
            for id in &node.attrs.ids {
                map.entry(id.as_str()).or_insert(node);
            }
            for child in &node.children {
                walk(child, map);
            }
        }
        for root in dropped {
            walk(root, &mut self.map);
        }
        self
    }

    /// The node an id names.
    pub(crate) fn node(&self, id: &str) -> Option<&'a Node> {
        self.map.get(id).copied()
    }
}

/// The first descendant of `node` with the given kind, in document order.
fn find_first<'a>(node: &'a Node, kind: &str) -> Option<&'a Node> {
    if node.kind == kind {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_first(child, kind))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::read::{read_document, ReadSettings};
    use crate::rst::ParseOptions;

    /// One document's warnings in the order the read prints them: the
    /// parse-time duplicates by the seq the parse drew for them, then the
    /// label pass's ([DS §6.4]).
    pub(crate) fn in_print_order(found: DomainWarnings) -> Vec<BuildWarning> {
        let mut parse_time = found.parse_time;
        parse_time.sort_by_key(|(seq, _)| *seq);
        parse_time
            .into_iter()
            .map(|(_, warning)| warning)
            .chain(found.labels.into_iter().map(|(warning, _)| warning))
            .collect()
    }

    /// Stage R's read of `source` ([`read_document`]): the post-read
    /// doctree `SphinxDomains` (850) sees.
    fn parse(source: &str, docname: &str) -> crate::rst::ParseOutput {
        read_document(
            source,
            &ParseOptions {
                source_path: format!("<{docname}>"),
                sphinx: true,
                docname: docname.to_string(),
                found_docs: None,
                exclude_patterns: Vec::new(),
                py: Default::default(),
                srcdir: None,
                ..Default::default()
            },
            &ReadSettings::sphinx_defaults(),
        )
        .output
    }

    /// CPython's chained labels (`.. _booleans:` / `.. _and:` / `.. _or:` /
    /// `.. _not:` before a section): `PropagateTargets` (260) moves every
    /// label's ids to the section, so each one titles it, under its own
    /// id.
    //
    // oracle (Sphinx 9.1.0): the document built as `index.rst` with the
    //   dummy builder; `env.domains.standard_domain.labels` holds
    //   `('index', name, 'Boolean operations')` for each of the four.
    #[test]
    fn chained_labels_all_title_the_section() {
        let (env, warnings) = read(&[(
            "index",
            ".. _booleans:\n.. _and:\n.. _or:\n.. _not:\n\nBoolean operations\n\
             ==================\n\nSee :ref:`and`.\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        for label in ["booleans", "and", "or", "not"] {
            assert_eq!(
                env.std.labels.get(label),
                Some(&(
                    "index".to_string(),
                    label.to_string(),
                    "Boolean operations".to_string()
                )),
                "{label}"
            );
        }
    }

    /// Fold one source into a fresh environment and return the warnings.
    fn read(sources: &[(&str, &str)]) -> (BuildEnvironment, Vec<BuildWarning>) {
        let mut env = BuildEnvironment::default();
        let mut warnings = Vec::new();
        let doc2path = |docname: &str| PathBuf::from(format!("/src/{docname}.rst"));
        for (docname, source) in sources {
            let parsed = parse(source, docname);
            let path = PathBuf::from(format!("/src/{docname}.rst"));
            let found = process_doc(
                &mut env,
                &DocumentSource {
                    docname,
                    doctree: &parsed.doctree,
                    registry: &parsed.registry,
                    names: &parsed.state.names,
                    path: &path,
                    source_dir: Path::new(""),
                    label_locations: &HashMap::new(),
                    dropped: &parsed.state.dropped,
                },
                &doc2path,
            );
            warnings.extend(in_print_order(found));
        }
        (env, warnings)
    }

    /// `StandardDomain.process_doc` walks `document.nametypes`, a dict, in
    /// the order the parse bound the names, not in tree order: `b`'s two
    /// labels both label its section, and their duplicates warn in the
    /// order they were written, `zeta` before `alpha` ([DS §7.4]). Probed
    /// on Sphinx 9.1.0: the env fixture's `state.label_order` project.
    #[test]
    fn duplicate_labels_follow_insertion_order() {
        use crate::read::{merge_document, MergeInputs};

        let settings = ReadSettings::sphinx_defaults();
        let doc2path = |docname: &str| PathBuf::from(format!("<SRCDIR>/{docname}.rst"));
        let mut env = BuildEnvironment::default();
        let mut rendered = Vec::new();
        for (docname, source) in [
            ("a", ".. _zeta:\n.. _alpha:\n\nA\n=\n\nText.\n"),
            ("b", ".. _zeta:\n.. _alpha:\n\nB\n=\n\nText.\n"),
        ] {
            let path = doc2path(docname);
            let parse = ParseOptions {
                source_path: path.display().to_string(),
                sphinx: true,
                docname: docname.to_string(),
                ..Default::default()
            };
            let mut read = read_document(source, &parse, &settings);
            let inputs = MergeInputs {
                source_path: &path,
                source_dir: Path::new("<SRCDIR>"),
                doc2path: &doc2path,
                read_time_us: 0,
            };
            rendered.extend(
                merge_document(&mut env, docname, &mut read, &inputs, &settings)
                    .iter()
                    .map(|diagnostic| diagnostic.render(true)),
            );
        }
        assert_eq!(
            rendered,
            [
                "<SRCDIR>/b.rst:5: WARNING: duplicate label zeta, other instance in \
                 <SRCDIR>/a.rst",
                "<SRCDIR>/b.rst:5: WARNING: duplicate label alpha, other instance in \
                 <SRCDIR>/a.rst",
            ]
        );
    }

    /// Sphinx registers glossary terms and object descriptions during the
    /// parse and runs the label pass afterwards, so a document carrying all
    /// three kinds of duplicate reports them in source order with the label
    /// last. Verified against sphinx 9.1.0 on this exact pair of documents.
    #[test]
    fn parse_time_diagnostics_precede_label_diagnostics() {
        let document = ".. envvar:: MYVAR\n\n\
                        .. glossary::\n\n   \
                        alpha\n      \
                        The first.\n\n\
                        .. _dup:\n\n\
                        Sec\n---\n\nx\n";
        let (_, warnings) = read(&[("a", document), ("b", document)]);

        assert_eq!(
            warnings
                .iter()
                .map(|warning| (warning.line, warning.message.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (
                    Some(1),
                    "duplicate envvar description of MYVAR, other instance in a"
                ),
                (
                    Some(4),
                    "duplicate term description of alpha, other instance in a"
                ),
                (
                    Some(11),
                    "duplicate label dup, other instance in /src/a.rst"
                ),
            ],
            "{warnings:?}"
        );
    }

    /// `envvar`/`confval` register std objects from the `desc` anatomy;
    /// `option` registers program options instead (and never an object);
    /// `describe`/`object` register nothing at all, because the base
    /// `ObjectDescription.add_target_and_index` is a no-op. Both tables
    /// below are the `env.domaindata['std']` a sphinx 9.1.0 dummy build
    /// produces for this exact source.
    #[test]
    fn object_descriptions_register_per_directive() {
        let (env, warnings) = read(&[(
            "a",
            ".. envvar:: HOME_A\n\n\
             .. confval:: my_setting\n\n\
             .. program:: myprog\n\n\
             .. option:: --verbose, -v\n\n\
             .. program:: None\n\n\
             .. option:: --global-opt\n\n\
             .. describe:: widget\n\n\
             .. object:: thing\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            env.std.objects,
            [
                (
                    ("confval".to_string(), "my_setting".to_string()),
                    ("a".to_string(), "confval-my_setting".to_string())
                ),
                (
                    ("envvar".to_string(), "HOME_A".to_string()),
                    ("a".to_string(), "envvar-HOME_A".to_string())
                ),
            ]
            .into_iter()
            .collect(),
            "`option` contributes no object, and neither `describe` nor \
             `object` contributes anything"
        );
        assert_eq!(
            env.std.progoptions,
            [
                (
                    (None, "--global-opt".to_string()),
                    ("a".to_string(), "cmdoption-global-opt".to_string())
                ),
                // Both spellings of one signature register against its FIRST id.
                (
                    (Some("myprog".to_string()), "--verbose".to_string()),
                    ("a".to_string(), "cmdoption-myprog-verbose".to_string())
                ),
                (
                    (Some("myprog".to_string()), "-v".to_string()),
                    ("a".to_string(), "cmdoption-myprog-verbose".to_string())
                ),
            ]
            .into_iter()
            .collect()
        );
    }

    /// `:no-typesetting:` registers the object and then throws the whole
    /// `desc` node away, leaving only an `index` node and a bare target
    /// (`ObjectDescription.run:299-313`) — so nothing about the object is
    /// left in the doctree to harvest. Verified against a sphinx 9.1.0
    /// build of this source, which registers all three.
    #[test]
    fn no_typesetting_registers_the_object_it_refuses_to_render() {
        let (env, warnings) = read(&[(
            "a",
            ".. confval:: hidden_setting\n   :no-typesetting:\n\n\
             .. envvar:: HIDDEN\n   :no-typesetting:\n\n\
             .. option:: --hidden\n   :no-typesetting:\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            env.std.objects,
            [
                (
                    ("confval".to_string(), "hidden_setting".to_string()),
                    ("a".to_string(), "confval-hidden_setting".to_string())
                ),
                (
                    ("envvar".to_string(), "HIDDEN".to_string()),
                    ("a".to_string(), "envvar-HIDDEN".to_string())
                ),
            ]
            .into_iter()
            .collect()
        );
        assert_eq!(
            env.std.progoptions,
            [(
                (None, "--hidden".to_string()),
                ("a".to_string(), "cmdoption-hidden".to_string())
            )]
            .into_iter()
            .collect()
        );
    }

    /// `note_object`'s duplicate warning [ENV §8 #2], which the description
    /// walk raises with the signature's own line — byte-checked against a
    /// sphinx 9.1.0 build of the same two documents.
    #[test]
    fn a_duplicate_object_description_warns_with_the_sphinx_text() {
        let (_, warnings) = read(&[
            ("a", ".. envvar:: HOME\n"),
            ("b", "B\n=\n\n.. envvar:: HOME\n"),
        ]);
        assert_eq!(
            warnings.iter().map(|w| w.render()).collect::<Vec<_>>(),
            vec![
                // The location's path comes from the doctree's source
                // table (the `<b>` the parse stamped), not the document
                // path handed to `process_doc` — in the real pipeline the
                // two are the same string; here they differ to pin which
                // one the warning reads.
                "<b>:4: WARNING: duplicate envvar description of HOME, \
                 other instance in a"
            ]
        );
    }

    #[test]
    fn the_four_virtual_labels_are_preseeded() {
        let std = StdDomainData::default();
        assert_eq!(
            std.labels.get("genindex"),
            Some(&("genindex".to_string(), String::new(), "Index".to_string()))
        );
        assert_eq!(
            std.labels.get("modindex"),
            Some(&(
                "py-modindex".to_string(),
                String::new(),
                "Module Index".to_string()
            ))
        );
        assert_eq!(
            std.labels.get("py-modindex"),
            Some(&(
                "py-modindex".to_string(),
                String::new(),
                "Python Module Index".to_string()
            ))
        );
        assert_eq!(
            std.anonlabels.get("search"),
            Some(&("search".to_string(), String::new()))
        );
        assert_eq!(std.anonlabels.len(), 4);
    }

    #[test]
    fn a_label_before_a_section_is_titled_by_that_section() {
        let (env, warnings) = read(&[(
            "a",
            "A\n=\n\n.. _dup-label:\n\nSection One\n-----------\n\nText.\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            env.std.labels.get("dup-label"),
            Some(&(
                "a".to_string(),
                "dup-label".to_string(),
                "Section One".to_string()
            )),
            "the target donates its id to the following section, whose \
             title becomes the label's section name"
        );
        assert_eq!(
            env.std.anonlabels.get("dup-label"),
            Some(&("a".to_string(), "dup-label".to_string()))
        );
        // Implicit section names are never labels: only explicit targets.
        assert!(!env.std.labels.contains_key("section one"));
    }

    #[test]
    fn a_duplicate_label_warns_at_the_second_definition() {
        let (env, warnings) = read(&[
            (
                "a",
                "A\n=\n\n.. _dup-label:\n\nSection One\n-----------\n\nText.\n",
            ),
            (
                "b",
                "B\n=\n\n.. _dup-label:\n\nSection Two\n-----------\n\nText.\n",
            ),
        ]);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(
            warnings[0].render(),
            "<b>:7: WARNING: duplicate label dup-label, other instance in /src/a.rst",
            "the location is the *section* the target propagated onto, whose \
             docutils line is its title underline; its path is the doctree \
             source table's, not the document path handed to process_doc"
        );
        // Last definition wins.
        assert_eq!(
            env.std.labels["dup-label"],
            (
                "b".to_string(),
                "dup-label".to_string(),
                "Section Two".to_string()
            )
        );
    }

    #[test]
    fn a_label_on_a_captioned_figure_is_titled_by_its_caption() {
        let (env, _) = read(&[(
            "a",
            "A\n=\n\n.. figure:: pic.png\n   :name: fig-a\n\n   The Caption\n",
        )]);
        assert_eq!(
            env.std.labels.get("fig-a"),
            Some(&(
                "a".to_string(),
                "fig-a".to_string(),
                "The Caption".to_string()
            ))
        );
    }

    #[test]
    fn a_label_on_an_uncaptioned_enumerable_stays_anonymous_only() {
        let (env, _) = read(
            &["a"]
                .iter()
                .map(|d| (*d, "A\n=\n\n.. figure:: pic.png\n   :name: fig-a\n"))
                .collect::<Vec<_>>(),
        );
        assert!(
            !env.std.labels.contains_key("fig-a"),
            "an uncaptioned figure has no numfig title, so `continue`"
        );
        assert!(env.std.anonlabels.contains_key("fig-a"));
    }

    /// The node id keeps the term's case: `make_glossary_term` goes through
    /// sphinx's own `_make_id` fork, not docutils' lowercasing `make_id`
    /// (the corpus case `sx_directives.glossary_case_and_underscores` pins
    /// `term-HTTP_Method` against the oracle).
    #[test]
    fn glossary_terms_register_as_objects_and_lowercased_terms() {
        let (env, warnings) = read(&[(
            "a",
            "A\n=\n\n.. glossary::\n\n   Environment\n      A thing.\n\n   template engine\n      Another.\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            env.std
                .objects
                .get(&("term".to_string(), "Environment".to_string())),
            Some(&("a".to_string(), "term-Environment".to_string()))
        );
        assert_eq!(
            env.std.terms.get("environment"),
            Some(&("a".to_string(), "term-Environment".to_string())),
            "`terms` is keyed by the lowercased term, `objects` by the term as written"
        );
        assert!(env.std.terms.contains_key("template engine"));
        // A glossary term is not a label.
        assert_eq!(env.std.labels.len(), PRESEEDED_LABELS.len());
    }

    /// The location is pinned to what sphinx 9.1.0 actually prints for this
    /// exact source, checked by building it with `sphinx -b dummy`:
    ///
    /// ```text
    /// b.rst:5: WARNING: duplicate term description of environment, other instance in a
    /// ```
    ///
    /// The term is on line 6 — see [`crate::rst::GlossaryTermRecord::line`] for why
    /// Sphinx says 5 (the same run reports 7 and 10 for terms on lines 8
    /// and 11).
    #[test]
    fn a_term_defined_twice_warns_naming_the_other_document() {
        let glossary = "A\n=\n\n.. glossary::\n\n   environment\n      A thing.\n";
        let (env, warnings) = read(&[("a", glossary), ("b", glossary)]);

        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(
            warnings[0].render(),
            "<b>:5: WARNING: duplicate term description of environment, \
             other instance in a",
            "an object duplicate names the other *docname*, not its path — \
             and offers no `:no-index:` hint, unlike the py domain's"
        );
        assert_eq!(
            env.std.terms["environment"],
            ("b".to_string(), "term-environment".to_string())
        );
    }

    /// A `system_message` between the target and the section it labels —
    /// an unknown directive, say — must be stepped *over*, not into:
    /// docutils skips it with `next_node(ascend=True, descend=False)`, so
    /// the ids land on the section, not on a paragraph inside the warning.
    #[test]
    fn a_system_message_between_a_target_and_its_section_is_stepped_over() {
        let (env, _) = read(&[(
            "a",
            "A\n=\n\n.. _lbl:\n\n.. nosuchdirective::\n\n   body\n\nSection\n-------\n\nText.\n",
        )]);

        assert_eq!(
            env.std.labels.get("lbl"),
            Some(&("a".to_string(), "lbl".to_string(), "Section".to_string())),
            "the label belongs to the section behind the message"
        );
    }

    /// A captionless `toctree` stores docutils' `None` rendering (`"True"`)
    /// in its caption attribute; Sphinx tests the real value's truthiness,
    /// so the label stays anonymous-only rather than being named "True".
    #[test]
    fn a_label_on_a_captionless_toctree_is_not_named_by_the_none_sentinel() {
        let (env, _) = read(&[("a", "A\n=\n\n.. _lbl:\n\n.. toctree::\n\n   other\n")]);

        assert!(
            !env.std.labels.contains_key("lbl"),
            "got {:?}",
            env.std.labels.get("lbl")
        );
        assert!(env.std.anonlabels.contains_key("lbl"));

        // A real caption still names it.
        let (env, _) = read(&[(
            "a",
            "A\n=\n\n.. _lbl:\n\n.. toctree::\n   :caption: Real Caption\n\n   other\n",
        )]);
        assert_eq!(env.std.labels["lbl"].2, "Real Caption".to_string());
    }

    #[test]
    fn a_label_pointing_at_a_link_target_is_skipped() {
        // `.. _elsewhere: https://example.com/` — an external target, which
        // Sphinx skips ("labels automatically generated from a link").
        let (env, _) = read(&[("a", "A\n=\n\n.. _elsewhere: https://example.com/\n")]);
        assert!(!env.std.labels.contains_key("elsewhere"));
        assert!(!env.std.anonlabels.contains_key("elsewhere"));
    }

    /// `process_doc`'s indirect-target branch (`:947-950`): a label on
    /// `.. _alias: real_`, whose target 460 gave `refid="real"`, labels the
    /// node `real` names, under that node's first name, so `alias` is a
    /// titled label whose anchor is `real section` (Sphinx's quirk, which
    /// objects.inv prints as `index.html#real section`), however the real
    /// target is named. Probed on Sphinx 9.1.0 (`-b html`): no warning,
    /// `alias std:label -1 index.html#real section Real Section`.
    #[test]
    fn an_indirect_target_labels_the_node_its_refid_names() {
        let label = || {
            (
                "index".to_string(),
                "real section".to_string(),
                "Real Section".to_string(),
            )
        };
        let (env, warnings) = read(&[(
            "index",
            "Index\n=====\n\n.. _real:\n\nReal Section\n------------\n\n.. _alias: real_\n\n\
             .. _alias2: `Real Section`_\n\nSee :ref:`alias`.\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(env.std.labels.get("alias"), Some(&label()));
        assert_eq!(env.std.labels.get("alias2"), Some(&label()));
        assert_eq!(
            env.std.anonlabels.get("alias"),
            Some(&("index".to_string(), "real section".to_string()))
        );
    }

    /// `process_doc` reads `document.ids[labelid]`, which keeps a node the
    /// parse dropped: an `acks` whose content is not one bullet list drops
    /// it, and its explicit targets still label. Case
    /// `sx_directives.acks_target_kept` (oracle `sphinx_read-0674`) gives
    /// the anonymous label `t`; a dropped named rubric is a titled label,
    /// and a dropped external target is skipped as one in the tree is.
    /// Measured by
    /// `.superpowers/sdd/2026-12-14-m2-wave5b-html-writer/scratch/t1c/dropped_labels.py`
    /// (output `dropped_labels.out` beside it; Sphinx 9.1.0, dummy builder);
    /// the row's inventory line, `t std:label -1 index.html#$ -`, by
    /// `scratch/t1c/p0674/probe.py` (`probe.out`).
    #[test]
    fn a_target_a_rejected_acks_drops_reads_as_sphinx_reads_it() {
        let (env, warnings) = read(&[("index", ".. acks::\n\n   .. _t:\n\n   * a\n\nSee t_.\n")]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(env.std.labels.get("t"), None);
        assert_eq!(
            env.std.anonlabels.get("t"),
            Some(&("index".to_string(), "t".to_string()))
        );

        let (env, warnings) = read(&[(
            "index",
            ".. acks::\n\n   .. rubric:: R\n      :name: r\n\n   \
             .. _ext: https://example.invalid\n\n   * a\n",
        )]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            env.std.labels.get("r"),
            Some(&("index".to_string(), "r".to_string(), "R".to_string()))
        );
        assert_eq!(
            env.std.anonlabels.get("r"),
            Some(&("index".to_string(), "r".to_string()))
        );
        assert!(!env.std.anonlabels.contains_key("ext"));
    }

    #[test]
    fn first_program_option_entry_wins() {
        let mut std = StdDomainData::default();
        std.add_program_option(Some("prog"), "--opt", "a", "cmdoption-prog-opt");
        std.add_program_option(Some("prog"), "--opt", "b", "other-id");
        assert_eq!(
            std.progoptions[&(Some("prog".to_string()), "--opt".to_string())],
            ("a".to_string(), "cmdoption-prog-opt".to_string())
        );
    }

    #[test]
    fn note_object_reports_the_previous_docname() {
        let mut std = StdDomainData::default();
        assert_eq!(std.note_object("envvar", "PATH", "a", "envvar-PATH"), None);
        assert_eq!(
            std.note_object("envvar", "PATH", "b", "envvar-PATH"),
            Some("a".to_string())
        );
        assert_eq!(
            std.objects[&("envvar".to_string(), "PATH".to_string())],
            ("b".to_string(), "envvar-PATH".to_string()),
            "the later description still wins, exactly like Sphinx"
        );
    }

    /// The docutils location conventions the deleted `node_line` used to
    /// derive by counting newlines are now STAMPED on `Span::line` by the
    /// parser; this pins the stamped values to what `node_line` returned
    /// for every kind it covered — plus the overline form, whose reported
    /// line is the TITLE line (span first line + 1 = overline + 1),
    /// matching the old `line_of(span.start) + 1` arithmetic.
    #[test]
    fn node_lines_follow_docutils_conventions() {
        let source = "Top\n===\n\nUnder\n-----\n\nBody.\n";
        let parsed = parse(source, "a");
        let doctree = &parsed.doctree;
        let top = &doctree.root.children[0];
        assert_eq!(
            doctree.source_and_line(top.span),
            ("<a>", 2),
            "section line = its underline"
        );
        let under = top
            .children
            .iter()
            .find(|c| c.kind == kinds::SECTION)
            .unwrap();
        assert_eq!(doctree.source_and_line(under.span), ("<a>", 5));
        let body = under
            .children
            .iter()
            .find(|c| c.kind == kinds::PARAGRAPH)
            .unwrap();
        assert_eq!(
            doctree.source_and_line(body.span),
            ("<a>", 7),
            "other nodes: their first line"
        );

        let overlined = parse(
            "=====
 Top 
=====

Body.
",
            "b",
        );
        let top = &overlined.doctree.root.children[0];
        assert_eq!(
            overlined.doctree.source_and_line(top.span),
            ("<b>", 2),
            "overline form: span first line + 1 = the title line"
        );
    }
}
