# The table of floats in the layout crates is out of date

**Status** Closed · 2026-12-23

**Resolution** Safe-area amounts and the `normal` column gap are layout units. The table and the counts in
LLP 1186 match the code, and the check passes. `LengthValue::sum` and `set_table_tracks` copy an authored
length, which computed style holds as a float, and the table lists them with that reason.

**Systems** Layout (`layout/unit/floats.toml`)

**Related** LLP 1186 §1, claim `1186/unit-throughout`

LLP 1186 says that this claim holds. Its check fails, so nothing shows that it does:

    cargo test -p exact-layout-unit --test unit_throughout -- --include-ignored

The check is an ignored test. It names 40 items whose floats are not listed or not as listed, 8 listed
items without a float, and the crate `text/android`, which the table does not name.

Most hold a flex factor, a ratio, a percentage or a font size, or have moved. These carry a length in
a new float, which the claim forbids without a reason:

- `add_px` in `layout/api/src/incremental.rs` adds pixels to a length as `f32`. The core passes
  amounts that were layout units, for safe areas. An `f32` drops 1/64px above
  262,144px.
- `Gap::new` in `layout/columns/src/lib.rs` rounds the font size to whole pixels as `f32`, for a
  `normal` gap.
- `LengthValue::sum` in `layout/api/src/style.rs` and `set_table_tracks` in
  `layout/grid/src/table.rs` copy an authored length without computing with it.
