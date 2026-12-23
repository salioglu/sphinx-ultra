//! The `isinstance` tests of the translator, by the node's kind: the
//! concrete classes of docutils 0.22.4 (`nodes.py`) and Sphinx 9.1.0
//! (`addnodes.py`) below each class.
//
// oracle: `S5b/plan5b2/probes/p02_kinds.out`, last lines.

/// `nodes.Sequential`.
pub(crate) fn is_sequential(kind: &str) -> bool {
    matches!(
        kind,
        "bullet_list" | "definition_list" | "enumerated_list" | "field_list" | "option_list"
    )
}

/// `nodes.Admonition`.
pub(crate) fn is_admonition(kind: &str) -> bool {
    matches!(
        kind,
        "admonition"
            | "attention"
            | "caution"
            | "danger"
            | "desc"
            | "error"
            | "hint"
            | "important"
            | "note"
            | "productionlist"
            | "seealso"
            | "tip"
            | "versionmodified"
            | "warning"
    )
}

/// `nodes.Invisible`.
#[allow(dead_code)] // 5b-T19
pub(crate) fn is_invisible(kind: &str) -> bool {
    matches!(
        kind,
        "comment" | "index" | "pending" | "substitution_definition" | "target"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // oracle: `S5b/plan5b2/probes/p02_kinds.out`, last lines.
    #[test]
    fn class_predicates() {
        type Predicate = fn(&str) -> bool;
        let rows: [(&str, Predicate, &[&str]); 3] = [
            (
                "is_sequential",
                is_sequential,
                &[
                    "bullet_list",
                    "definition_list",
                    "enumerated_list",
                    "field_list",
                    "option_list",
                ],
            ),
            (
                "is_admonition",
                is_admonition,
                &[
                    "admonition",
                    "attention",
                    "caution",
                    "danger",
                    "desc",
                    "error",
                    "hint",
                    "important",
                    "note",
                    "productionlist",
                    "seealso",
                    "tip",
                    "versionmodified",
                    "warning",
                ],
            ),
            (
                "is_invisible",
                is_invisible,
                &[
                    "comment",
                    "index",
                    "pending",
                    "substitution_definition",
                    "target",
                ],
            ),
        ];
        for (name, predicate, members) in rows {
            for kind in members {
                assert!(predicate(kind), "{name}({kind})");
            }
            for kind in [
                "paragraph",
                "section",
                "table",
                "docinfo",
                "raw",
                "system_message",
                "image",
                "#text",
            ] {
                assert!(!predicate(kind), "{name}({kind})");
            }
        }
    }
}
