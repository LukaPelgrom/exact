# A text with `overflow="auto"` does not scroll on native hosts

**Status** Open · 2026-12-23

**Systems** Contract, Native hosts

**Related** LLP 1186 S9, [`overflow.rs`](../contract/lower/src/overflow.rs)

`text width=100 height=40 overflow="auto" "…"` compiles without a word about the overflow. The web
scrolls it. A native host scrolls only what the plan makes a scroll view, and `requests_scroll` in
`overflow.rs` does that for a box, never for a text. This comes from the code; no host was driven.

Reporting the text's scroll extent from layout does not help: the core holds either a scrollport or
the text's insets for a node, so the text would lose its padding and still not scroll.

Two ways out, for a person to choose:

- Lower such a text to a scroll box with the text inside. This needs a decision on which of the two
  carries the id, the handlers and the accessibility, and on what a computed `overflow` does.
- Refuse it or warn, naming the fix: put the text in a box that has the `overflow`.
