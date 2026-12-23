# Tables build no anonymous rows or cells

**Status** Open · 2026-12-23

**Systems** Layout (`engine/core-layout/src/table.rs`)

**Related** LLP 1241

A box in a table that is not a table part, or one in a row that is not a cell, should get an anonymous
row or cell around it, shared with the neighbors that need one too (CSS Tables 3 §2.2.1, "Generate
missing child wrappers"). Exact builds none. It puts the rows and cells in place first and leaves the
other boxes after them, or over the cells of their row.

Measured with boxes 40px wide: `one` is 10px high, `two` 20px, and the cell holds one of 30px. Places
are from the table's corner, in px. Chromium is 159.

| Tree | Chromium | Exact |
|---|---|---|
| Table: `one`, `two`, empty row | table 44×36; `one` at y 2, `two` at 12, row at 34 | table 40×34; `one` at y 2, `two` at 14, row at 0 |
| Table: `one`, row with the cell, `two` | table 46×70; `one` at y 2, row at 14, `two` at 48 | table 46×70; `one` at y 36, row at 2, `two` at 48 |
| Row: `one`, the cell, `two` | table 130×36; `one` at x 2, cell at 44, `two` at 88 | table 46×36; all three at x 2, `one` and `two` over the cell |
| Row: `one`, `two` | table 44×34 | table 0×30 |

An HTML parser moves such boxes out of a table, so a page has them only through script. An app that
writes a table without its rows or cells gets them directly.
