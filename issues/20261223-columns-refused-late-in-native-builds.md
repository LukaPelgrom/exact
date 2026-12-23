# A native build refuses `columns` late, and does not say what to write instead

**Status** Open · 2026-12-23

**Systems** Contract, Core plan admission

**Related** LLP 1093, LLP 1186 S10

The core has no multi-column layout. It refuses `columns`, `column-count`, `column-width`,
`column-fill`, `break-before` and `break-inside`, which is right: the app never silently shows one
column. Two things make the refusal hard to use.

- `contract preflight` and `contract build` accept the app, with a native `--target` too. The refusal
  comes when the build links the core.
- The message names the plan's constructs. It gives no source line and nothing to write instead.

To see it, with this as `app/app.contract` and `{"name":"T","app":{"id":"dev.t.t","name":"T"}}` as
`app/app.json`:

```
component App:
  view:
    div columns="2" height=100:
      text "one"
```

```
$ cargo build --release -p contract -p exact-core-link
$ target/release/contract preflight app --target ios
Package preflight passed.
$ target/release/contract build app/app.contract -o app.plan --target ios
$ target/release/exact-core-link app.plan links.rs
core link refused: implement missing format-7 constructs: {"style.column_count": 1, "style.column_width": 1}
```

A native `--target` could report the attribute at its line when the contract is compiled, and
suggest a grid or a row of boxes.
