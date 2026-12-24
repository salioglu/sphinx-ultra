//! Tables.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `SX`
//! `SP/sphinx/writers/html5.py`.

use super::inline::has_class;
use super::tag::Atts;
use super::{attrs, messages, Close, Translator};
use crate::doctree::{kinds, Node};
use crate::rst::SphinxCrash;

/// What the table visitors keep across nodes.
#[derive(Debug)]
pub(crate) struct State {
    /// One per open table, above a base level: Sphinx's `_table_row_indices`
    /// starts as `[0]` (`SX:64`).
    levels: Vec<Level>,
    /// docutils' `self.colspecs` (`B:1720`): the `colwidth` of each `colspec`
    /// of the tgroup being read.
    colspecs: Vec<i64>,
}

#[derive(Debug, Default)]
struct Level {
    /// The rows visited: `thead` and `tbody` share the count (`SX:971`).
    rows: u32,
    /// docutils' `tgroup.stubs` (`B:1721`, `:818`): one flag per `colspec`.
    stubs: Vec<bool>,
    /// docutils' `row.column` (`B:1001-1006`).
    column: usize,
}

impl Default for State {
    fn default() -> State {
        State {
            levels: vec![Level::default()],
            colspecs: Vec::new(),
        }
    }
}

impl State {
    fn top(&mut self) -> &mut Level {
        self.levels
            .last_mut()
            .expect("the base level is never popped")
    }
}

/// `SX:948-964`: the width is written as the source gives it.
pub(crate) fn visit_table<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.tables.levels.push(Level::default());
    let align = attrs::text(node, "align").unwrap_or("default");
    let class = format!("docutils align-{align}");
    let mut atts = Atts::new().class(&class);
    if let Some(width) = attrs::text(node, "width") {
        atts = atts.attr("style", format!("width: {width}"));
    }
    tr.starttag(node, "table", "\n", atts);
    Ok(Close::Table)
}

/// `SX:966-968`, `B:1678-1680`.
pub(crate) fn depart_table(tr: &mut Translator<'_>, _node: &Node) -> Result<(), SphinxCrash> {
    tr.tables.levels.pop();
    tr.body.push_str("</table>\n");
    messages::report_messages(tr, tr.parent().map(|parent| parent.kind));
    Ok(())
}

/// The end of [`super::core::table_caption`] (`SX:553-577`). Sphinx encodes
/// neither the id nor the icon of the permalink.
pub(crate) fn depart_caption(tr: &mut Translator<'_>, _node: &Node) -> Result<(), SphinxCrash> {
    tr.body.push_str("</span>");
    let config = tr.cx.config;
    let id = tr.parent().and_then(|table| table.attrs.ids.first());
    if let Some(id) = id.filter(|_| config.html_permalinks) {
        let icon = &config.html_permalinks_icon;
        tr.body.push_str(&format!(
            "<a class=\"headerlink\" href=\"#{id}\" title=\"Link to this table\">{icon}</a>"
        ));
    }
    tr.body.push_str("</caption>\n");
    Ok(())
}

/// `B:1719-1724`.
pub(crate) fn visit_tgroup<'t>(
    tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.tables.colspecs.clear();
    tr.tables.top().stubs.clear();
    Ok(Close::None)
}

/// `B:815-835`: the last `colspec` of a tgroup writes the column group.
pub(crate) fn visit_colspec<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    // `propwidth()` of a `colspec` without a width is 1.
    let colwidth = attrs::int(node, "colwidth").unwrap_or(1);
    tr.tables.colspecs.push(colwidth);
    tr.tables.top().stubs.push(attrs::flag(node, "stub"));
    let is_last = tr
        .next_sibling()
        .is_none_or(|next| next.kind != kinds::COLSPEC);
    let has_widths = tr.ancestor(2).is_some_and(|table| {
        has_class(table, "colwidths-given") && !has_class(table, "colwidths-auto")
    });
    if is_last && has_widths {
        column_group(tr)?;
    }
    Ok(Close::None)
}

/// docutils writes these tags with the `colspec` nodes, to which no producer
/// gives a class or an id.
fn column_group(tr: &mut Translator<'_>) -> Result<(), SphinxCrash> {
    let mut total = 0;
    for &colwidth in &tr.tables.colspecs {
        // `validate_colwidth`, `SP/docutils/nodes.py:3211-3212`. A source
        // reaches this: a grid may have a column of no characters, and
        // `100 // columns` is 0 for a `list-table` or a `csv-table` of more
        // than 100 columns without `:widths:`.
        if colwidth <= 0 {
            let message = format!("\"{colwidth}\" is no proportional measure.");
            return Err(tr.crash("ValueError", message));
        }
        total += i128::from(colwidth);
    }
    tr.body.push_str("<colgroup>\n");
    for &colwidth in &tr.tables.colspecs {
        let width = width_text(colwidth, total);
        tr.body
            .push_str(&format!("<col style=\"width: {width}\" />\n"));
    }
    tr.body.push_str("</colgroup>\n");
    Ok(())
}

/// Python's `f'{colwidth / total:.1%}'` (`B:832-834`), for a total up to
/// 2^53. Above it Python still rounds the quotient of the two integers once,
/// while the operands are rounded here first, which can decide a tie the
/// other way: for the widths 3941127265385527 and 5067163626924250 Sphinx
/// writes `43.7%` and `56.2%`, this function `43.8%` and `56.3%`.
pub(crate) fn width_text(colwidth: i64, total: i128) -> String {
    let ratio = colwidth as f64 / total as f64;
    format!("{:.1}%", ratio * 100.0)
}

/// `B:1726-1730`.
pub(crate) fn visit_thead<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "thead", "\n", Atts::new());
    Ok(Close::Tag("</thead>\n"))
}

/// `B:1695-1699`.
pub(crate) fn visit_tbody<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "tbody", "\n", Atts::new());
    Ok(Close::Tag("</tbody>\n"))
}

/// `SX:970-977`.
pub(crate) fn visit_row<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    let level = tr.tables.top();
    level.rows += 1;
    level.column = 0;
    let class = if level.rows % 2 == 0 {
        "row-even"
    } else {
        "row-odd"
    };
    tr.starttag(node, "tr", "", Atts::new().class(class));
    Ok(Close::Tag("</tr>\n"))
}

/// `B:991-1012`. A column past the last `colspec`, where docutils raises an
/// `IndexError`, is no stub; no producer builds such a row.
pub(crate) fn visit_entry<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let in_head = tr.ancestor(2).is_some_and(|part| part.kind == kinds::THEAD);
    let morerows = attrs::int(node, "morerows");
    let morecols = attrs::int(node, "morecols");

    let level = tr.tables.top();
    let is_stub = level.stubs.get(level.column).copied().unwrap_or(false);
    let more = morecols.map_or(0, |more| usize::try_from(more).unwrap_or(0));
    level.column = level.column.saturating_add(more).saturating_add(1);

    let mut classes = Vec::new();
    if in_head {
        classes.push("head");
    }
    if is_stub {
        classes.push("stub");
    }
    let (tag, close) = if classes.is_empty() {
        ("td", "</td>\n")
    } else {
        ("th", "</th>\n")
    };
    let mut atts = Atts::new().classes(&classes);
    if let Some(more) = morerows {
        atts = atts.attr("rowspan", more.saturating_add(1).to_string());
    }
    if let Some(more) = morecols {
        atts = atts.attr("colspan", more.saturating_add(1).to_string());
    }
    tr.starttag(node, tag, "", atts);
    Ok(Close::Tag(close))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{AttrValue, Span};
    use crate::html::translator::golden::{mismatches, translate_source, translate_tree};

    // oracle: `S5b/plan5b2/probes/p06_goldens.out`, "T22 tables": the built
    // snippet cases whose tree holds a kind of this file and otherwise only
    // kinds of `core.rs` and `inline.rs`.
    #[rustfmt::skip]
    const TABLE_CASES: [&str; 81] = [
        "core/docutils_snippets/docutils-0325", "core/docutils_snippets/docutils-0326",
        "core/docutils_snippets/docutils-0327", "core/docutils_snippets/docutils-0328",
        "core/docutils_snippets/docutils-0329", "core/docutils_snippets/docutils-0330",
        "core/docutils_snippets/docutils-0331", "core/docutils_snippets/docutils-0332",
        "core/docutils_snippets/docutils-0333", "core/docutils_snippets/docutils-0335",
        "core/docutils_snippets/docutils-0336", "core/docutils_snippets/docutils-0337",
        "core/docutils_snippets/docutils-0344", "core/docutils_snippets/docutils-0345",
        "core/docutils_snippets/docutils-0346", "core/docutils_snippets/docutils-0347",
        "core/docutils_snippets/docutils-0348", "core/docutils_snippets/docutils-0349",
        "core/docutils_snippets/docutils-0351", "core/docutils_snippets/docutils-0356",
        "core/docutils_snippets/docutils-0361", "core/docutils_snippets/docutils-0366",
        "core/docutils_snippets/docutils-0453", "core/docutils_snippets/docutils-0534",
        "core/docutils_snippets/docutils-0535", "core/docutils_snippets/docutils-0536",
        "core/docutils_snippets/docutils-0537", "core/docutils_snippets/docutils-0539",
        "core/docutils_snippets/docutils-0542", "core/docutils_snippets/docutils-0543",
        "core/docutils_snippets/docutils-0544", "core/docutils_snippets/docutils-0545",
        "core/docutils_snippets/docutils-0546", "core/docutils_snippets/docutils-0547",
        "core/docutils_snippets/docutils-0548", "core/docutils_snippets/docutils-0549",
        "core/docutils_snippets/docutils-0555", "core/docutils_snippets/docutils-0556",
        "core/docutils_snippets/docutils-0557", "core/docutils_snippets/docutils-0559",
        "core/docutils_snippets/docutils-0560", "core/docutils_snippets/docutils-0565",
        "core/docutils_snippets/docutils-0567", "core/docutils_snippets/docutils-0613",
        "core/docutils_snippets/docutils-0614", "core/docutils_snippets/docutils-0713",
        "core/docutils_snippets/docutils-0714", "core/docutils_snippets/docutils-0717",
        "core/docutils_snippets/docutils-0718", "core/docutils_snippets/docutils-0734",
        "core/docutils_snippets/docutils-0735", "core/docutils_snippets/docutils-0779",
        "core/docutils_snippets/docutils-0805", "core/docutils_snippets/docutils-0806",
        "core/sphinx_read_snippets/sphinx_read-0109", "core/sphinx_read_snippets/sphinx_read-0110",
        "core/sphinx_read_snippets/sphinx_read-0111", "core/sphinx_read_snippets/sphinx_read-0112",
        "core/sphinx_read_snippets/sphinx_read-0113", "core/sphinx_read_snippets/sphinx_read-0114",
        "core/sphinx_read_snippets/sphinx_read-0115", "core/sphinx_read_snippets/sphinx_read-0116",
        "core/sphinx_read_snippets/sphinx_read-0117", "core/sphinx_read_snippets/sphinx_read-0119",
        "core/sphinx_read_snippets/sphinx_read-0120", "core/sphinx_read_snippets/sphinx_read-0126",
        "core/sphinx_read_snippets/sphinx_read-0127", "core/sphinx_read_snippets/sphinx_read-0128",
        "core/sphinx_read_snippets/sphinx_read-0129", "core/sphinx_read_snippets/sphinx_read-0130",
        "core/sphinx_read_snippets/sphinx_read-0131", "core/sphinx_read_snippets/sphinx_read-0132",
        "core/sphinx_read_snippets/sphinx_read-0133", "core/sphinx_read_snippets/sphinx_read-0136",
        "core/sphinx_read_snippets/sphinx_read-0137", "core/sphinx_read_snippets/sphinx_read-0517",
        "core/sphinx_read_snippets/sphinx_read-0664", "core/sphinx_read_snippets/sphinx_read-0734",
        "core/sphinx_read_snippets/sphinx_read-0735", "core/sphinx_read_snippets/sphinx_read-0742",
        "core/sphinx_read_snippets/sphinx_read-0745",
    ];

    /// The cases that also hold a list or a block quote.
    const TABLE_CASES_WITH_LISTS: [&str; 8] = [
        "core/docutils_snippets/docutils-0334",
        "core/docutils_snippets/docutils-0342",
        "core/docutils_snippets/docutils-0343",
        "core/docutils_snippets/docutils-0358",
        "core/docutils_snippets/docutils-0558",
        "core/docutils_snippets/docutils-0609",
        "core/sphinx_read_snippets/sphinx_read-0118",
        "core/sphinx_read_snippets/sphinx_read-0125",
    ];

    /// The lines added to `conf.py`, the source and the body.
    //
    // oracle: `S5b/plan5b2/probes/p06_tables.out`, "the rows as one constant".
    #[rustfmt::skip]
    const ROWS: &[(&str, &str, &str)] = &[
        // plain grid table
        ("",
         "+---+---+\n| A | B |\n+---+---+\n| C | D |\n+---+---+\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>A</p></td>\n<td><p>B</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>C</p></td>\n<td><p>D</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // header row
        ("",
         "+----+----+\n| H1 | H2 |\n+====+====+\n| C  | D  |\n+----+----+\n",
         "<table class=\"docutils align-default\">\n<thead>\n<tr class=\"row-odd\"><th class=\"head\"><p>H1</p></th>\n<th class=\"head\"><p>H2</p></th>\n</tr>\n</thead>\n<tbody>\n<tr class=\"row-even\"><td><p>C</p></td>\n<td><p>D</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // table directive: title, widths list, align, width, class, name
        ("",
         ".. table:: Cap *em* & <x>\n   :widths: 30 70\n   :align: center\n   :width: 80%\n   :class: mytable other\n   :name: tbl-named\n\n   +----+----+\n   | H1 | H2 |\n   +====+====+\n   | C  | D  |\n   +----+----+\n",
         "<table class=\"mytable other docutils align-center\" id=\"tbl-named\" style=\"width: 80%\">\n<caption><span class=\"caption-text\">Cap <em>em</em> &amp; &lt;x&gt;</span><a class=\"headerlink\" href=\"#tbl-named\" title=\"Link to this table\">¶</a></caption>\n<colgroup>\n<col style=\"width: 30.0%\" />\n<col style=\"width: 70.0%\" />\n</colgroup>\n<thead>\n<tr class=\"row-odd\"><th class=\"head\"><p>H1</p></th>\n<th class=\"head\"><p>H2</p></th>\n</tr>\n</thead>\n<tbody>\n<tr class=\"row-even\"><td><p>C</p></td>\n<td><p>D</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // width without unit and with em
        ("",
         ".. table::\n   :width: 400\n\n   = =\n   a b\n   = =\n\n.. table::\n   :width: 10em\n\n   = =\n   a b\n   = =\n",
         "<table class=\"docutils align-default\" style=\"width: 400\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\" style=\"width: 10em\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // align left and right
        ("",
         ".. table::\n   :align: left\n\n   = =\n   a b\n   = =\n\n.. table::\n   :align: right\n\n   = =\n   a b\n   = =\n",
         "<table class=\"docutils align-left\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-right\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // rst-class with a language class and a colwidths class
        ("",
         ".. rst-class:: language-fr colwidths-given zebra\n\n+---+---+\n| A | B |\n+---+---+\n| C | D |\n+---+---+\n",
         "<table class=\"zebra docutils align-default\" lang=\"fr\">\n<colgroup>\n<col style=\"width: 50.0%\" />\n<col style=\"width: 50.0%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>A</p></td>\n<td><p>B</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>C</p></td>\n<td><p>D</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // table with two ids
        ("",
         ".. _t-a:\n.. _t-b:\n\n.. table:: Cap\n\n   = =\n   a b\n   = =\n",
         "<span id=\"t-b\"></span><span id=\"t-a\"></span><table class=\"docutils align-default\" id=\"id1\">\n<caption><span class=\"caption-text\">Cap</span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this table\">¶</a></caption>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // widths auto
        ("",
         ".. table::\n   :widths: auto\n\n   +---+---+\n   | A | B |\n   +---+---+\n   | C | D |\n   +---+---+\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>A</p></td>\n<td><p>B</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>C</p></td>\n<td><p>D</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // widths grid
        ("",
         ".. table::\n   :widths: grid\n\n   +---+------+\n   | A | B    |\n   +---+------+\n",
         "<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 33.3%\" />\n<col style=\"width: 66.7%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>A</p></td>\n<td><p>B</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // widths list that rounds half: 1 15, 3 13, 5 11, 1 31, 1 159
        ("",
         ".. table::\n   :widths: 1 15\n\n   = =\n   a b\n   = =\n\n.. table::\n   :widths: 3 13\n\n   = =\n   a b\n   = =\n\n.. table::\n   :widths: 5 11\n\n   = =\n   a b\n   = =\n\n.. table::\n   :widths: 1 31\n\n   = =\n   a b\n   = =\n\n.. table::\n   :widths: 1 159\n\n   = =\n   a b\n   = =\n\n",
         "<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 6.2%\" />\n<col style=\"width: 93.8%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 18.8%\" />\n<col style=\"width: 81.2%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 31.2%\" />\n<col style=\"width: 68.8%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 3.1%\" />\n<col style=\"width: 96.9%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 0.6%\" />\n<col style=\"width: 99.4%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // widths 1 2 and 1 1 1 and 1 999 and 1 1999
        ("",
         ".. table::\n   :widths: 1 2\n\n   = =\n   a b\n   = =\n\n.. table::\n   :widths: 1 1 1\n\n   = = =\n   a b c\n   = = =\n\n.. table::\n   :widths: 1 999\n\n   = =\n   a b\n   = =\n\n.. table::\n   :widths: 1 1999\n\n   = =\n   a b\n   = =\n",
         "<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 33.3%\" />\n<col style=\"width: 66.7%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 33.3%\" />\n<col style=\"width: 33.3%\" />\n<col style=\"width: 33.3%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n<td><p>c</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 0.1%\" />\n<col style=\"width: 99.9%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 0.1%\" />\n<col style=\"width: 100.0%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // class colwidths-auto wins over a widths list
        ("",
         ".. table::\n   :widths: 1 2\n   :class: colwidths-auto\n\n   = =\n   a b\n   = =\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // list-table: widths, header-rows, stub-columns
        ("",
         ".. list-table:: LT\n   :widths: 10 20 30\n   :header-rows: 1\n   :stub-columns: 1\n\n   * - H1\n     - H2\n     - H3\n   * - a\n     - b\n     - c\n   * - d\n     - e\n     - f\n",
         "<table class=\"docutils align-default\" id=\"id1\">\n<caption><span class=\"caption-text\">LT</span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this table\">¶</a></caption>\n<colgroup>\n<col style=\"width: 16.7%\" />\n<col style=\"width: 33.3%\" />\n<col style=\"width: 50.0%\" />\n</colgroup>\n<thead>\n<tr class=\"row-odd\"><th class=\"head stub\"><p>H1</p></th>\n<th class=\"head\"><p>H2</p></th>\n<th class=\"head\"><p>H3</p></th>\n</tr>\n</thead>\n<tbody>\n<tr class=\"row-even\"><th class=\"stub\"><p>a</p></th>\n<td><p>b</p></td>\n<td><p>c</p></td>\n</tr>\n<tr class=\"row-odd\"><th class=\"stub\"><p>d</p></th>\n<td><p>e</p></td>\n<td><p>f</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // list-table without widths
        ("",
         ".. list-table::\n\n   * - a\n     - b\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // csv-table: header, stub column, widths auto
        ("",
         ".. csv-table:: CSV\n   :header: \"x\", \"y\"\n   :stub-columns: 1\n   :widths: auto\n\n   \"a\", \"b\"\n   \"c\", \"d\"\n",
         "<table class=\"docutils align-default\" id=\"id1\">\n<caption><span class=\"caption-text\">CSV</span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this table\">¶</a></caption>\n<thead>\n<tr class=\"row-odd\"><th class=\"head stub\"><p>x</p></th>\n<th class=\"head\"><p>y</p></th>\n</tr>\n</thead>\n<tbody>\n<tr class=\"row-even\"><th class=\"stub\"><p>a</p></th>\n<td><p>b</p></td>\n</tr>\n<tr class=\"row-odd\"><th class=\"stub\"><p>c</p></th>\n<td><p>d</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // csv-table: widths list
        ("",
         ".. csv-table::\n   :widths: 1 3\n\n   a, b\n",
         "<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 25.0%\" />\n<col style=\"width: 75.0%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // spans
        ("",
         "+---+---+---+\n| a | b     |\n+   +---+---+\n|   | c | d |\n+---+---+---+\n| e         |\n+---+---+---+\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td rowspan=\"2\"><p>a</p></td>\n<td colspan=\"2\"><p>b</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>c</p></td>\n<td><p>d</p></td>\n</tr>\n<tr class=\"row-odd\"><td colspan=\"3\"><p>e</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // cells: empty, one paragraph, two paragraphs, a list
        ("",
         "+-----+-------+\n|     | one   |\n+-----+-------+\n| p1  | - a   |\n|     | - b   |\n| p2  |       |\n+-----+-------+\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td></td>\n<td><p>one</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>p1</p>\n<p>p2</p>\n</td>\n<td><ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n</td>\n</tr>\n</tbody>\n</table>\n"),
        // simple table with a multi-row head
        ("",
         "=== ===\n A   B\n C   D\n=== ===\n e   f\n g   h\n i   j\n=== ===\n",
         "<table class=\"docutils align-default\">\n<thead>\n<tr class=\"row-odd\"><th class=\"head\"><p>A</p></th>\n<th class=\"head\"><p>B</p></th>\n</tr>\n<tr class=\"row-even\"><th class=\"head\"><p>C</p></th>\n<th class=\"head\"><p>D</p></th>\n</tr>\n</thead>\n<tbody>\n<tr class=\"row-odd\"><td><p>e</p></td>\n<td><p>f</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>g</p></td>\n<td><p>h</p></td>\n</tr>\n<tr class=\"row-odd\"><td><p>i</p></td>\n<td><p>j</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // nested table restarts the row counter
        ("",
         "+-----------+---+\n| r1        | x |\n+-----------+---+\n| +---+---+ | y |\n| | a | b | |   |\n| +---+---+ |   |\n| | c | d | |   |\n| +---+---+ |   |\n+-----------+---+\n| r3        | z |\n+-----------+---+\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>r1</p></td>\n<td><p>x</p></td>\n</tr>\n<tr class=\"row-even\"><td><table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>c</p></td>\n<td><p>d</p></td>\n</tr>\n</tbody>\n</table>\n</td>\n<td><p>y</p></td>\n</tr>\n<tr class=\"row-odd\"><td><p>r3</p></td>\n<td><p>z</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // stub column with a spanning head
        ("",
         ".. list-table::\n   :header-rows: 2\n   :stub-columns: 2\n\n   * - a\n     - b\n     - c\n   * - d\n     - e\n     - f\n   * - g\n     - h\n     - i\n",
         "<table class=\"docutils align-default\">\n<thead>\n<tr class=\"row-odd\"><th class=\"head stub\"><p>a</p></th>\n<th class=\"head stub\"><p>b</p></th>\n<th class=\"head\"><p>c</p></th>\n</tr>\n<tr class=\"row-even\"><th class=\"head stub\"><p>d</p></th>\n<th class=\"head stub\"><p>e</p></th>\n<th class=\"head\"><p>f</p></th>\n</tr>\n</thead>\n<tbody>\n<tr class=\"row-odd\"><th class=\"stub\"><p>g</p></th>\n<th class=\"stub\"><p>h</p></th>\n<td><p>i</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // permalinks off
        ("html_permalinks = False\n",
         ".. table:: Cap\n\n   = =\n   a b\n   = =\n",
         "<table class=\"docutils align-default\" id=\"id1\">\n<caption><span class=\"caption-text\">Cap</span></caption>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // permalinks icon
        ("html_permalinks_icon = '<b>#</b>'\n",
         ".. table:: Cap\n\n   = =\n   a b\n   = =\n",
         "<table class=\"docutils align-default\" id=\"id1\">\n<caption><span class=\"caption-text\">Cap</span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this table\"><b>#</b></a></caption>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // title with a role and a target
        ("",
         ".. table:: See :code:`x` and ``lit``\n   :name: named table\n\n   = =\n   a b\n   = =\n",
         "<table class=\"docutils align-default\" id=\"named-table\">\n<caption><span class=\"caption-text\">See <code class=\"code docutils literal notranslate\"><span class=\"pre\">x</span></code> and <code class=\"docutils literal notranslate\"><span class=\"pre\">lit</span></code></span><a class=\"headerlink\" href=\"#named-table\" title=\"Link to this table\">¶</a></caption>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n"),
        // table in a list item and in a block quote
        ("",
         "- item\n\n  = =\n  a b\n  = =\n\ntext\n\n   = =\n   c d\n   = =\n",
         "<ul>\n<li><p>item</p>\n<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n<td><p>b</p></td>\n</tr>\n</tbody>\n</table>\n</li>\n</ul>\n<p>text</p>\n<blockquote>\n<div><table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>c</p></td>\n<td><p>d</p></td>\n</tr>\n</tbody>\n</table>\n</div></blockquote>\n"),
    ];

    /// The text is Python's for every sum up to 2^53. The last four rows are
    /// above it and agree too, but not every pair there does: Sphinx gives
    /// `43.7%`, `56.2%` for 3941127265385527 and 5067163626924250, a known
    /// divergence.
    //
    // oracle: `S5b/plan5b2/probes/p06_widths.out`, "named vectors";
    // `S5b/t22/review/big.out`; the pair of the divergence,
    // `S5b/t22/review/rr1_big.out`.
    #[test]
    fn width_text_rows() {
        const MAX: i64 = i64::MAX;
        const HALF: i64 = 1 << 62;
        let rows: [(&[i64], &[&str]); 19] = [
            (&[30, 70], &["30.0%", "70.0%"]),
            (&[1, 2], &["33.3%", "66.7%"]),
            (&[1, 1, 1], &["33.3%", "33.3%", "33.3%"]),
            (&[10, 20, 30], &["16.7%", "33.3%", "50.0%"]),
            (&[2, 3, 7], &["16.7%", "25.0%", "58.3%"]),
            // 6.25 and 93.75: a tie goes to the even digit.
            (&[1, 15], &["6.2%", "93.8%"]),
            (&[3, 13], &["18.8%", "81.2%"]),
            (&[5, 11], &["31.2%", "68.8%"]),
            (&[7, 9], &["43.8%", "56.2%"]),
            (&[1, 31], &["3.1%", "96.9%"]),
            (&[1, 159], &["0.6%", "99.4%"]),
            (&[1, 7], &["12.5%", "87.5%"]),
            (&[3, 197], &["1.5%", "98.5%"]),
            (&[1, 999], &["0.1%", "99.9%"]),
            // 0.05 and 99.95, as doubles no ties.
            (&[1, 1999], &["0.1%", "100.0%"]),
            (&[9007199254740993, 3], &["100.0%", "0.0%"]),
            (&[MAX, 1], &["100.0%", "0.0%"]),
            // The sum is past `i64`.
            (&[HALF, HALF], &["50.0%", "50.0%"]),
            (&[MAX, MAX, MAX], &["33.3%", "33.3%", "33.3%"]),
        ];
        for (widths, expected) in rows {
            let total = widths.iter().map(|width| i128::from(*width)).sum();
            let texts: Vec<_> = widths
                .iter()
                .map(|width| width_text(*width, total))
                .collect();
            assert_eq!(texts, expected, "{widths:?}");
        }
    }

    #[test]
    fn table_cases() {
        let mismatches = mismatches(&TABLE_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn table_cases_with_lists() {
        let mismatches = mismatches(&TABLE_CASES_WITH_LISTS);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn table_rows() {
        for (conf, rst, body) in ROWS {
            let translated = translate_source(rst, conf).unwrap();
            assert_eq!(translated.output.body, *body, "{conf}{rst}");
            assert_eq!(translated.records, [], "{conf}{rst}");
        }
    }

    // oracle: `S5b/t22/probe_shapes.out`, "description in a cell".
    #[test]
    fn a_description_in_a_cell() {
        let rst = "+----------------------+---+\n| .. py:function:: f(a)| x |\n|                      |   |\n|    Text.             |   |\n+----------------------+---+\n";
        let body = translate_source(rst, "").unwrap().output.body;
        assert_eq!(body, "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Text.</p>\n</dd></dl>\n\n</td>\n<td><p>x</p></td>\n</tr>\n</tbody>\n</table>\n");
    }

    /// The cells and rows after a nested table use the outer table's stubs,
    /// column and count.
    //
    // oracle: `S5b/t22/probe_shapes.out`, the last row.
    #[test]
    fn the_outer_table_goes_on_after_a_nested_one() {
        let rst = ".. list-table::\n   :stub-columns: 2\n\n   * - +---+\n       | x |\n       +---+\n       | y |\n       +---+\n     - b\n     - c\n   * - d\n     - e\n     - f\n";
        let body = translate_source(rst, "").unwrap().output.body;
        assert_eq!(body, "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><th class=\"stub\"><table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>x</p></td>\n</tr>\n<tr class=\"row-even\"><td><p>y</p></td>\n</tr>\n</tbody>\n</table>\n</th>\n<th class=\"stub\"><p>b</p></th>\n<td><p>c</p></td>\n</tr>\n<tr class=\"row-even\"><th class=\"stub\"><p>d</p></th>\n<th class=\"stub\"><p>e</p></th>\n<td><p>f</p></td>\n</tr>\n</tbody>\n</table>\n");
    }

    fn elem(kind: &'static str, children: Vec<Node>) -> Node {
        let mut node = Node::elem(kind, Span::ZERO);
        node.children = children;
        node
    }

    fn marked(mut node: Node, ids: &[&str], classes: &[&str]) -> Node {
        node.attrs.ids = ids.iter().map(|id| id.to_string()).collect();
        node.attrs.classes = classes.iter().map(|class| class.to_string()).collect();
        node
    }

    fn with_int(mut node: Node, key: &'static str, value: i64) -> Node {
        node.set(key, AttrValue::Int(value));
        node
    }

    fn colspec(width: Option<i64>) -> Node {
        let node = elem("colspec", vec![]);
        match width {
            Some(width) => with_int(node, "colwidth", width),
            None => node,
        }
    }

    fn entry(content: &str) -> Node {
        let text = Node::text_node(content, Span::ZERO);
        elem("entry", vec![elem("paragraph", vec![text])])
    }

    fn tgroup(mut colspecs: Vec<Node>, parts: Vec<Node>) -> Node {
        colspecs.extend(parts);
        elem("tgroup", colspecs)
    }

    fn tbody(rows: Vec<Vec<Node>>) -> Node {
        let rows = rows.into_iter().map(|entries| elem("row", entries));
        elem("tbody", rows.collect())
    }

    fn translate_table(table: Node) -> Result<String, SphinxCrash> {
        translate_tree(elem("document", vec![table])).map(|translated| {
            assert_eq!(translated.records, []);
            translated.output.body
        })
    }

    /// A table of one row, a cell per width.
    fn with_widths(widths: &[Option<i64>], classes: &[&str]) -> Result<String, SphinxCrash> {
        let colspecs = widths.iter().copied().map(colspec).collect();
        let entries = widths.iter().map(|_| entry("a")).collect();
        let group = tgroup(colspecs, vec![tbody(vec![entries])]);
        translate_table(marked(elem("table", vec![group]), &[], classes))
    }

    const GIVEN: &[&str] = &["colwidths-given"];

    fn assert_width_crash(widths: &[Option<i64>], message: &str) {
        let crash = with_widths(widths, GIVEN).unwrap_err();
        assert_eq!(crash.exception, "ValueError");
        assert_eq!(crash.message, message);
    }

    /// A source can build this column; `a_table_column_of_width_zero_ends_the_build_as_sphinx_does`
    /// (`tests/e2e_cli.rs`) pins the build.
    //
    // oracle: `S5b/t22/probe_shapes.out`, the rows "colwidth 0 and 1".
    #[test]
    fn a_column_of_width_zero_crashes_only_in_a_column_group() {
        assert_width_crash(&[Some(0), Some(1)], "\"0\" is no proportional measure.");
        let body = with_widths(&[Some(0), Some(1)], &[]).unwrap();
        assert!(!body.contains("<colgroup>"), "{body}");
    }

    /// No source builds these: every producer gives each `colspec` a width,
    /// and none gives a negative one (a count of characters, an option that
    /// must be positive, or `100 // columns`).
    //
    // oracle: `S5b/t22/probe_shapes.out`, "colwidth -3, given" and "no
    // colwidth beside 3".
    #[test]
    fn a_negative_or_missing_width_no_source_builds() {
        assert_width_crash(&[Some(1), Some(-3)], "\"-3\" is no proportional measure.");
        let body = with_widths(&[None, Some(3)], GIVEN).unwrap();
        let colgroup = "<colgroup>\n<col style=\"width: 25.0%\" />\n<col style=\"width: 75.0%\" />\n</colgroup>\n";
        assert!(body.contains(colgroup), "{body}");
    }

    // oracle: `S5b/t22/probe_shapes.out`, the other hand-built rows.
    #[test]
    fn hand_built_rows() {
        let head = marked(entry("h"), &["e1", "e2"], &["ec", "head"]);
        let head = marked(elem("row", vec![head]), &["r1", "r2"], &["rc", "row-odd"]);
        let head = marked(elem("thead", vec![head]), &["h1", "h2"], &["hc"]);
        let cell = marked(entry("b"), &["f1"], &["ec"]);
        let row = marked(elem("row", vec![cell]), &[], &["language-fr"]);
        let rows = marked(elem("tbody", vec![row]), &["b1", "b2"], &["bc"]);
        let every_part = elem(
            "table",
            vec![tgroup(vec![colspec(Some(1))], vec![head, rows])],
        );

        let stub = with_int(colspec(Some(1)), "stub", 1);
        let first = tgroup(vec![stub.clone()], vec![tbody(vec![vec![entry("a")]])]);
        let second = tgroup(
            vec![colspec(Some(1)), colspec(Some(1))],
            vec![tbody(vec![vec![entry("b"), entry("c")]])],
        );

        let title = elem("title", vec![Node::text_node("T", Span::ZERO)]);
        let group = tgroup(vec![colspec(Some(1))], vec![tbody(vec![vec![entry("a")]])]);
        let titled = vec![marked(title, &["i", "j"], &["c"]), group];

        let wide = with_int(entry("a"), "morecols", 1);
        let block = with_int(wide.clone(), "morerows", 1);
        let spans = tgroup(
            vec![colspec(Some(1)), colspec(Some(1)), stub],
            vec![tbody(vec![vec![wide, entry("b")], vec![block, entry("b")]])],
        );

        for (table, expected) in [
            (
                marked(every_part, &["t1", "t2"], &["tc"]),
                "<span id=\"t2\"></span><table class=\"tc docutils align-default\" id=\"t1\">\n<thead class=\"hc\" id=\"h1\">\n<span id=\"h2\"></span><tr class=\"rc row-odd\" id=\"r1\"><span id=\"r2\"></span><th class=\"head ec\" id=\"e1\"><span id=\"e2\"></span><p>h</p></th>\n</tr>\n</thead>\n<tbody class=\"bc\" id=\"b1\">\n<span id=\"b2\"></span><tr class=\"row-even\" lang=\"fr\"><td class=\"ec\" id=\"f1\"><p>b</p></td>\n</tr>\n</tbody>\n</table>\n",
            ),
            (
                marked(elem("table", vec![first, second]), &[], &["colwidths-given"]),
                "<table class=\"docutils align-default\">\n<colgroup>\n<col style=\"width: 100.0%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-odd\"><th class=\"stub\"><p>a</p></th>\n</tr>\n</tbody>\n<colgroup>\n<col style=\"width: 50.0%\" />\n<col style=\"width: 50.0%\" />\n</colgroup>\n<tbody>\n<tr class=\"row-even\"><td><p>b</p></td>\n<td><p>c</p></td>\n</tr>\n</tbody>\n</table>\n",
            ),
            (
                elem("table", titled),
                "<table class=\"docutils align-default\">\n<caption class=\"c\" id=\"i\"><span id=\"j\"></span><span class=\"caption-text\">T</span></caption>\n<tbody>\n<tr class=\"row-odd\"><td><p>a</p></td>\n</tr>\n</tbody>\n</table>\n",
            ),
            (
                elem("table", vec![spans]),
                "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td colspan=\"2\"><p>a</p></td>\n<th class=\"stub\"><p>b</p></th>\n</tr>\n<tr class=\"row-even\"><td colspan=\"2\" rowspan=\"2\"><p>a</p></td>\n<th class=\"stub\"><p>b</p></th>\n</tr>\n</tbody>\n</table>\n",
            ),
        ] {
            assert_eq!(translate_table(table), Ok(expected.to_string()));
        }
    }
}
