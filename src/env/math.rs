//! The math domain (`SP/sphinx/domains/math.py`): its data in the build
//! environment ([`MathDomainData`], Sphinx's `env.domaindata['math']`),
//! the replay of the equation labels a document's parse registered
//! ([`process_doc`]) and what a reference to an equation resolves to
//! ([`resolve_xref`]), which the reference resolver builds its node from
//! ([`crate::env::resolve`]).
//!
//! Sphinx registers an equation's label with the domain while the math
//! directive runs, in the middle of the parse (`MathDirective.add_target`,
//! `SP/sphinx/directives/patches.py:177-200`). The parse here runs in
//! parallel, without the environment, so it records each registration with
//! the record seq it drew then ([`EquationRecord`]), and stage M replays the
//! records in sorted docname order: a label another equation already took
//! warns as Sphinx's parse warns, among the document's parse records.
//!
//! The three configuration values the resolution reads come from the
//! build configuration ([`MathConfig`]): `math_numfig`, `math_numsep` and
//! `math_eqref_format` (`SP/sphinx/config.py:283-285`); the directive's
//! `math_number_all` (`:282`) reaches the parse
//! ([`crate::rst::ReadConfig::math_number_all`]).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::diagnostics::{Category, Diagnostic};
use crate::doctree::ids::make_id;
use crate::env::BuildEnvironment;
use crate::pyformat::{self, FormatError, Value};
use crate::rst::{EquationRecord, LogLocation, SphinxCrash};

/// `env.domaindata['math']['objects']`
/// (`SP/sphinx/domains/math.py:50-54`, `equations`): an equation's label
/// -> the document it is in and its number there. Only looked up, never
/// walked, so its order is not kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MathDomainData {
    pub equations: BTreeMap<String, (String, u32)>,
}

impl MathDomainData {
    /// The assignment half of `note_equation` (`:69-81`): the label names
    /// `number` in `docname`. Returns the document of the equation that
    /// held the label before, the one the caller's duplicate warning
    /// names.
    pub fn note_equation(&mut self, docname: &str, label: &str, number: u32) -> Option<String> {
        self.equations
            .insert(label.to_string(), (docname.to_string(), number))
            .map(|(other, _)| other)
    }

    /// `MathDomain.clear_doc` (`:89-92`): the document's equations leave.
    pub fn clear_doc(&mut self, docname: &str) {
        self.equations.retain(|_, (doc, _)| doc != docname);
    }
}

/// Stage M's replay of the equation labels the parse of `docname`
/// registered (`records`, in parse order) with the math domain
/// (`note_equation`, `SP/sphinx/domains/math.py:69-81`): each label takes
/// the equation's document and number, and one the domain already held,
/// from this document or one merged before it, warns `duplicate label of
/// equation %s, other instance in %s`, naming the other document by its
/// name, `location=node`, the equation's own (`set_source_info` stamped it
/// with the directive's line before the registration), with
/// `type='ref', subtype='equation'`. Each warning is returned with the seq
/// the parse drew at the registration, which keys it among the parse's
/// records. Locations render against the document's source table
/// (`sources`) and the project's source directory ([`LogLocation::render`]).
pub fn process_doc(
    env: &mut BuildEnvironment,
    docname: &str,
    records: &[EquationRecord],
    sources: &[String],
    srcdir: &Path,
) -> Vec<(u32, Diagnostic)> {
    let mut warnings = Vec::new();
    for record in records {
        if let Some(other) = env
            .math
            .note_equation(docname, &record.label, record.number)
        {
            warnings.push((
                record.seq,
                LogLocation::node_warning(
                    sources,
                    srcdir,
                    record.source,
                    record.line,
                    format!(
                        "duplicate label of equation {}, other instance in {other}",
                        record.label
                    ),
                    Category::from_parts(Some("ref"), Some("equation")),
                ),
            ));
        }
    }
    warnings
}

/// The configuration values `MathDomain.resolve_xref` reads
/// (`SP/sphinx/config.py:283-285`), Sphinx's defaults unless the build's
/// configuration says otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MathConfig {
    /// `math_numfig` (default `True`): with `numfig`, an equation's number
    /// is the one the toctree's figure numbering gave its `displaymath`.
    pub numfig: bool,
    /// `math_numsep` (default `'.'`): what joins that number's last part
    /// to the rest.
    pub numsep: String,
    /// `math_eqref_format` (default `None`, which is `({number})`): the
    /// reference's text, the number formatted into it.
    pub eqref_format: Option<String>,
}

impl Default for MathConfig {
    fn default() -> Self {
        MathConfig {
            numfig: true,
            numsep: ".".to_string(),
            eqref_format: None,
        }
    }
}

impl From<&crate::config::BuildConfig> for MathConfig {
    fn from(config: &crate::config::BuildConfig) -> Self {
        MathConfig {
            numfig: config.math_numfig,
            numsep: config.math_numsep.clone(),
            eqref_format: config.math_eqref_format.clone(),
        }
    }
}

/// What a reference to an equation resolves to
/// ([`resolve_xref`]).
#[derive(Debug, PartialEq, Eq)]
pub struct EquationTarget<'e> {
    /// The document the equation is in.
    pub docname: &'e str,
    /// The id of the equation's target, `equation-<label>` as docutils'
    /// `make_id` spells it.
    pub node_id: String,
    /// The reference's text: the equation's number formatted into
    /// `math_eqref_format`.
    pub title: String,
    /// `Invalid math_eqref_format: KeyError(...)`, which Sphinx logs at
    /// the reference when the format names a field other than `number`;
    /// the text is then `(N)` with the equation's own number.
    pub warning: Option<String>,
}

/// `MathDomain.resolve_xref` (`SP/sphinx/domains/math.py:99-134`), for
/// both of the domain's roles, `eq` and `numref`: the equation `target`
/// labels, if any. Its number is the document's own count unless both
/// `numfig` and `math_numfig` are on, and then the number the toctree's
/// figure numbering gave its `displaymath` (`env.toc_fignumbers`), dotted,
/// its last dot `math_numsep`, or none for a document the numbering did
/// not reach. The text is that number in `math_eqref_format`.
///
/// Two inputs crash Sphinx 9.1.0 here (decision 13), which the build
/// fails with, located at the reference by the caller: a document the
/// numbering reached with no `displaymath` table, whose figures, tables or
/// code blocks it numbered while no numbered equation stands in it
/// (`KeyError: 'displaymath'`), and a `math_eqref_format` that
/// `str.format` raises anything but `KeyError` for
/// ([`crate::pyformat::format`]), `TypeError` included.
pub fn resolve_xref<'e>(
    env: &'e BuildEnvironment,
    numfig: bool,
    math: &MathConfig,
    target: &str,
) -> Result<Option<EquationTarget<'e>>, SphinxCrash> {
    let Some((docname, number)) = env.math.equations.get(target) else {
        return Ok(None);
    };
    let node_id = make_id(&format!("equation-{target}"));
    // `math_numsep.join(eqno.rsplit('.', 1))`.
    let eqno = if math.numfig && numfig {
        match env.toc_fignumbers.get(docname) {
            Some(figtypes) => {
                // `env.toc_fignumbers[docname]['displaymath']`.
                let Some(numbers) = figtypes.get("displaymath") else {
                    return Err(SphinxCrash::python(
                        "KeyError",
                        "'displaymath'".to_string(),
                        LogLocation::None,
                    ));
                };
                numbers
                    .get(&node_id)
                    .map(|numbers| {
                        let eqno = numbers
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(".");
                        match eqno.rsplit_once('.') {
                            Some((head, last)) => format!("{head}{}{last}", math.numsep),
                            None => eqno,
                        }
                    })
                    .unwrap_or_default()
            }
            None => String::new(),
        }
    } else {
        number.to_string()
    };
    // `(math_eqref_format or '({number})').format(number=eqno)`, and on
    // `KeyError` a warning and `'(%d)' % number`; whatever else it raises
    // is not caught. A value the port does not model reads as the
    // `KeyError` it always has (a divergence
    // `docs/IMPLEMENTATION_STATUS.md` lists).
    let format = math
        .eqref_format
        .as_deref()
        .filter(|format| !format.is_empty())
        .unwrap_or("({number})");
    let (title, warning) = match pyformat::format(format, &[("number", Value::Str(&eqno))]) {
        Ok(title) => (title, None),
        Err(FormatError::KeyError(key) | FormatError::NotModelled(key)) => (
            format!("({number})"),
            Some(format!(
                "Invalid math_eqref_format: KeyError({})",
                crate::utils::py_repr_str(&key)
            )),
        ),
        Err(FormatError::TypeError(crash) | FormatError::Crash(crash)) => return Err(crash),
    };
    Ok(Some(EquationTarget {
        docname,
        node_id,
        title,
        warning,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transforms::test_support::{merge_project, resolved};

    const EMPHASIS: &str = "WARNING: Inline emphasis start-string without end-string. [docutils]";

    /// A math directive's label registers the equation with the math
    /// domain while the document is parsed (`MathDirective.add_target`,
    /// `SP/sphinx/directives/patches.py:177-200`), and `:eq:` resolves to
    /// it through the domain (`MathDomain.resolve_xref`,
    /// `SP/sphinx/domains/math.py:99-134`): a reference to the equation's
    /// `equation-<label>` target whose text is its number, `(N)`, from
    /// this document or another. `docutils-0514` labels its equation with
    /// `:name:`, which also makes `my eq` an anonymous std label; a target
    /// no directive labelled is `equation not found` (`dangling_warnings`,
    /// `:55-57`), `[ref.eq]`, at the reference's line, for each of
    /// `sphinx_read-0335`'s three. Probed on Sphinx 9.1.0 (each project's
    /// resolved doctree and warning stream).
    #[test]
    fn math_labels_register_and_eq_resolves() {
        let project = merge_project(&[(
            "index",
            ".. math::\n   :class: eq\n   :name: my eq\n\n   x^2\n\nSee :eq:`my eq`.\n",
        )]);
        assert_eq!(
            project.env.std.anonlabels.get("my eq"),
            Some(&("index".to_string(), "my-eq".to_string()))
        );
        let index = resolved(&project, "index");
        assert_eq!(
            (index.body, index.warnings),
            (
                "    <target refid=\"equation-my-eq\">\n    \
                 <math_block classes=\"eq\" docname=\"index\" ids=\"my-eq equation-my-eq\" \
                 label=\"my eq\" names=\"my\\ eq\" no-wrap=\"0\" nowrap=\"0\" number=\"1\" \
                 xml:space=\"preserve\">\n        x^2\n    <paragraph>\n        See \n        \
                 <reference internal=\"1\" refid=\"equation-my-eq\">\n            (1)\n        .\n"
                    .to_string(),
                Vec::new()
            )
        );

        let project = merge_project(&[
            ("a", "A\n=\n\n.. math:: x\n   :label: ea\n"),
            ("index", "See :eq:`ea`.\n"),
        ]);
        assert_eq!(
            resolved(&project, "index").body,
            "    <paragraph>\n        See \n        \
             <reference internal=\"1\" refuri=\"#equation-ea\">\n            (1)\n        .\n"
        );

        let project = merge_project(&[(
            "index",
            "See :eq:`euler` and :eq:`the one <euler>` and :eq:`a  b` here.\n",
        )]);
        let index = resolved(&project, "index");
        // A math reference is the math domain's, not a cross-domain one.
        assert_eq!(index.unresolvable, 0);
        assert_eq!(
            index.warnings,
            [
                "<SRCDIR>/index.rst:1: WARNING: equation not found: euler [ref.eq]",
                "<SRCDIR>/index.rst:1: WARNING: equation not found: euler [ref.eq]",
                "<SRCDIR>/index.rst:1: WARNING: equation not found: a b [ref.eq]",
            ]
        );
        assert_eq!(
            index.body,
            "    <paragraph>\n        See \n        <literal classes=\"xref eq\">\n            \
             euler\n         and \n        <literal classes=\"xref eq\">\n            the one\n         \
             and \n        <literal classes=\"xref eq\">\n            a  b\n         here.\n"
        );
    }

    /// The math domain registers an equation label while the directive
    /// runs (`note_equation`, `SP/sphinx/domains/math.py:69-81`), so a
    /// label that an earlier document, or an earlier equation of this one,
    /// already took warns as the parse goes, `location=node`, naming the
    /// other document by its name: the warning is a parse record and
    /// prints among the document's parse records, keyed `(0, 0, seq)`. In
    /// one document, docutils then reports the target's `Duplicate ID`, at
    /// the top-level state machine's line (`document.set_id`,
    /// `SP/docutils/nodes.py:1832-1843`). Probed on Sphinx 9.1.0 (both
    /// projects' warning streams).
    #[test]
    fn duplicate_equation_label_keeps_parse_order() {
        let project = merge_project(&[
            ("a", "A\n=\n\n.. math:: x\n   :label: e1\n"),
            (
                "b",
                "B\n=\n\nPara *b.\n\n.. math:: y\n   :label: e1\n\nMore *b.\n",
            ),
        ]);
        assert_eq!(
            project.records,
            [
                format!("<SRCDIR>/b.rst:4: {EMPHASIS}"),
                "<SRCDIR>/b.rst:6: WARNING: duplicate label of equation e1, other instance in \
                 a [ref.equation]"
                    .to_string(),
                format!("<SRCDIR>/b.rst:9: {EMPHASIS}"),
            ]
        );

        let project = merge_project(&[(
            "index",
            "Title\n=====\n\nPara *a.\n\n.. math:: x\n   :label: e1\n\n.. math:: y\n   \
             :label: e1\n\nPara *b.\n",
        )]);
        assert_eq!(
            project.records,
            [
                format!("<SRCDIR>/index.rst:4: {EMPHASIS}"),
                "<SRCDIR>/index.rst:9: WARNING: duplicate label of equation e1, other \
                 instance in index [ref.equation]"
                    .to_string(),
                "<SRCDIR>/index.rst:8: ERROR: Duplicate ID: \"equation-e1\" used by <target \
                 ids=\"equation-e1\"> and <target ids=\"equation-e1\"> [docutils]"
                    .to_string(),
                format!("<SRCDIR>/index.rst:12: {EMPHASIS}"),
            ]
        );
    }

    /// An empty `:label:` names the equation `<docname>:<n>`, from a serial
    /// of its own, while its number counts every labelled equation of the
    /// document (`MathDirective.add_target`,
    /// `SP/sphinx/directives/patches.py:177-194`). `:any:` reaches the
    /// citation and math domains after the std one, in `domains.sorted()`
    /// order (`ReferencesResolver._resolve_pending_any_xref`), each under
    /// the role its `resolve_any_xref` reports: `'ref'` for a citation,
    /// whose winning content node takes `ref ref` as classes, and `'eq'`
    /// for an equation, so a target both name warns and takes the
    /// citation. Probed on Sphinx 9.1.0 (this document's resolved doctree
    /// and warning stream).
    #[test]
    fn empty_labels_number_and_any_reaches_both_domains() {
        let project = merge_project(&[(
            "index",
            "See :any:`CIT`, :any:`e1` and :any:`both`.\n\n.. [CIT] A citation.\n\n\
             .. [both] Another.\n\n.. math:: x\n   :label: e1\n\n.. math::\n   :label: both\n\n   \
             y\n\n.. math::\n   :label:\n\n   z\n\nSee :eq:`index:0`.\n",
        )]);
        let index = resolved(&project, "index");
        assert_eq!(
            index.body,
            "    <paragraph>\n        See \n        <reference internal=\"1\" refid=\"cit\">\n            \
             <literal classes=\"xref any ref ref\">\n                CIT\n        , \n        \
             <reference internal=\"1\" refid=\"equation-e1\">\n            (1)\n         and \n        \
             <reference internal=\"1\" refid=\"both\">\n            \
             <literal classes=\"xref any ref ref\">\n                both\n        .\n    \
             <citation docname=\"index\" ids=\"cit\" names=\"cit\">\n        \
             <label support_smartquotes=\"0\">\n            CIT\n        <paragraph>\n            \
             A citation.\n    <citation docname=\"index\" ids=\"both\" names=\"both\">\n        \
             <label support_smartquotes=\"0\">\n            both\n        <paragraph>\n            \
             Another.\n    <target refid=\"equation-e1\">\n    <math_block docname=\"index\" \
             ids=\"equation-e1\" label=\"e1\" no-wrap=\"0\" nowrap=\"0\" number=\"1\" \
             xml:space=\"preserve\">\n        x\n        \n    <target refid=\"equation-both\">\n    \
             <math_block docname=\"index\" ids=\"equation-both\" label=\"both\" no-wrap=\"0\" \
             nowrap=\"0\" number=\"2\" xml:space=\"preserve\">\n        y\n    \
             <target refid=\"equation-index-0\">\n    <math_block docname=\"index\" \
             ids=\"equation-index-0\" label=\"index:0\" no-wrap=\"0\" nowrap=\"0\" number=\"3\" \
             xml:space=\"preserve\">\n        z\n    <paragraph>\n        See \n        \
             <reference internal=\"1\" refid=\"equation-index-0\">\n            (3)\n        .\n"
        );
        assert_eq!(
            index.warnings,
            [
                "<SRCDIR>/index.rst:1: WARNING: more than one target found for 'any' \
                 cross-reference 'both': could be :ref:`both` or :eq:`(2)` [ref.any]"
            ]
        );
    }

    /// The domain's data: a label names the last equation noted under it,
    /// and a document's equations leave with it
    /// (`SP/sphinx/domains/math.py:69-92`).
    #[test]
    fn equations_follow_the_last_registration_and_leave_with_their_document() {
        let mut math = MathDomainData::default();
        assert_eq!(math.note_equation("a", "e1", 1), None);
        assert_eq!(math.note_equation("a", "e2", 2), None);
        assert_eq!(math.note_equation("b", "e1", 1), Some("a".to_string()));
        assert_eq!(math.equations.get("e1"), Some(&("b".to_string(), 1)));
        math.clear_doc("a");
        assert_eq!(
            math.equations.into_iter().collect::<Vec<_>>(),
            [("e1".to_string(), ("b".to_string(), 1))]
        );
    }

    /// The configuration values `MathDomain.resolve_xref` reads
    /// ([`MathConfig`]): with `numfig` and `math_numfig` both on, the
    /// toctree's number joined by `math_numsep` at its last dot, else the
    /// document's own count; the text `math_eqref_format`, whose field
    /// other than `number` is a `KeyError` that logs `Invalid
    /// math_eqref_format` and falls back to `(N)`. Probed on Sphinx 9.1.0
    /// (a numbered toctree over a document whose labelled equation is its
    /// first, `(1)` and `(1.1)` by default).
    #[test]
    fn math_configuration_shapes_the_equation_reference() {
        let mut env = BuildEnvironment::default();
        env.math.note_equation("a", "why", 1);
        env.toc_fignumbers.insert(
            "a".to_string(),
            BTreeMap::from([(
                "displaymath".to_string(),
                BTreeMap::from([("equation-why".to_string(), vec![1, 1])]),
            )]),
        );
        let reference = |numfig: bool, math: MathConfig| {
            let target = resolve_xref(&env, numfig, &math, "why")
                .expect("the reference does not crash")
                .expect("the label resolves");
            (target.title, target.warning)
        };
        let config = |numfig: bool, numsep: &str, eqref_format: Option<&str>| MathConfig {
            numfig,
            numsep: numsep.to_string(),
            eqref_format: eqref_format.map(str::to_string),
        };
        assert_eq!(
            reference(false, MathConfig::default()),
            ("(1)".to_string(), None)
        );
        assert_eq!(
            reference(true, MathConfig::default()),
            ("(1.1)".to_string(), None)
        );
        assert_eq!(
            reference(true, config(true, "-", None)),
            ("(1-1)".to_string(), None)
        );
        assert_eq!(
            reference(true, config(false, ".", None)),
            ("(1)".to_string(), None)
        );
        assert_eq!(
            reference(false, config(true, ".", Some("Eq. {number}"))),
            ("Eq. 1".to_string(), None)
        );
        assert_eq!(
            reference(false, config(true, ".", Some("Eq {foo}"))),
            (
                "(1)".to_string(),
                Some("Invalid math_eqref_format: KeyError('foo')".to_string())
            )
        );
        // `str.format` reads `{{` and `}}` as a literal brace.
        assert_eq!(
            reference(false, config(true, ".", Some("{{Eq}} {number}"))),
            ("{Eq} 1".to_string(), None)
        );
        assert_eq!(
            reference(false, config(true, ".", Some("{{{number}}} and }}"))),
            ("{1} and }".to_string(), None)
        );
        // The rest of a field is looked up on the number's string: an index
        // of digits is its character, and a name in brackets the
        // `TypeError` that `MathDomain` does not catch (decision 13, as
        // the other exceptions but `KeyError`; probed on Sphinx 9.1.0,
        // `a_format_field_indexes_a_string_as_python_does`,
        // `invalid_new_style_format_exits_two`).
        assert_eq!(
            reference(false, config(true, ".", Some("Eq {number[0]}"))),
            ("Eq 1".to_string(), None)
        );
        // Digits of any script (ARABIC-INDIC DIGIT ZERO) too, which Python
        // reads as decimal digits (probed on Sphinx 9.1.0: `Eq 1`, no
        // record).
        for format in ["Eq {number[\u{660}]}", "Eq {number[0\u{660}]}"] {
            assert_eq!(
                reference(false, config(true, ".", Some(format))),
                ("Eq 1".to_string(), None),
                "{format}"
            );
        }
        assert_eq!(
            resolve_xref(
                &env,
                false,
                &config(true, ".", Some("Eq {number[x]}")),
                "why"
            ),
            Err(SphinxCrash::python(
                "TypeError",
                "string indices must be integers, not 'str'".to_string(),
                LogLocation::None
            ))
        );
        // The value of an attribute the number's string has is not
        // modelled (`FormatError::NotModelled`, a divergence
        // `docs/IMPLEMENTATION_STATUS.md` lists): the warning of the
        // `KeyError` it stands in for, and `(N)`, where
        // Sphinx 9.1.0 renders the bound method's text (probed: exit 0, no
        // record).
        assert_eq!(
            reference(false, config(true, ".", Some("{number.upper}"))),
            (
                "(1)".to_string(),
                Some("Invalid math_eqref_format: KeyError('number.upper')".to_string())
            )
        );
    }

    /// `MathDomain.resolve_any_xref` is the domain's `resolve_xref`
    /// (`SP/sphinx/domains/math.py:136-150`), and the self-referential
    /// retry of `intersphinx_resolve_self` calls the domain again
    /// (`SP/sphinx/transforms/post_transforms/__init__.py:140-155`). A
    /// `math_eqref_format` the number cannot fill warns `Invalid
    /// math_eqref_format` at the reference, and the reference still links
    /// to the equation as `(N)`: under `:any:` and after the retry, as
    /// under `:eq:`. Probed on Sphinx 9.1.0 (each project's resolved
    /// doctree and warning stream; the second loads intersphinx with
    /// `intersphinx_resolve_self = 'self'`).
    #[test]
    fn an_unfillable_eqref_format_warns_and_resolves_any_and_the_retry() {
        let math = MathConfig {
            eqref_format: Some("{foo} {number}".to_string()),
            ..MathConfig::default()
        };
        let resolve_self = crate::intersphinx::Intersphinx {
            resolve_self: "self".to_string(),
            ..crate::intersphinx::Intersphinx::default()
        };
        for (line, intersphinx) in [
            (
                "See :eq:`why` and :any:`why`.",
                crate::intersphinx::Intersphinx::default(),
            ),
            ("Self :eq:`self:why` and :any:`self:why`.", resolve_self),
        ] {
            let project = merge_project(&[(
                "index",
                &format!("Title\n=====\n\n.. math:: x^2\n   :label: why\n\n{line}\n"),
            )]);
            let index = crate::transforms::test_support::resolved_with(
                &project,
                "index",
                math.clone(),
                &intersphinx,
            );
            let word = line.split(' ').next().unwrap_or_default();
            assert_eq!(
                index.body,
                format!(
                    "    <section ids=\"title\" names=\"title\">\n        <title>\n            \
                     Title\n        <target refid=\"equation-why\">\n        <math_block \
                     docname=\"index\" ids=\"equation-why\" label=\"why\" no-wrap=\"0\" \
                     nowrap=\"0\" number=\"1\" xml:space=\"preserve\">\n            x^2\n            \
                     \n        <paragraph>\n            {word} \n            <reference \
                     internal=\"1\" refid=\"equation-why\">\n                (1)\n             \
                     and \n            <reference internal=\"1\" refid=\"equation-why\">\n                \
                     (1)\n            .\n"
                ),
                "{line}"
            );
            assert_eq!(
                index.warnings,
                [
                    "<SRCDIR>/index.rst:7: WARNING: Invalid math_eqref_format: KeyError('foo')",
                    "<SRCDIR>/index.rst:7: WARNING: Invalid math_eqref_format: KeyError('foo')",
                ],
                "{line}"
            );
        }
    }

    /// Under `numfig`, a `:name:`d equation's reference renders `()`:
    /// `TocTreeCollector` numbers a `math_block` under its first id, the
    /// name's (`myeq`), while `MathDomain.resolve_xref` looks the number
    /// up under `equation-<label>` (`SP/sphinx/domains/math.py:99-134`)
    /// and finds none. An equation with a label alone is numbered under
    /// that id, `(1.2)` in the second equation of the first document of a
    /// numbered toctree. Probed on Sphinx 9.1.0 (the rendered references
    /// of this project's `a.html`: `S/t19b10/item6-math-name.out`).
    #[test]
    fn a_named_equation_has_no_number_under_numfig() {
        let mut project = merge_project(&[
            (
                "index",
                "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   a\n",
            ),
            (
                "a",
                "A\n=\n\n.. math:: x\n   :label: why\n   :name: myeq\n\n\
                 .. math:: y\n   :label: plain\n\nSee :eq:`why` and :eq:`plain`.\n",
            ),
        ]);
        project.env.root_doc = "index".to_string();
        let doctrees: BTreeMap<String, crate::doctree::Doctree> =
            project.doctrees.iter().cloned().collect();
        let load = |docname: &str| doctrees.get(docname).map(std::borrow::Cow::Borrowed);
        crate::env::numbers::assign_section_numbers(&mut project.env, &load);
        crate::env::numbers::assign_figure_numbers(&mut project.env, true, 1, &load);
        let title = |label: &str| {
            resolve_xref(&project.env, true, &MathConfig::default(), label)
                .expect("the reference does not crash")
                .expect("the label resolves")
                .title
        };
        assert_eq!(
            project.env.toc_fignumbers["a"]["displaymath"],
            BTreeMap::from([
                ("myeq".to_string(), vec![1, 1]),
                ("equation-plain".to_string(), vec![1, 2]),
            ])
        );
        assert_eq!(title("why"), "()");
        assert_eq!(title("plain"), "(1.2)");
    }
}
