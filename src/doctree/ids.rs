//! docutils-exact id/name normalization, and the parser's registration
//! calls over the document state.
//!
//! Algorithms ported from docutils 0.22.4 `nodes.py` (`make_id`,
//! `fully_normalize_name`, `whitespace_normalize_name`, and the
//! `document` registration methods: `set_id`, `note_implicit_target`,
//! `note_explicit_target` and the `note_*` calls that fill the node
//! registries) and Sphinx's `make_id`. The id and name bookkeeping they
//! drive, with the Sphinx settings `id_prefix=''`, `auto_id_prefix='id'`
//! (sphinx/environment overrides docutils' `'%'` default — auto ids are
//! `id1`, `id2`, …), is the document state's
//! [`IdAllocator`](crate::transforms::state::IdAllocator) and
//! [`NameTable`](crate::transforms::state::NameTable); the registries,
//! which hold nodes by identity ([`Uid`]), are its
//! [`Registries`](crate::transforms::state::Registries).

use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;

use super::pending::PendingTransform;
use super::{AttrValue, Node, Uid};
use crate::transforms::reporter::LogRecord;
use crate::transforms::state::{DocLoc, DocumentState, NodeView, PendingRecord, SourceRef};
use crate::utils::py_isspace;

/// docutils `_non_id_translate_digraphs` (applied after lowercasing).
fn translate_digraph(c: char) -> Option<&'static str> {
    Some(match c as u32 {
        223 => "sz", // ß
        230 => "ae", // æ
        339 => "oe", // œ
        568 => "db", // ȸ
        569 => "qp", // ȹ
        _ => return None,
    })
}

/// docutils `_non_id_translate` (single-char replacements).
fn translate_single(c: char) -> Option<char> {
    Some(match c as u32 {
        248 => 'o', // ø
        273 => 'd', // đ
        295 => 'h', // ħ
        305 => 'i', // ı
        322 => 'l', // ł
        359 => 't', // ŧ
        384 => 'b', // ƀ
        387 => 'b', // ƃ
        392 => 'c', // ƈ
        396 => 'd', // ƌ
        402 => 'f', // ƒ
        409 => 'k', // ƙ
        410 => 'l', // ƚ
        414 => 'n', // ƞ
        421 => 'p', // ƥ
        427 => 't', // ƫ
        429 => 't', // ƭ
        436 => 'y', // ƴ
        438 => 'z', // ƶ
        485 => 'g', // ǥ
        549 => 'z', // ȥ
        564 => 'l', // ȴ
        565 => 'n', // ȵ
        566 => 't', // ȶ
        567 => 'j', // ȷ
        572 => 'c', // ȼ
        575 => 's', // ȿ
        576 => 'z', // ɀ
        583 => 'e', // ɇ
        585 => 'j', // ɉ
        587 => 'q', // ɋ
        589 => 'r', // ɍ
        591 => 'y', // ɏ
        _ => return None,
    })
}

/// docutils `nodes.make_id`. Result grammar: `[a-z](-?[a-z0-9]+)*` or empty.
pub fn make_id(s: &str) -> String {
    // 1. lowercase FIRST (order is load-bearing: Ü -> ü -> NFKD u).
    let lowered = s.to_lowercase();
    // 2. digraph + single-char translate tables (disjoint key sets).
    let mut translated = String::with_capacity(lowered.len());
    for c in lowered.chars() {
        if let Some(d) = translate_digraph(c) {
            translated.push_str(d);
        } else if let Some(r) = translate_single(c) {
            translated.push(r);
        } else {
            translated.push(c);
        }
    }
    // 3. NFKD-normalize, drop remaining non-ASCII.
    let ascii: String = translated.nfkd().filter(char::is_ascii).collect();
    // 4. collapse whitespace runs (' '.join(s.split()) — Python's
    //    `str.split()`, i.e. [`py_isspace`] runs).
    let collapsed = py_split_join(&ascii);
    // 5. every [^a-z0-9]+ run -> single '-'.
    let mut out = String::with_capacity(collapsed.len());
    let mut in_run = false;
    for c in collapsed.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    // 6. strip leading [-0-9]+ and trailing -+ (ASCII-only by now).
    let bytes = out.as_bytes();
    let mut start = 0;
    while start < bytes.len() && (bytes[start] == b'-' || bytes[start].is_ascii_digit()) {
        start += 1;
    }
    let mut end = bytes.len();
    while end > start && bytes[end - 1] == b'-' {
        end -= 1;
    }
    out[start..end].to_string()
}

/// sphinx `util.nodes._make_id` (`:537-561`) — a fork of docutils' 0.16
/// `make_id` with two documented changes: capital letters survive, and `.`
/// and `_` count as identifier characters (so `envvar-HOME_A` stays
/// `envvar-HOME_A`, where docutils' would yield `envvar-home-a`). The
/// translate tables are the same ones [`make_id`] uses; the lowercasing
/// step is what sphinx drops, so this runs them on the raw string.
///
/// Result grammar: `[^-0-9._][a-zA-Z0-9._-]*` with no trailing `-`, or empty.
pub fn sphinx_make_id(s: &str) -> String {
    // 1. digraph + single-char translate tables (NO lowercasing first).
    let mut translated = String::with_capacity(s.len());
    for c in s.chars() {
        if let Some(d) = translate_digraph(c) {
            translated.push_str(d);
        } else if let Some(r) = translate_single(c) {
            translated.push(r);
        } else {
            translated.push(c);
        }
    }
    // 2. NFKD-normalize, drop remaining non-ASCII.
    let ascii: String = translated.nfkd().filter(char::is_ascii).collect();
    // 3. collapse whitespace runs (' '.join(s.split())).
    let collapsed = py_split_join(&ascii);
    // 4. every [^a-zA-Z0-9._]+ run -> single '-'.
    let mut out = String::with_capacity(collapsed.len());
    let mut in_run = false;
    for c in collapsed.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    // 5. `^[-0-9._]+|-+$` -> '' (both ends, one re.sub pass).
    let bytes = out.as_bytes();
    let mut start = 0;
    while start < bytes.len() && matches!(bytes[start], b'-' | b'.' | b'_' | b'0'..=b'9') {
        start += 1;
    }
    let mut end = bytes.len();
    while end > start && bytes[end - 1] == b'-' {
        end -= 1;
    }
    out[start..end].to_string()
}

/// Python `' '.join(s.split())`: strip the ends and collapse every run of
/// `str.isspace` characters to one space. `str.split()` splits on
/// [`py_isspace`], which admits `\x1c`-`\x1f` where Rust's
/// `split_whitespace` (Unicode White_Space) does not — so `a\x1fb` is the
/// name `a b` under docutils (`nodes.py:3044-3050`; probed: `.. _a\x1fb:`
/// yields `names="a\ b"`, a `Sec\x1fC` title `names="sec\ c"`).
fn py_split_join(s: &str) -> String {
    s.split(py_isspace)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// docutils `fully_normalize_name`: lowercase + collapse whitespace.
pub fn fully_normalize_name(s: &str) -> String {
    py_split_join(&s.to_lowercase())
}

/// docutils `whitespace_normalize_name`: collapse whitespace, keep case.
pub fn whitespace_normalize_name(s: &str) -> String {
    py_split_join(s)
}

/// A deferred "first node loses its name too" fixup: on a duplicate name,
/// docutils dupnames BOTH nodes, but the first one is already deep in the
/// tree — the parser applies these after parsing via
/// [`apply_dupname_fixups`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DupnameFixup {
    pub name: String,
    pub node_id: String,
}

// ----------------------------------------------------------------------
// The parser's registration calls: docutils' and Sphinx's `document`
// registration methods, over the document state (its id allocator and name
// table, `crate::transforms::state`) and the node the parser holds. The
// messages a duplicate name raises are built here and handed back for the
// caller to place.
// ----------------------------------------------------------------------

impl DocumentState {
    /// docutils `document.set_id(node)` (`nodes.py:1827-1875`) on a node
    /// the parser holds. A node that already carries ids registers them
    /// and keeps the last one (`set_id` returns its loop variable); a node
    /// without ids takes a new one from the allocator. Either way the ids
    /// are held by the node's identity, when it has one.
    pub(crate) fn set_id(&mut self, node: &mut Node) -> String {
        let holder = node.uid();
        if let Some(last) = node.attrs.ids.last().cloned() {
            for id in &node.attrs.ids {
                self.ids.register(id, holder);
            }
            return last;
        }
        let id = self.ids.allocate(node.kind, &node.attrs.names, holder);
        node.attrs.ids.push(id.clone());
        id
    }

    /// [`Self::set_id`] for a node `base_node` locates at `loc`, which
    /// docutils reports a preset id of when another node holds it
    /// (`SP/docutils/nodes.py:1832-1843`): `Duplicate ID`, an ERROR at the
    /// node's location, placed in no tree (no `msgnode`). The holder's
    /// start tag is spelled once the tree is complete
    /// ([`Self::spell_duplicate_ids`]).
    pub(crate) fn set_id_at(&mut self, node: &mut Node, loc: DocLoc) -> String {
        if node.attrs.ids.is_empty() {
            return self.set_id(node);
        }
        let holder = node.uid();
        let ids = node.attrs.ids.clone();
        for id in &ids {
            if !self.ids.register(id, holder) {
                let uid = self.identify(node);
                let starttag = super::pformat::starttag(node);
                drop(self.report(
                    super::messages::ERROR,
                    &format!("Duplicate ID: \"{id}\" used by "),
                    loc,
                    Vec::new(),
                ));
                self.parse.duplicate_ids.push(crate::rst::DuplicateId {
                    record: self.log.len() - 1,
                    id: id.clone(),
                    node: uid,
                    starttag,
                });
            }
        }
        ids.last().cloned().unwrap_or_default()
    }

    /// Completes each `Duplicate ID` record [`Self::set_id_at`] logged with
    /// the start tag of the node that holds the id: the first node in the
    /// tree under `root`, or in a detached subtree, that carries it and is
    /// not the node the id was preset on, else the node a subtree the parse
    /// dropped held it by ([`crate::rst::ParseOnlyState::dropped_id_holders`]).
    /// A record no node completes leaves the log rather than print half a
    /// sentence: every node docutils' `document.ids` can name is in one of
    /// those places, so the parse found no node holding the id. Its removal
    /// is logged at debug level, so that a holder a parse path loses
    /// without [`Self::detach`] leaves a trace.
    pub(crate) fn spell_duplicate_ids(&mut self, root: &Node) {
        let mut unspelled = Vec::new();
        for duplicate in std::mem::take(&mut self.parse.duplicate_ids) {
            let holder = std::iter::once(root)
                .chain(self.detached.iter())
                .find_map(|tree| find_holder(tree, &duplicate.id, duplicate.node))
                .map(super::pformat::starttag)
                .or_else(|| self.parse.dropped_id_holders.get(&duplicate.id).cloned());
            let Some(holder) = holder else {
                log::debug!(
                    "dropping the Duplicate ID record for \"{}\": no node in the tree, \
                     a detached subtree or dropped content holds the id",
                    duplicate.id
                );
                unspelled.push(duplicate.record);
                continue;
            };
            let text = format!(
                "Duplicate ID: \"{}\" used by {holder} and {}",
                duplicate.id, duplicate.starttag
            );
            if let Some(LogRecord::Reporter { text: logged, .. }) =
                self.log.get_mut(duplicate.record)
            {
                *logged = text;
            }
        }
        // The records hold their place in the log by index: remove the
        // last first.
        unspelled.sort_unstable();
        for record in unspelled.into_iter().rev() {
            if record < self.log.len() {
                self.log.remove(record);
            }
        }
    }

    /// The node's identity: the [`Uid`] it carries, or a newly minted one
    /// it is stamped with. Every node a registry or a pending record
    /// holds has one.
    pub(crate) fn identify(&mut self, node: &mut Node) -> Uid {
        match node.uid() {
            Some(uid) => uid,
            None => {
                let uid = self.mint_uid();
                node.set_uid(uid);
                uid
            }
        }
    }

    /// docutils `note_refname(node)` (`nodes.py:2009-2010`):
    /// `refnames[node['refname']].append(node)`. A node without a
    /// `refname` is a caller error (docutils raises `KeyError`) and is
    /// not noted.
    pub(crate) fn note_refname(&mut self, node: &mut Node) {
        let Some(AttrValue::Str(refname)) = node.get("refname") else {
            debug_assert!(false, "note_refname on a {} without a refname", node.kind);
            return;
        };
        let refname = refname.clone();
        let uid = self.identify(node);
        self.registries.refnames.push(&refname, uid);
    }

    /// docutils `note_indirect_target(target)` (`nodes.py:2015-2018`): the
    /// target joins `indirect_targets` and, when it has a name, `refnames`
    /// under the name it refers to.
    pub(crate) fn note_indirect_target(&mut self, target: &mut Node) {
        let uid = self.identify(target);
        self.registries.indirect_targets.push(uid);
        if !target.attrs.names.is_empty() {
            self.note_refname(target);
        }
    }

    /// docutils `note_autofootnote(footnote)`: `set_id`, then
    /// `autofootnotes.append` (`nodes.py:2023-2025`).
    pub(crate) fn note_autofootnote(&mut self, footnote: &mut Node) {
        let uid = self.identify(footnote);
        self.set_id(footnote);
        self.registries.autofootnotes.push(uid);
    }

    /// docutils `note_autofootnote_ref(ref)` (`nodes.py:2027-2029`).
    pub(crate) fn note_autofootnote_ref(&mut self, reference: &mut Node) {
        let uid = self.identify(reference);
        self.set_id(reference);
        self.registries.autofootnote_refs.push(uid);
    }

    /// docutils `note_symbol_footnote(footnote)` (`nodes.py:2031-2033`).
    pub(crate) fn note_symbol_footnote(&mut self, footnote: &mut Node) {
        let uid = self.identify(footnote);
        self.set_id(footnote);
        self.registries.symbol_footnotes.push(uid);
    }

    /// docutils `note_symbol_footnote_ref(ref)` (`nodes.py:2035-2037`).
    pub(crate) fn note_symbol_footnote_ref(&mut self, reference: &mut Node) {
        let uid = self.identify(reference);
        self.set_id(reference);
        self.registries.symbol_footnote_refs.push(uid);
    }

    /// docutils `note_footnote(footnote)` (`nodes.py:2039-2041`): a
    /// manually numbered footnote.
    pub(crate) fn note_footnote(&mut self, footnote: &mut Node) {
        let uid = self.identify(footnote);
        self.set_id(footnote);
        self.registries.footnotes.push(uid);
    }

    /// docutils `note_footnote_ref(ref)` (`nodes.py:2043-2046`):
    /// `set_id`, `footnote_refs[refname].append`, `note_refname`. A
    /// `[#name]_` reference arrives here after `note_autofootnote_ref`,
    /// so its `set_id` registers the id the node already holds.
    pub(crate) fn note_footnote_ref(&mut self, reference: &mut Node) {
        let uid = self.identify(reference);
        self.set_id(reference);
        if let Some(AttrValue::Str(refname)) = reference.get("refname") {
            let refname = refname.clone();
            self.registries.footnote_refs.push(&refname, uid);
        }
        self.note_refname(reference);
    }

    /// docutils `note_citation(citation)` (`nodes.py:2048-2049`): no
    /// `set_id`; the caller's `note_explicit_target` gives the id.
    pub(crate) fn note_citation(&mut self, citation: &mut Node) {
        let uid = self.identify(citation);
        self.registries.citations.push(uid);
    }

    /// docutils `note_citation_ref(ref)` (`nodes.py:2051-2054`).
    pub(crate) fn note_citation_ref(&mut self, reference: &mut Node) {
        let uid = self.identify(reference);
        self.set_id(reference);
        if let Some(AttrValue::Str(refname)) = reference.get("refname") {
            let refname = refname.clone();
            self.registries.citation_refs.push(&refname, uid);
        }
        self.note_refname(reference);
    }

    /// The registry half of docutils `note_substitution_def(subdef,
    /// def_name, msgnode)` (`nodes.py:2056-2073`), for the whitespace-
    /// normalized `name`: the definition is the name's latest, and its
    /// fully normalized form maps to it. The duplicate-name error stays
    /// with the caller, which holds the tree; the old definition's
    /// `dupname` waits for the complete tree
    /// ([`Self::dupname_redefined_substitutions`]).
    pub(crate) fn note_substitution_def(&mut self, subdef: &mut Node, name: &str) {
        let uid = self.identify(subdef);
        self.registries
            .substitution_defs
            .push((name.to_string(), uid));
        self.registries
            .substitution_names
            .insert(fully_normalize_name(name), name.to_string());
    }

    /// docutils `note_substitution_def`'s `dupname(oldnode, name)`
    /// (`nodes.py:2056-2073`), once the tree is complete: each definition
    /// of a name but the last one registered loses the name, whether it
    /// sits in `root` or in a subtree the parse detached.
    pub(crate) fn dupname_redefined_substitutions(&mut self, root: &mut Node) {
        let definitions = &self.registries.substitution_defs;
        let last: HashMap<&str, Uid> = definitions
            .iter()
            .map(|(name, uid)| (name.as_str(), *uid))
            .collect();
        let redefined: HashMap<Uid, &str> = definitions
            .iter()
            .filter(|(name, uid)| last[name.as_str()] != *uid)
            .map(|(name, uid)| (*uid, name.as_str()))
            .collect();
        if redefined.is_empty() {
            return;
        }
        fn walk(node: &mut Node, redefined: &HashMap<Uid, &str>) {
            if let Some(name) = node.uid().and_then(|uid| redefined.get(&uid)) {
                dupname(node, name);
            }
            for child in &mut node.children {
                walk(child, redefined);
            }
        }
        walk(root, &redefined);
        for node in &mut self.detached {
            walk(node, &redefined);
        }
    }

    /// docutils `note_pending(pending)` (`nodes.py:2081-2083`): queues the
    /// node's transform, in parse order, by the node's identity.
    pub(crate) fn note_pending(
        &mut self,
        node: &mut Node,
        transform: PendingTransform,
        order: u32,
    ) {
        let node = self.identify(node);
        self.pending.push(PendingRecord {
            transform,
            order,
            node,
        });
    }

    /// docutils `note_implicit_target(node, msgnode)` (`nodes.py:1996-2000`):
    /// [`Self::set_id`], then `set_name_id_map(..., explicit=False)`.
    /// Returns the messages the node's duplicate names raise, reported at
    /// `loc` ([`Self::report`]). docutils appends them to `msgnode`; the
    /// caller places them there, or drops them where docutils has none.
    pub(crate) fn note_implicit_target(&mut self, node: &mut Node, loc: DocLoc) -> Vec<Node> {
        self.note_target(node, false, loc)
    }

    /// docutils `note_explicit_target(node, msgnode)` (`nodes.py:2002-2007`):
    /// [`Self::note_implicit_target`] with the names bound as explicit.
    pub(crate) fn note_explicit_target(&mut self, node: &mut Node, loc: DocLoc) -> Vec<Node> {
        self.note_target(node, true, loc)
    }

    /// `set_id` plus `set_name_id_map`, applying each reported duplicate
    /// the way `set_duplicate_name_id` does: its `dupname`s, of the node in
    /// hand first and then of the earlier node, each removing one
    /// occurrence of the name from that node's `names`, then its message.
    /// The node in hand loses the name at once, an earlier node (already
    /// placed in the parser's tree) through a [`DupnameFixup`].
    ///
    /// The earlier node is the node in hand when it binds a name already
    /// bound to it: a figure whose `:figname:` registered the name before
    /// Sphinx's `Figure` registers its names again for `:name:`. It then
    /// loses the name at once for each `dupname`, and when it no longer
    /// carries the name, `names.remove(name)` raises `ValueError` before
    /// the duplicate's message is made: Sphinx 9.1.0 crashes there
    /// (decision 13), at `loc`, after the messages of the duplicates before
    /// it, and binds nothing more. So `:figname: my fig` with `:name:
    /// other` crashes on `my fig`, which the figure carries once and loses
    /// as the new node, while `:figname: x` with `:name: x`, carrying `x`
    /// twice, reports the first `x`'s duplicate and crashes on the second.
    fn note_target(&mut self, node: &mut Node, explicit: bool, loc: DocLoc) -> Vec<Node> {
        let id = self.set_id_at(node, loc);
        let duplicates = self.names.bind(NodeView::of(node), &id, explicit);
        let mut reported = Vec::with_capacity(duplicates.len());
        for duplicate in duplicates {
            let own_old = duplicate
                .dupname_old
                .as_ref()
                .is_some_and(|old_id| node.attrs.ids.contains(old_id));
            let removals = usize::from(duplicate.dupname_new) + usize::from(own_old);
            if !(0..removals).all(|_| dupname(node, &duplicate.name)) {
                let location = match loc {
                    DocLoc {
                        source: Some(SourceRef::Table(source)),
                        line: Some(line),
                    } => crate::rst::LogLocation::Node { source, line },
                    _ => crate::rst::LogLocation::None,
                };
                let crash = crate::rst::SphinxCrash::python(
                    "ValueError",
                    "list.remove(x): x not in list".to_string(),
                    location,
                );
                self.raise(crash, 0, 0);
                break;
            }
            if let Some(node_id) = duplicate.dupname_old.filter(|_| !own_old) {
                self.parse.dupname_fixups.push(DupnameFixup {
                    name: duplicate.name.clone(),
                    node_id,
                });
            }
            let mut message = self.report(duplicate.level, &duplicate.message, loc, Vec::new());
            if duplicate.backrefs {
                message.attrs.backrefs.push(id.clone());
            }
            reported.push(message);
        }
        reported
    }

    /// sphinx `env.new_serialno('index')`: returns the current value and
    /// increments (serials start at 0 per document).
    pub(crate) fn new_index_serialno(&mut self) -> u32 {
        let serial = self.parse.index_serial;
        self.parse.index_serial += 1;
        serial
    }

    /// sphinx `env.new_serialno(category)`
    /// (`SP/sphinx/environment/__init__.py:598-603`): the document's next
    /// serial number of `category`, from 0 (`index` keeps its own counter,
    /// [`Self::new_index_serialno`]).
    pub(crate) fn new_serialno(&mut self, category: &str) -> u32 {
        let counter = self
            .parse
            .serialnos
            .entry(category.to_string())
            .or_insert(0);
        let serial = *counter;
        *counter += 1;
        serial
    }

    /// sphinx `util.nodes.make_id(env, document, prefix, term)` (`:610-637`),
    /// both prefix regimes:
    ///
    /// - non-empty prefix: `idformat = prefix + '-%s'`, which Python's `%`
    ///   formats ([`id_format`]): candidate `_make_id(idformat % term)`,
    ///   rejected when it collapses to just the prefix, then serial fallback
    ///   `idformat % env.new_serialno(prefix)` until the id is free, the
    ///   counter keyed by the prefix as written. A doubled `%` in the prefix
    ///   formats as one `%`, which `_make_id` makes a hyphen of in the
    ///   candidate and the fallback keeps (the group `p%%q` falls back to
    ///   `grammar-token-p%q-0`); any other `%` raises, the `Err`, which the
    ///   caller raises as the crash it is in Sphinx 9.1.0 (decision 13);
    /// - EMPTY prefix (the py domain's object ids, `domains/python/
    ///   _object.py:420`): `idformat` becomes `(id_prefix or 'id') + '%s'`
    ///   with the Sphinx-pinned `id_prefix=''`, so the candidate is the bare
    ///   `_make_id(term)` — dots, underscores and capitals survive, making
    ///   `mymod.C.meth` its own node id — rejected when empty, and the
    ///   serial fallback is `id{n}` (`id0`, `id1`, …) with the counter still
    ///   keyed by the empty prefix. Nothing to raise.
    ///
    /// Sphinx does NOT register the result in `document.ids` here —
    /// `note_explicit_target` → `document.set_id` does, which is
    /// [`IdAllocator::register`](crate::transforms::state::IdAllocator::register).
    pub(crate) fn sphinx_make_id(
        &mut self,
        prefix: &str,
        term: &str,
    ) -> Result<String, crate::rst::SphinxCrash> {
        let mut node_id = if term.is_empty() {
            None
        } else if prefix.is_empty() {
            let candidate = sphinx_make_id(term);
            // `if not node_id: node_id = None` — empty term hash.
            (!candidate.is_empty()).then_some(candidate)
        } else {
            let candidate = sphinx_make_id(&id_format(prefix, term)?);
            // "*term* is not good to generate a node_id."
            (candidate != prefix).then_some(candidate)
        };
        loop {
            match &node_id {
                Some(id) if !self.ids.is_taken(id) => return Ok(id.clone()),
                _ => {}
            }
            let serial = self.new_serialno(prefix);
            node_id = Some(if prefix.is_empty() {
                format!("id{serial}")
            } else {
                id_format(prefix, &serial.to_string())?
            });
        }
    }
}

/// Sphinx's `make_id` formatting `idformat = prefix + '-%s'` for a
/// non-empty prefix (`SP/sphinx/util/nodes.py:619`), `idformat % arg`:
/// Python's `%` with one `str` ([`crate::pyformat::percent`]). When every
/// `%` of the prefix is doubled, the trailing `%s` is the one conversion
/// and each `%%` makes one `%`. Any other `%` starts a conversion, which
/// raises or takes the argument the trailing `%s` then lacks: the
/// exception, unlocated, which the caller locates and raises.
///
/// Python formats the fallback's serial as an `int`, the port as its
/// `str()`: the same id under every prefix that has formatted a term,
/// each `%` of it doubled. Only an empty term reaches the fallback with no
/// term formatted first, and under a prefix with an undoubled `%` both
/// raise, though not always alike: for a conversion that takes an `int`
/// and refuses the serial's `str()` (`%d`, `%*s`, `%c` from serial 10
/// on), Python goes on to the trailing `%s` and raises `not enough
/// arguments for format string`. No caller gets there, in Sphinx or
/// here: a production's name is never empty, and an option's spelling is
/// empty only after its signature's first, which must not be
/// (`if not firstname: raise ValueError`, ported by the block parser's
/// option signature) and which formats the same program first, raising
/// at any `%` the program does not double. The other prefixes (`term`,
/// `module`, a directive's name, none) hold no `%`.
fn id_format(prefix: &str, arg: &str) -> Result<String, crate::rst::SphinxCrash> {
    use crate::pyformat::{percent, FormatError};
    match percent(&format!("{prefix}-%s"), arg) {
        Ok(id) => Ok(id),
        Err(FormatError::TypeError(crash) | FormatError::Crash(crash)) => Err(crash),
        // `%` looks no key up and reads no attribute.
        Err(FormatError::KeyError(_) | FormatError::NotModelled(_)) => {
            unreachable!("`%` raises neither")
        }
    }
}

/// docutils `dupname(node, name)`: the first occurrence of the name in
/// `names` moves to `dupnames`. `false`, and nothing moves, when the node
/// does not carry the name, where docutils' `names.remove(name)` raises
/// `ValueError`, which crashes the build ([`DocumentState::note_target`]).
fn dupname(node: &mut Node, name: &str) -> bool {
    let Some(pos) = node.attrs.names.iter().position(|n| n == name) else {
        return false;
    };
    node.attrs.names.remove(pos);
    node.attrs.dupnames.push(name.to_string());
    true
}

/// The first node in pre-order under `node` that carries `id` and is not
/// `except` ([`DocumentState::spell_duplicate_ids`]).
fn find_holder<'n>(node: &'n Node, id: &str, except: Uid) -> Option<&'n Node> {
    if node.uid() != Some(except) && node.attrs.ids.iter().any(|held| held == id) {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_holder(child, id, except))
}

/// Post-parse pass: move `name` from `names` to `dupnames` on the node
/// carrying `node_id` (the FIRST occurrence keeps its id, loses its name),
/// in the tree or in a subtree the parse detached: docutils marks the node
/// object wherever it lives.
pub fn apply_dupname_fixups(root: &mut Node, detached: &mut [Node], fixups: &[DupnameFixup]) {
    for fixup in fixups {
        if !apply_one_fixup(root, fixup) {
            detached.iter_mut().any(|node| apply_one_fixup(node, fixup));
        }
    }
}

fn apply_one_fixup(node: &mut Node, fixup: &DupnameFixup) -> bool {
    if node.attrs.ids.contains(&fixup.node_id) {
        dupname(node, &fixup.name);
        return true;
    }
    node.children
        .iter_mut()
        .any(|child| apply_one_fixup(child, fixup))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{kinds, AttrValue, Node, Span};

    /// Python's `str.split()` (what every docutils name normalizer and
    /// `make_id` collapse with) splits on `str.isspace`, which admits the
    /// C0 separators `\x1c`-`\x1f`; Rust's `split_whitespace` does not.
    /// Probed on docutils 0.22.4 (panel fix round D): `.. _a\x1fb:` is the
    /// label `a b` with id `a-b`, and a `Sec\x1fC` title has
    /// `names="sec\ c"`.
    #[test]
    fn name_normalizers_split_on_python_whitespace() {
        assert_eq!(fully_normalize_name("a\x1fb"), "a b");
        assert_eq!(fully_normalize_name("Sec\x1fC"), "sec c");
        assert_eq!(fully_normalize_name("\x1f a \x1c\x1d\x1e b \x1f"), "a b");
        assert_eq!(whitespace_normalize_name("A\x1fB"), "A B");
        assert_eq!(whitespace_normalize_name("\x1fA  B\x1f"), "A B");
        assert_eq!(make_id("a\x1fb"), "a-b");
        assert_eq!(make_id("\x1fa\x1f"), "a");
        assert_eq!(sphinx_make_id("envvar-FOO\x1fBAR"), "envvar-FOO-BAR");
        assert_eq!(sphinx_make_id("\x1fA.b\x1f"), "A.b");
    }

    #[test]
    fn make_id_basics() {
        assert_eq!(make_id("My  Section    Title!"), "my-section-title");
        assert_eq!(make_id("Hello World!"), "hello-world");
        assert_eq!(make_id("1. Intro"), "intro");
        assert_eq!(make_id("2026 report"), "report");
        assert_eq!(make_id("Überblick"), "uberblick");
        assert_eq!(make_id("straße"), "strasze");
        assert_eq!(make_id("!!!"), "");
        assert_eq!(make_id("123"), "");
        assert_eq!(make_id("..."), "");
    }

    /// sphinx's fork keeps case and treats `.`/`_` as identifier
    /// characters, which is why `envvar-HOME_A` survives where docutils'
    /// `make_id` would flatten it to `envvar-home-a`.
    #[test]
    fn sphinx_make_id_keeps_case_dots_and_underscores() {
        assert_eq!(sphinx_make_id("envvar-HOME_A"), "envvar-HOME_A");
        assert_eq!(sphinx_make_id("confval-my_setting"), "confval-my_setting");
        assert_eq!(sphinx_make_id("a.b.C"), "a.b.C");
        // `[^a-zA-Z0-9._]+` collapses to a single '-'.
        assert_eq!(
            sphinx_make_id("cmdoption-myprog---verbose"),
            "cmdoption-myprog-verbose"
        );
        assert_eq!(
            sphinx_make_id("term-source directory"),
            "term-source-directory"
        );
        // `^[-0-9._]+` and `-+$` are stripped; docutils strips only `[-0-9]+`.
        assert_eq!(sphinx_make_id("._-1abc--"), "abc");
        assert_eq!(sphinx_make_id("Überblick"), "Uberblick");
        assert_eq!(sphinx_make_id("!!!"), "");
    }

    #[test]
    fn state_sphinx_make_id_falls_back_to_a_per_prefix_serial() {
        let mut state = DocumentState::default();
        assert_eq!(
            state.sphinx_make_id("envvar", "HOME").unwrap(),
            "envvar-HOME"
        );
        // Not registered until `IdAllocator::register`, so the same call
        // repeats.
        assert_eq!(
            state.sphinx_make_id("envvar", "HOME").unwrap(),
            "envvar-HOME"
        );
        state.ids.register("envvar-HOME", None);
        assert_eq!(state.sphinx_make_id("envvar", "HOME").unwrap(), "envvar-0");
        state.ids.register("envvar-0", None);
        assert_eq!(state.sphinx_make_id("envvar", "HOME").unwrap(), "envvar-1");
        // A term that collapses to the prefix itself is "not good to
        // generate a node_id" and goes straight to the serial; the counter
        // is per prefix.
        assert_eq!(
            state.sphinx_make_id("cmdoption", "!!!").unwrap(),
            "cmdoption-0"
        );
    }

    /// The empty-prefix regime the py domain's `make_id(env, doc, '',
    /// fullname)` calls hit (research spec [PY §1.5]): the candidate is the
    /// bare `_make_id(term)` — dots and capitals survive, so the id IS the
    /// fullname — and the serial fallback switches to `id{n}` starting at
    /// `id0` (probe `duplicate_functions`: second `dup` gets `id0`).
    #[test]
    fn state_sphinx_make_id_empty_prefix_keeps_fullname_and_serials_as_id_n() {
        let mut state = DocumentState::default();
        assert_eq!(
            state.sphinx_make_id("", "mymod.C.meth").unwrap(),
            "mymod.C.meth"
        );
        state.ids.register("mymod.C.meth", None);
        assert_eq!(state.sphinx_make_id("", "mymod.C.meth").unwrap(), "id0");
        state.ids.register("id0", None);
        assert_eq!(state.sphinx_make_id("", "mymod.C.meth").unwrap(), "id1");
        // A term whose hash is empty goes straight to the serial; the
        // counter is shared per prefix ('' here), not per term.
        state.ids.register("id1", None);
        assert_eq!(state.sphinx_make_id("", "!!!").unwrap(), "id2");
        // Empty term likewise.
        state.ids.register("id2", None);
        assert_eq!(state.sphinx_make_id("", "").unwrap(), "id3");
    }

    /// Sphinx's `make_id` formats `prefix + '-%s'` with Python's `%`
    /// (`SP/sphinx/util/nodes.py:619-635`), with the term for the candidate
    /// and with the serial for the fallback: a doubled `%` in the prefix is
    /// one `%`, which the candidate's `_make_id` makes a hyphen of and the
    /// fallback keeps, the serial counted under the prefix as written; a
    /// `%` in the term is data; any other `%` in the prefix raises what
    /// Python raises.
    //
    // oracle: `sphinx.util.nodes.make_id` of Sphinx 9.1.0 on CPython 3.12.2
    //   over a stub environment and document, each id registered
    //   (scratchpad/t18c/fix1/makeid.py).
    #[test]
    fn state_sphinx_make_id_formats_its_prefix_with_python_percent() {
        let mut state = DocumentState::default();
        for (prefix, term, id) in [
            ("grammar-token-p%%q", "a", "grammar-token-p-q-a"),
            ("grammar-token-p%%q", "a", "grammar-token-p%q-0"),
            ("grammar-token-p%%q", "a", "grammar-token-p%q-1"),
            ("cmdoption-p%%q-arg", "x", "cmdoption-p-q-arg-x"),
            ("cmdoption-p%%q-arg", "x", "cmdoption-p%q-arg-0"),
            ("cmdoption-p%%q-arg", "", "cmdoption-p%q-arg-1"),
            ("grammar-token-g", "a%b", "grammar-token-g-a-b"),
            ("grammar-token-g", "a%%b", "grammar-token-g-0"),
        ] {
            let made = state.sphinx_make_id(prefix, term).unwrap();
            assert_eq!(made, id, "{prefix:?} {term:?}");
            state.ids.register(&made, None);
        }
        let not_enough = "TypeError: not enough arguments for format string";
        for (prefix, term, raised) in [
            (
                "grammar-token-100%",
                "a",
                "ValueError: unsupported format character '%' (0x25) at index 19",
            ),
            (
                "grammar-token-a%b",
                "a",
                "ValueError: unsupported format character 'b' (0x62) at index 16",
            ),
            ("grammar-token-x%sy", "a", not_enough),
            (
                "cmdoption-50%",
                "-a",
                "ValueError: unsupported format character '%' (0x25) at index 14",
            ),
            ("cmdoption-p%-arg", "x", not_enough),
            (
                "grammar-token-%d",
                "a",
                "TypeError: %d format: a real number is required, not str",
            ),
            (
                "grammar-token-%(x)s",
                "a",
                "TypeError: format requires a mapping",
            ),
            ("grammar-token-%*d", "a", "TypeError: * wants int"),
            ("grammar-token-%c", "a", not_enough),
            (
                "grammar-token-%c",
                "ab",
                "TypeError: %c requires int or char",
            ),
            (
                "grammar-token-\u{e9}%\u{fc}",
                "a",
                "ValueError: unsupported format character '?' (0xfc) at index 16",
            ),
            // An empty term formats only the serial, an `int` in Python and
            // its `str()` here ([`id_format`]): these raise as Python does,
            // where under `cmdoption-%d-arg` or `cmdoption-%*d` Python
            // raises `not enough arguments` and the port what a `str` gets.
            ("cmdoption-50%-arg", "", not_enough),
            ("cmdoption-%s-arg", "", not_enough),
            ("cmdoption-%c", "", not_enough),
        ] {
            let crash = state.sphinx_make_id(prefix, term).unwrap_err();
            assert_eq!(crash.to_string(), raised, "{prefix:?} {term:?}");
        }
    }

    /// A `Duplicate ID` record no node completes, its holder in no tree, no
    /// detached subtree and no subtree the parse dropped, leaves the log
    /// rather than print the text it was logged with, which lacks the
    /// holder's start tag ([`DocumentState::spell_duplicate_ids`]). With
    /// two such records among spelled ones, the spelled records before,
    /// between and after them stay, in order, each with its own text.
    #[test]
    fn an_unspelled_duplicate_id_leaves_the_log() {
        let mut state = DocumentState::default();
        let mut root = Node::elem(kinds::DOCUMENT, Span::ZERO);
        // `a`, `c` and `e` are held by targets the tree keeps; `index-0`
        // and `index-1` by nodes the parse kept nowhere.
        for (line, id, kept) in [
            (3, "a", true),
            (5, "index-0", false),
            (7, "c", true),
            (9, "index-1", false),
            (11, "e", true),
        ] {
            if kept {
                let mut holder = Node::elem(kinds::TARGET, Span::ZERO);
                holder.attrs.ids.push(id.into());
                holder.attrs.names.push(id.into());
                state.set_id(&mut holder);
                root.children.push(holder);
            } else {
                assert!(state.ids.register(id, None));
            }
            let mut target = Node::elem(kinds::TARGET, Span::ZERO);
            target.attrs.ids.push(id.into());
            state.set_id_at(&mut target, DocLoc::at(0, line));
        }
        assert_eq!(state.log.len(), 5);
        state.spell_duplicate_ids(&root);
        let texts: Vec<&str> = state
            .log
            .iter()
            .map(|record| match record {
                LogRecord::Reporter { text, .. } => text.as_str(),
                LogRecord::Logger { .. } => panic!("a logger record in the parse log"),
            })
            .collect();
        assert_eq!(
            texts,
            [
                r#"Duplicate ID: "a" used by <target ids="a" names="a"> and <target ids="a">"#,
                r#"Duplicate ID: "c" used by <target ids="c" names="c"> and <target ids="c">"#,
                r#"Duplicate ID: "e" used by <target ids="e" names="e"> and <target ids="e">"#,
            ]
        );
    }

    #[test]
    fn name_normalization() {
        assert_eq!(
            fully_normalize_name("My  Phrase   Target"),
            "my phrase target"
        );
        assert_eq!(fully_normalize_name("Hello World!"), "hello world!");
        assert_eq!(fully_normalize_name("Überblick"), "überblick");
        assert_eq!(whitespace_normalize_name("A  B"), "A B");
    }

    #[test]
    fn note_implicit_target_assigns_ids_and_handles_implicit_duplicates() {
        let mut state = DocumentState::default();
        let mut s1 = Node::elem(kinds::SECTION, Span::ZERO);
        s1.attrs.names.push("duplicate".into());
        assert!(state
            .note_implicit_target(&mut s1, DocLoc::at(0, 3))
            .is_empty());
        assert_eq!(s1.attrs.ids, vec!["duplicate"]);

        let mut s2 = Node::elem(kinds::SECTION, Span::ZERO);
        s2.attrs.names.push("duplicate".into());
        let reported = state.note_implicit_target(&mut s2, DocLoc::at(0, 7));
        let [msg] = reported.as_slice() else {
            panic!("one INFO, got {reported:?}");
        };
        assert_eq!(s2.attrs.ids, vec!["id1"]);
        assert!(s2.attrs.names.is_empty());
        assert_eq!(s2.attrs.dupnames, vec!["duplicate"]);
        assert_eq!(msg.get("type"), Some(&AttrValue::Str("INFO".into())));
        assert_eq!(msg.get("line"), Some(&AttrValue::Int(7)));
        assert_eq!(msg.attrs.backrefs, vec!["id1"]);

        // The FIRST node's fixup is deferred (it lives in the tree):
        let fixups = std::mem::take(&mut state.parse.dupname_fixups);
        assert_eq!(
            fixups,
            vec![DupnameFixup {
                name: "duplicate".into(),
                node_id: "duplicate".into()
            }]
        );
        let mut root = Node::elem(kinds::DOCUMENT, Span::ZERO);
        root.children.push(s1);
        apply_dupname_fixups(&mut root, &mut [], &fixups);
        let s1 = &root.children[0];
        assert!(s1.attrs.names.is_empty());
        assert_eq!(s1.attrs.dupnames, vec!["duplicate"]);
        assert_eq!(s1.attrs.ids, vec!["duplicate"]); // keeps its id
    }

    #[test]
    fn note_implicit_target_gives_unmakeable_names_auto_ids() {
        let mut state = DocumentState::default();
        for (i, title) in ["!!!", "123", "..."].iter().enumerate() {
            let mut s = Node::elem(kinds::SECTION, Span::ZERO);
            s.attrs.names.push(fully_normalize_name(title));
            state.note_implicit_target(&mut s, DocLoc::at(0, 1));
            assert_eq!(s.attrs.ids, vec![format!("id{}", i + 1)]);
            assert_eq!(s.attrs.names.len(), 1); // names kept, no collision
        }
    }

    /// docutils puts the new id in a duplicate's `backrefs` unless the
    /// node is a `target` with a `refuri` (`nodes.py:1974-1977`).
    #[test]
    fn explicit_duplicate_warning_backrefs_unless_a_target_has_a_refuri() {
        let target = |name: &str, refuri: Option<&str>| {
            let mut node = Node::elem(kinds::TARGET, Span::ZERO);
            node.attrs.names.push(name.into());
            if let Some(refuri) = refuri {
                node.set("refuri", AttrValue::Str(refuri.into()));
            }
            node
        };
        let mut state = DocumentState::default();
        let mut t1 = target("dup", Some("https://1/"));
        assert!(state
            .note_explicit_target(&mut t1, DocLoc::at(0, 1))
            .is_empty());
        let mut t2 = target("dup", Some("https://2/"));
        let reported = state.note_explicit_target(&mut t2, DocLoc::at(0, 3));
        let [msg] = reported.as_slice() else {
            panic!("one WARNING, got {reported:?}");
        };
        assert_eq!(msg.get("type"), Some(&AttrValue::Str("WARNING".into())));
        assert!(msg.attrs.backrefs.is_empty()); // external: no backrefs
        assert_eq!(t2.attrs.ids, vec!["id1"]);
        assert_eq!(t2.attrs.dupnames, vec!["dup"]);

        let mut state = DocumentState::default();
        let mut i1 = target("t", None);
        state.note_explicit_target(&mut i1, DocLoc::at(0, 1));
        let mut i2 = target("t", None);
        let reported = state.note_explicit_target(&mut i2, DocLoc::at(0, 5));
        let [msg] = reported.as_slice() else {
            panic!("one WARNING, got {reported:?}");
        };
        assert_eq!(msg.attrs.backrefs, vec!["id1"]); // internal: backrefs
    }

    /// docutils `dupname(node, name)` removes one occurrence of the name
    /// per call (`names.remove`) and raises `ValueError` once the node no
    /// longer carries it (`nodes.py:3036-3038`); `set_duplicate_name_id`
    /// makes its message after its `dupname`s (`nodes.py:1929-1990`). A
    /// node bound again, its names now holding a name twice or one it was
    /// bound by before, is the old node of its own duplicates, and loses
    /// the name at once, once per `dupname`, with no fixup: the first
    /// `dupname` that finds the name gone raises, and Sphinx 9.1.0 crashes
    /// there (decision 13), after the messages of the duplicates before
    /// it.
    //
    // oracle (docutils 0.22.4, the locked core profile): a `figure` with
    //   each `names` bound by `document.note_*_target(node, node)` in turn,
    //   the reporter's messages observed: `Duplicate explicit target name:
    //   "x".` (WARNING) then `ValueError`; `ValueError` alone; `Target name
    //   overrides implicit target name "x".` (INFO) then `ValueError`;
    //   that INFO, `names=['y']`, `dupnames=['x']`; that WARNING,
    //   `names=[]`, `dupnames=['x', 'x']`; that WARNING twice, then
    //   `ValueError`.
    #[test]
    fn a_node_bound_again_loses_one_occurrence_per_duplicate() {
        let bind = |steps: &[(bool, &[&str])]| {
            let mut state = DocumentState::default();
            let mut figure = Node::elem("figure", Span::ZERO);
            let mut messages = Vec::new();
            for (explicit, names) in steps {
                figure
                    .attrs
                    .names
                    .extend(names.iter().map(|name| name.to_string()));
                let reported = if *explicit {
                    state.note_explicit_target(&mut figure, DocLoc::at(0, 1))
                } else {
                    state.note_implicit_target(&mut figure, DocLoc::at(0, 1))
                };
                messages.extend(reported.iter().map(|message| {
                    let Some(AttrValue::Str(level)) = message.get("type") else {
                        panic!("a message has a type");
                    };
                    format!("{level}: {}", message.element_astext())
                }));
            }
            assert!(
                state.parse.dupname_fixups.is_empty(),
                "the old node is the node in hand"
            );
            let crash = state.crash.map(|crash| crash.to_string());
            (messages, crash, figure.attrs.names, figure.attrs.dupnames)
        };
        let crash = Some("ValueError: list.remove(x): x not in list".to_string());
        let (messages, raised, ..) = bind(&[(true, &["x"]), (true, &["x"])]);
        assert_eq!(
            (messages, raised),
            (
                vec!["WARNING: Duplicate explicit target name: \"x\".".to_string()],
                crash.clone()
            )
        );
        let (messages, raised, ..) = bind(&[(true, &["my fig"]), (true, &["other"])]);
        assert_eq!((messages, raised), (Vec::new(), crash.clone()));
        let overrides = "INFO: Target name overrides implicit target name \"x\".".to_string();
        let (messages, raised, ..) = bind(&[(false, &["x"]), (true, &["x"])]);
        assert_eq!((messages, raised), (vec![overrides.clone()], crash.clone()));
        assert_eq!(
            bind(&[(false, &["x"]), (true, &["y"])]),
            (
                vec![overrides],
                None,
                vec!["y".to_string()],
                vec!["x".to_string()]
            )
        );
        // A node first bound with a name twice is the old node of its own
        // second occurrence, and loses both.
        let duplicate = "WARNING: Duplicate explicit target name: \"x\".".to_string();
        assert_eq!(
            bind(&[(true, &["x", "x"])]),
            (
                vec![duplicate.clone()],
                None,
                Vec::new(),
                vec!["x".to_string(), "x".to_string()]
            )
        );
        let (messages, raised, ..) = bind(&[(true, &["x"]), (true, &["x", "x"])]);
        assert_eq!(
            (messages, raised),
            (vec![duplicate.clone(), duplicate], crash)
        );
    }

    /// docutils `set_id` on a node that already carries ids registers
    /// every one, allocates nothing and returns the last.
    #[test]
    fn set_id_on_a_node_with_ids_registers_them_and_returns_the_last() {
        let mut state = DocumentState::default();
        state.ids.enable_trace();
        let mut node = Node::elem(kinds::TARGET, Span::ZERO);
        node.attrs.ids = vec!["first".into(), "second".into()];
        assert_eq!(state.set_id(&mut node), "second");
        assert_eq!(node.attrs.ids, vec!["first", "second"]);
        assert!(state.ids.is_taken("first") && state.ids.is_taken("second"));
        assert!(state.ids.trace().is_empty());
        let mut fresh = Node::elem(kinds::PROBLEMATIC, Span::ZERO);
        assert_eq!(state.set_id(&mut fresh), "id1");
        assert_eq!(state.ids.trace().len(), 1);
    }
}
