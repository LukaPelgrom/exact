# Held-out layout geometry

This test-only crate runs the layout solvers against geometry in the public
[web-platform-tests](https://github.com/web-platform-tests/wpt). The Rust converter
uses neither the browser nor executable test scripts to compute geometry. A
separate browser replay checks the admitted files against the original harness.

Set `EXACT_WPT_DIR` to a checkout at the first line of
[`manifest.txt`](manifest.txt). To populate a fresh directory, run these
commands from the workspace root.

```sh
git init "$EXACT_WPT_DIR"
git -C "$EXACT_WPT_DIR" remote add wpt https://github.com/web-platform-tests/wpt.git
git -C "$EXACT_WPT_DIR" fetch --depth=1 --filter=blob:none wpt "$(head -n 1 layout/wpt/manifest.txt)"
git -C "$EXACT_WPT_DIR" sparse-checkout set resources fonts css/support css/CSS2 \
    css/css-flexbox css/css-grid css/css-sizing css/css-position css/css-align \
    css/css-box css/css-display css/css-values
git -C "$EXACT_WPT_DIR" checkout --detach FETCH_HEAD
```

The manifest pins the Git commit and SHA-256 of every selected file. For
each file in bytewise path order, the digest reads the UTF-8 relative path,
a zero byte, the content length as an unsigned 64-bit big-endian integer,
and the file contents. The same verified bytes supply the document and
its local dependencies. The selected directories include the CSS2 layout
chapters and the shared styles and scripts they can reference.

```sh
EXACT_WPT_BROWSER=/path/to/chrome-headless-shell \
  cargo test --release -p exact-layout-wpt --test wpt -- --include-ignored --nocapture
```

Set `EXACT_WPT_BROWSER` to the headless browser executable (a relative path is
read from the workspace root) and have Bun on `PATH` to replay the harness. The
replay serves the browser only the verified bytes, on loopback, and answers 404
for any other path. It loads each admitted document at 800 by 600 CSS px and
checks the window, root client and scroll dimensions at every checker call.
It then loads the converter's reading of the document. This keeps the same
elements, attributes, text and scripts. The reading drops author sheets.
Authored boxes normally carry their computed styles inline.
Checker selectors cannot depend on the `style` attribute, even after a script edit.
Rules style supported pseudo-elements, [script-created boxes](flex-columns.md#replaying-constructed-boxes)
and both groups when a script deep-copies a block containing split inlines.
Another rule replays a grid width change. For each visited node, compare
boxes, inline fragments, client and scroll sizes, display, padding and
margins in both documents. The browser must use every declaration in the
reading. Expected border and client sizes must agree even when a script
derives them from a box outside the checker's visits. The replay reports
a mismatch as `browser reading differs`.
The browser runs sandboxed unless `CHROME_NO_SANDBOX=1` says the host cannot
start one. [`browser.tsv`](browser.tsv) records, for each file the converter
classifies, `pass` or `reading-differs`, the harness subtest count and the
checker call count, from Headless Chrome 156.0.8078.4. The Rust suite checks
the record against its admission and counts, and the hourly unit requires the
live replay to reproduce it.

Without the checkout, `cargo test -p exact-layout-wpt` runs the authored
fixtures. Set `EXACT_WPT_DETAILS=1` to print a row per selected file, including
the first mismatch or refusal. The check prints a proposed directory ledger
and fails if it differs from [`ledger.tsv`](ledger.tsv). Each matched digest
covers the full relative file names in bytewise order with zero-byte
terminators. Every directory is listed, including empty selections. The
ledger also lists each matching file by name. To record new matches after
replaying the pinned browser, set `EXACT_WPT_REFRESH=1` and run the
`suite::held_out_geometry_ledger` test with `--ignored --exact`. Both commands
refuse lost matches by name, and the ordinary replay names new matches.

## Admission

- **Documents.** Standards-mode HTML must parse without errors unless the
  reader can verify parser recovery by parsing a second copy.
  It can remove one redundant `<body>` start tag or one stray final `</div>`
  (keeping trailing whitespace), move a body start tag with an `onload`
  handler before the paragraph that implied the body, make rows explicit
  before the first `td` in a table or row group, or move the three verified
  harness scripts from between `</head>` and `<body>` into the head.
  The second parse must be error-free and reproduce the same ordered node
  tree and document mode. The converter uses the original tree and the
  browser receives the original source.
  ASCII is admitted without an
  encoding declaration. Non-ASCII bytes require UTF-8 with a BOM or a
  `meta charset` of `utf-8` or `utf8` in the head within the first 1,024 bytes. Other declarations and
  response headers are refused. The DOM is depth-checked before conversion.
- **Flex percentages in quirks mode.** With a missing doctype or
  `<!doctype quirks>`, require that adding the standard doctype in its place
  removes the only parse error and preserves every other node. Keep quirks
  mode and the browser’s default paragraph margins in the replay. Require
  lowercase IDs, classes and selectors because quirks mode folds ASCII
  case. Exclude attribute selectors, later-sibling dependencies, generated
  boxes and mutations. For direct items, one checker call may measure the
  border-box sizes of static horizontal flex containers and their empty or
  replaced items. Only the items can use percentage heights and bounds.
  An automatic-height flex container stops the
  [percentage height search](https://quirks.spec.whatwg.org/#the-percentage-height-calculation-quirk)
  before it reaches the root and body, whose sizes can depend on the viewport.
  For an image or canvas in a row, the pinned browser uses the container
  for the preferred percentage height and the final line for percentage
  height limits. A 50% maximum on an 80 px item in an automatic-height
  row reduces it to 40 px while the line stays 80 px tall. In a 156 px
  wrapping row, an 85 px line gives the same item a 42.5 px limit.

  Inside a single stretched row item, automatic blocks can pass the item’s
  final height down to top-aligned inline blocks. Require unstyled wrappers
  and check only the inline blocks’ border-box heights. A fixed-height peer
  must cover the default line strut. The fixed widths must fit in one row
  even with one em for every gap. Body labels and spaces can then move the
  boxes without changing their heights. Both browser pages keep all text.
- **Elements.** The [HTML rendering rules](https://html.spec.whatwg.org/multipage/rendering.html#non-replaced-elements)
  supply block display for `html body div p section article main header footer aside nav hgroup search figure figcaption form`,
  headings `h1` through `h6`, `pre`, `hr`, `fieldset` and `legend`,
  inline display for `span a code img canvas svg video`, for text-only
  `label` elements, for `strong` in paragraphs and `em` in scrollport labels,
  and for the unknown HTML elements `container item`,
  a forced break for `br` in the inline contexts below,
  and no box for `head style script title meta link`.
  The body starts with 8 px margins, paragraphs with 1 em block margins, and figures
  with 1 em block and 40 px inline margins. A horizontal rule has 0.5 em
  block margins, automatic inline margins, a 1 px inset border and hidden
  overflow. The flow and section elements with HTML
  isolation defaults use `unicode-bidi:isolate`. These are user-agent defaults, so
  author CSS can override them. Headings have bold weight and level-specific
  relative sizes and margins. Preformatted blocks preserve whitespace and have
  1 em block margins. The default family on `pre` and `code` is monospace.
  The browser profile uses 16 px proportional and 13 px fixed defaults.
  The converter does not measure monospace glyphs. For lists with markers,
  see [resizing a column](flex-columns.md#resizing-a-column). Replaced
  elements with verified dimensions or ratios use measured leaves. A matching
  `::before` rule stays in the browser reading and adds no layout child
  on a replaced element.
  [HTML §15.3.3–15.3.7](https://html.spec.whatwg.org/multipage/rendering.html#flow-content)

  HTML elements named with two or more lowercase ASCII words joined by
  hyphens start with inline display. The admitted scripts cannot register
  custom elements. An in-flow flex item becomes block-level, while its
  children can remain inline. In a 120 px flex column, two items with
  equal growth and automatic bases of 40 and 20 px take 70 and 50 px.
  [CSS Display §2.7](https://drafts.csswg.org/css-display/#transformations) ·
  [CSS Flexbox §4](https://www.w3.org/TR/css-flexbox-1/#flex-items)
- **Replaced elements.** The [dimension reader](replaced.md) resolves
  natural sizes, ratios and dimension hints for images, canvases, video
  and SVG. It also revalidates layout when a script loads a PNG.
- **Attributes.** `id class style title data-*`, `dir=ltr|rtl`, and empty or English
  `lang` are admitted globally. `dir` supplies direction and bidi isolation.
  `html` allows the HTML namespace declaration and `a` allows `href`.
  A body can handle `onload`. An image can handle it only for a
  [verified source assignment](replaced.md#images-that-acquire-a-source).
  A `div` keeps `width` and `height` for selectors. Neither attribute
  supplies a presentational hint on a `div`.
  `script` allows `src type`, `style` allows `media type`, `link` allows
  `rel href media type`, and `meta` allows UTF-8 and test metadata. Links may be a
  verified stylesheet or one of the named test reference relations. A titled
  stylesheet, linked or inline, joins a named set and is refused. Other
  presentational hints, including body margin attributes, are refused. A `br`
  element admits no attributes or authored declarations.
- **Selectors.** ASCII type, universal, class, ID, attribute presence, child and
  descendant selectors, adjacent and general siblings, simple attribute
  comparisons, `:root`, first, last and only child or type selectors,
  literal and An+B nth positions, and comma lists.
  [Selectors 4 §§6, 13, 15](https://www.w3.org/TR/selectors-4/#structural-pseudos)
  CSS whitespace is space, tab, LF, CR, or form feed. A rule supplies declarations
  only when its selector matches an element. A lone semicolon at the end of
  a sheet cannot form a rule ([CSS Syntax §5.4.3](https://www.w3.org/TR/css-syntax-3/#consume-qualified-rule)).
  Refuse one before another selector because it can invalidate the next rule.
  Unmodelled selectors, applicable
  declarations and inline declarations are refused by name. Before ranking
  declarations, the converter discards a literal `left` or `right` on
  `align-self` or its `-webkit-` alias. These keywords are valid on
  `justify-self`. The pinned browser also discards `position: -webkit-sticky`,
  so it cannot override `position: sticky` even with `!important`. It also
  discards an invalid single-keyword `writing-mode`
  declaration. Sideways modes, legacy SVG aliases, CSS-wide keywords and
  unsupported scripted writes still cause a refusal. The cascade applies
  importance, inline precedence, specificity and source order. In a list
  such as `#t > div, .short::first-line`, rank the element and its first
  line separately. Only stylesheet selectors can name pseudo-elements.
  [CSS Writing Modes 4 §3.1](https://www.w3.org/TR/css-writing-modes-4/#block-flow) ·
  [CSS Align 3 §6](https://www.w3.org/TR/css-align-3/#self-alignment) ·
  [CSS Cascade 5 §5](https://www.w3.org/TR/css-cascade-5/#filtering)
- **Viewport queries.** A top-level `@media` rule may compare physical
  `width` or `height` with `=` and a nonnegative integer length in
  `px`, `vw`, `vh`, `vmin` or `vmax`. Resolve these units against the full
  800 by 600 px viewport even with forced scrollbars. Matching rules enter
  the cascade in source order. Refuse compound queries and nested at-rules.
  [Media Queries 4 §4](https://www.w3.org/TR/mediaqueries-4/#mf-dimensions) ·
  [CSS Values 4 §6.1.2](https://www.w3.org/TR/css-values-4/#viewport-relative-lengths)
- **Properties.** [The declaration and value allowlist](tests/values.rs) covers
  horizontal sizing, box edges, display, positioning, floats, flex and grid,
  overflow, text, and the named paint-only forms. Length conversion accepts px,
  percentages, em, rem and the font-relative units below in their listed
  contexts. Additive `calc()` uses those units in length-valued box and
  grid properties, with whitespace around the operators. Terms cancel in
  double precision before the result narrows. An absolutely positioned
  box has a definite percentage basis for width and height. Keep signed
  terms in a calculation with a nonzero percentage so box sizing can
  clamp the result after resolution. Refuse other calculations that need
  a nonnegative range clamp, and refuse a zero percentage sum.
  [CSS Values 4 §10.12](https://drafts.csswg.org/css-values-4/#calc-range)
  For static width, height and logical size declarations, including their
  minimum and maximum bounds, the converter follows pinned Chrome. It drops
  `-moz-available` and size property names used as values before the cascade.
  For example, `width: max-width` leaves an earlier valid width in force.
  It maps `-webkit-fill-available` to `stretch`. Scripted assignments still
  require the standard value.
  On the same static properties, `calc-size(keyword, size)` uses the
  keyword throughout layout. The calculation returns its used size, so
  intrinsic sizing and percentage resolution follow the ordinary rules
  for that keyword. Accept `auto` where the property allows it, along with
  `min-content`, `max-content`, `fit-content` and `stretch`. Refuse other
  bases, other calculations and scripted `calc-size()` assignments.
  [CSS Sizing 4 §7](https://drafts.csswg.org/css-sizing-4/#calc-size)
  Only the named logical box properties map to physical properties. The root
  must have zero margin and retain normal placement in the initial containing
  block. [CSS Values 4 §10](https://www.w3.org/TR/css-values-4/#calc-notation)
- **[Flex basis](flex-columns.md#flex-basis).** Keep the flex factors
  together. On in-flow items, `content` measures the content even when
  `auto` would use a preferred size. With `stretch`, fit the margin box
  to the container's inner main size.
- **Size containment.** A horizontal inline block directly under an
  unstyled body can use `contain: size`. Its generated contents can still
  overflow. With `content-visibility: hidden` the box skips those contents.
  See [intrinsic sizing](containment.md) for blocks, controls, columns,
  flex items and replaced elements.
- **Empty controls.** A default text `input`, `textarea` or `button` can be
  measured alone in a fixed-size, top-aligned inline block directly inside
  an unstyled body. Both sizes and their limits must use pixels or `stretch`,
  with explicit padding and borders. Checks can measure only border-box
  sizes below the body. Before the first check, the harness replaces the
  contents of `#log` or appends a new log to the body. Reserve `id="log"`
  for the harness and exclude styles that depend on later siblings.
  The only permitted edits change `box-sizing`.
  The browser uses the native control and font in both the original page
  and the converter's reading. The solver uses the button's default border
  box and the text controls' content boxes.
- **Text fields in flex rows.** An empty text `input` or `textarea` can be
  an item in a single horizontal flex row with a pixel width directly
  under an unstyled body. Keep the native fonts and check only border-box
  sizes. Exclude baseline alignment and generated content.

  The pinned browser uses 20 columns for a missing or zero `size` or
  `cols`. Accept decimal counts through 65,535. An input contributes
  7 px per column plus 5 px, with a 15 px line. A textarea uses two
  15 px lines. Its monospace face advances 1,233 units per 2,048-unit
  em at 13.33 px. Round the full run up to whole pixels, then add 16 px
  for the scrollbar. Padding and borders belong to the box.

  For 60 columns the default outer widths are 433 px and 504 px.
  Beside a 300 px item in a 300 px row with both minima zero, the fields
  shrink to 179 px and 189 px respectively. A 100 px border-box maximum
  leaves 200 px for the sibling in both cases.
  [CSS Flexbox §9.2](https://drafts.csswg.org/css-flexbox-1/#algo-main-item)
  · [HTML form controls](https://html.spec.whatwg.org/multipage/rendering.html#form-controls)
- **Flex and grid buttons.** A `button` directly under the unstyled body
  can establish a flex or grid formatting context. The production button
  frame fits an automatic width to the content and supplies the last
  baseline when the items provide none. An explicit `fit-content` width
  stays a CSS size keyword.
  The pinned browser supplies 1 px of block padding, 6 px of inline
  padding and a 2 px outset border on each unset edge.
  A gap separates adjacent items, so an empty flex button with these
  defaults measures 16 by 6 px regardless of the gap.
  Admit horizontal left-to-right buttons with empty `div` or `span` items.
  Use automatic or pixel sizes, with `fit-content` also allowed for
  the button's width.
  Use pixels for margins, padding, gaps and explicit grid columns.
  Keep the native font on the button and its items. Apply the same
  restrictions on the harness log and border-box size checks as for
  empty controls. Exclude generated content and scripted changes.

  A grid button with explicit pixel columns can also have text-only
  items. Each item takes one cell in row order. A new row can change
  the height without changing any column width. In this case check only
  the border-box widths of grid buttons and their direct items. Both
  browser documents keep the labels and must fit the viewport.
  [HTML §15.5.3](https://html.spec.whatwg.org/multipage/rendering.html#button-layout)
  · [CSS Grid 2 §§6.6, 8.5](https://www.w3.org/TR/css-grid-2/#min-size-auto)
- **Named grid lines.** Track lists retain line names and `repeat()` in the
  browser reading. For placement, the grid solver numbers lines before
  `auto-fit` collapses empty tracks. Adjacent copies share an edge and each
  case-sensitive name counts once on that edge. Even when a template
  declares no names, a missing name starts counting beyond the expanded
  explicit grid. An absolute box can use such a line only if an in-flow
  item created it. A fixed child ignores the grid's line names, even when
  the repeat count depends on layout. Resolving names across an automatic
  repeat requires a size known before child placement, either a pixel size
  or an automatic block size with a pixel limit. The grid must have a block,
  flow-root or inline-block parent. Positioned grids outside the flow, aspect
  ratios and unresolved box constraints are refused.
  A bare `span` on any edge invalidates the static placement declaration
  before the cascade. When both edges supply valid spans, the start span
  wins. Without a definite opposite line a named span covers one track.
  [CSS Grid 2 §7.2.3](https://www.w3.org/TR/css-grid-2/#repeat-notation)
  and [§8.3.1](https://www.w3.org/TR/css-grid-2/#grid-placement-errors)
- **Percentage columns in a floated grid.** When only a minimum width
  is definite, count the fewest complete repetitions that reach it
  ([CSS Grid 2 §7.2.3.2](https://www.w3.org/TR/css-grid-2/#auto-repeat)).
  A 50% minimum inside a 600 px block gives four 75 px columns with
  `repeat(auto-fill, 25%)`. A fifth item starts the second row.
  Require the columns to fill the minimum exactly, fixed pixel rows,
  no gaps and automatic placement. Check only grid and item box sizes.

  A float can grow if its labels need more room. In the pinned regular
  16 px serif face, allow 16 px per ASCII capital, `m` or `w`, 12 px per
  other ASCII lowercase letter or digit and 8 px per space. Refuse a
  label whose bound exceeds one column. Only the line height enters
  layout. Both browser documents keep the text. The harness writes to
  `#log` before measuring, so any existing log must be an empty, unstyled
  `div` directly under the body.
- **Baseline alignment in a nested grid.** A block grid can contain one
  wrapper with a definite pixel width. Its only child is a grid with
  one automatic column and one baseline-aligned item. Check just the
  inner grid and item border-box widths in a single static call.
  With a zero inline minimum the item can shrink to its padding and
  borders. Allow an empty block or a label that fits one line after
  subtracting the inline padding, using the serif bounds above.

  An empty text input keeps its native measurements. With 20 px and
  10 px of inline padding and two 2 px borders, its border box can
  shrink to 34 px with `min-inline-size: 0`. The automatic minimum
  keeps it at least 179 px wide with the default column count.
  Both cases stretch to 400 px in a 400 px wrapper.
  [CSS Grid 2 §6.6](https://www.w3.org/TR/css-grid-2/#min-size-auto)
  and [§12.5](https://www.w3.org/TR/css-grid-2/#algo-content)
- **Subgrids.** In a horizontal inline grid with automatic sizes and zero
  gaps, one subgrid and any peer words can span all the automatic columns.
  Only the subgrid’s descendants use the interior lines. Keep the
  inherited column count and the subgrid’s own row alignment. A subgrid
  with one column can contain a single word. Three letters in 15 px Ahem
  and one in 30 px Ahem occupy 75 px together. Baseline alignment puts
  the smaller word 12 px below the larger one.

  A sole child sharing both axes can carry these columns through a
  complete row template. With no margin, border or padding, it has the
  same row lines as its parent. Resolve row names where the rows were
  defined. Require automatic, min-content or fixed pixel rows and
  refuse placements outside the template.

  Row subgrids in separate columns share a baseline group. A 30 px
  word moves a 20 px word in another subgrid down by 8 px. Keep the
  stretched subgrid box and count its outer edges in the row. An
  automatic column can hold several automatic columns. Fixed inner
  columns must fill the outer column exactly. A row subgrid with a
  definite width can hold one word in an implicit column without box
  edges. A 60 px word overflows a 40 px box and the next column starts
  40 px across. Refuse vertical edges on a span with an empty last row
  and non-stretching automatic widths.

  Use unbreakable words with one em per line. Equal font sizes share
  the same rounding of the ascent. With different sizes, require
  whole-pixel ascents. A one-word column subgrid needs an automatic
  row without vertical margins, borders or padding.

  A word above each column can share its boundaries with the row
  subgrids below. Place the words across their groups of standalone
  columns and size the tracks together. The intervening grids must
  have no box edges and just one occupied row among content-sized
  rows. Keep each wrapper over the full span of the innermost rows,
  including any implicit rows.

  A grid item can share both axes with its parent. The grid
  solver places the item first, then places its children using the inherited
  track counts. The children share track sizing and first or last baselines
  with items outside the subgrid. An outer edge adds the subgrid’s margin,
  border and padding. At an interior edge a 12 px gap inside a 4 px gap
  adds 4 px to each adjoining item. The subgrid itself stretches on both
  axes regardless of self-alignment.
  Each shared span needs fixed pixel tracks with room for the edges, or
  automatic tracks with a real item at each edge, one track per leaf and
  no reduction of the parent gap. Require matching writing modes, normal
  item alignment on the containers and numeric or automatic local placement.
  A reversed subgrid can align items to either edge, use the start edge
  for a definite size in the grid’s inline axis, or share orthogonal line
  baselines. When another box can use the grid’s baselines, require a
  nonempty subgrid. A subgrid spanning multiple cells must then be the
  only item in its grid and follow the outer grid’s direction.
  Keep both templates, all box edges and the original nesting in the browser
  reading. Allow only offsets and border-box dimensions on static pages.
  Between text-free inline grids, collapsible body spaces at zero font size
  have zero advance. Keep their line breaks even when no font is ready.
  [CSS Grid 2 §9](https://www.w3.org/TR/css-grid-2/#subgrids)
- **Table sizing.** A horizontal in-flow `display:table` can be empty or
  contain blocks in one anonymous cell. The cell inherits text alignment
  and its floats share a formatting context. The table solver fits columns
  to the available width. A percentage limit uses the full containing
  block even when a float narrows the space. The reader refuses inline
  margins after a float and generated content on in-flow tables.
  An absolutely positioned CSS table can have a block `::before` in its
  anonymous cell. It needs four pixel insets, two automatic sizes and no
  preferred ratio. Normal alignment fits the content. Explicit stretch
  fills the chosen axis subject to the table minimum. Refuse an empty
  positioned table with horizontal border spacing. The browser reserves
  both outer spaces even when the solver has no column to size.

  Pages with positioned tables can check border-box sizes without script
  edits. In standards mode they can also check offsets on absolute children
  of relatively positioned blocks or inline-blocks with fixed pixel sizes.
  Require the same horizontal writing direction, four nonnegative pixel
  insets and checks unaffected by the harness log. A table needs four
  automatic margins so overflow alignment cannot move it. For other
  absolute boxes without four automatic margins, require `auto`, `normal`
  or an explicit `safe` or `unsafe` alignment on each axis. The solver
  cannot yet distinguish `center` from `unsafe center` on overflow.
  [CSS Position 3 §4.2](https://www.w3.org/TR/css-position-3/#abspos-margins)
  An HTML `table` can contain unstyled `tbody` groups and `tr` rows with
  equal counts of unspanned, automatically sized `td` cells. It defaults
  to border-box sizing, 2 px border spacing and 1 px cell padding.
  One or two whole-pixel lengths set the spacing. The outer spacing
  consumes room inside the content box. Rows and groups span their cells.
  Tables with multiple groups can use only automatic or zero block
  sizes and minimums. Exclude a preferred ratio and flex or grid item
  sizing because these can give the groups extra height to divide.

  In horizontal tables, a row group, row or cell can use `height: stretch`
  when each cell holds one empty block with fixed pixel dimensions. The
  grid sizes the rows from their contents. The table needs automatic
  width. Its height can be automatic, or stretched with one row group.
  When the rows share extra height in proportion to their content, the
  last nonzero row receives the rounding remainder. If all rows start
  at zero, they share the height equally and the last takes the remainder.
  Require zero borders and padding, one static check of table or part
  sizes, and stable selectors when the harness appends its log. Refuse
  stretch on vertical table parts, where `height` sizes the inline axis.

  Under the same conditions, a decimal `rowspan` from 0 to 65,534 can
  reserve a cell's column through later rows in the same group. Zero
  extends to the last row. Each row must start at least one cell and
  fill the remaining columns. The spanning content must fit the heights
  established by single-row cells plus the spacing between those rows.

  A top caption with `height: stretch` can hold one empty block of fixed
  pixel width and height. The table must have automatic height and zero
  border spacing. The block must fit the columns' combined width. The
  caption spans those columns and centers its block with
  `justify-items: center` in layout and replay. A shifted block fails
  replay even when every checked size stays the same.
  When only table widths are checked in horizontal flow, cells may
  contain fixed inline blocks if the unverified line strut cannot
  affect those widths. The reader refuses ratio tables as
  flex items and ratio transfers across padding or borders for automatic
  widths or content-box ratios. In a horizontal grid, an empty table can
  also use vertical writing. With no columns, transferring a ratio to an
  automatic inline size requires zero border spacing.
  [CSS Tables 3 §§2.2.1, 3.9–3.10](https://drafts.csswg.org/css-tables-3/)
- **Table row baselines.** A relatively positioned flex row without
  wrapping or a single auto-placed grid row can align an HTML table with
  its peers by first or last baseline. Check only direct item offsets on
  the block axis. Require automatic sizes, a common writing mode, zero
  table borders, padding and spacing, and a stable document without
  script edits. Refuse ratios, percentage edges and generated boxes.

  A row or cell can specify `vertical-align: baseline`. Each line of a
  participating cell or peer contains one fixed, empty inline block at
  zero line height. Only a `br` may separate lines. Other cells must be
  empty. An explicit pixel minimum can widen a column. A cell's minimum
  block size does not increase the row height in the pinned browser.

  Place text-only captions with a fixed block size and nonnegative pixel
  margins before or after the rows according to `caption-side`. Their
  text stays in both browser documents. Its advance cannot change the
  measured offsets. Each edge row supplies its first shared line or,
  without one, the cell content edge furthest toward block-end.
  [CSS 2 §17.5.3](https://www.w3.org/TR/CSS22/tables.html#height-layout) ·
  [CSS Align 3 §9.1](https://www.w3.org/TR/css-align-3/#baseline-rules)
- **Block margin trimming.** `margin-trim` accepts `none`, `block`, `block-start`,
  `block-end` or both block edges. The block solver follows adjoining margins
  through empty in-flow blocks. The converter refuses trim paths that reach
  generated boxes, forced breaks or a collapse that depends on layout.
  The browser reading retains the declaration and the computed margins.
  [CSS Box 4 §3.3.1](https://drafts.csswg.org/css-box-4/#margin-trim-block)
- **Scripts.** The pinned `testharness.js`, `testharnessreport.js`, and
  `check-layout-th.js` must load in that order before a check. A literal checker
  sequence can run at the end of the body, from the body's load event, or inside a
  `document.fonts.ready` callback at either site. Inline `window.onload`
  assignments and `window.addEventListener("load", …)` accept a parameterless
  function or arrow block containing the same checks. Inline scripts and
  `onload` allow ASCII, U+2028 and U+2029. Named handlers must preserve
  `event` and `arguments`. Global functions must preserve checker, harness
  and observer bindings, including `Array`, `Reflect`, harness callbacks
  and `add_completion_callback`. Allow one inline `setup({explicit_done:true})`
  after `testharness.js` and before checks, alone or followed by a semicolon
  and grid helpers. Refuse line breaks before an arrow. Only the last call
  in a static sequence completes the harness. Other linked scripts, imports
  and handlers can enter the census and receive a refusal.
  [HTML §13.2.7](https://html.spec.whatwg.org/multipage/parsing.html#the-end)
- **Synchronous tests.** A final body script may call `test` with a block
  that reads a body offset, makes one edit by ID and calls `checkLayout`
  on that unique ID. A parameterless arrow with a literal description
  can set the width or height to a nonnegative integer pixel length or
  `max-content`. An anonymous `function()` can assign a literal string
  to a flex input's `value`. The input keeps its column count. Revalidate
  its measured leaf and compare the value at the browser check, since
  losing the write can leave both dimensions unchanged.

  Keep the script in both browser documents. Count the enclosing test
  and the checker's test separately and reject duplicate names, including
  a name taken from the document title. Refuse selectors that depend on
  the style attribute or later siblings, an existing harness log and
  important overrides.
- **Grids without in-flow items.** A fonts-ready load handler can call
  one helper that appends and removes a new `div` before a single checker
  call. Bind the parent by unique ID to an empty, visible grid selected
  by that call. The helper sets a nonnegative pixel width and height and
  may set a background color. Require distinct bindings and the same
  child and parent for both operations. Refuse intervening reads.
  Insert and remove the box in one layout transaction and revalidate
  before checking. Both browser documents run the original script.
  An absolute child or a removed item cannot create an implicit track.
  [CSS Grid 2 §10](https://www.w3.org/TR/css-grid-2/#abspos)
- **Grid template and placement changes.** A load handler or a script after
  the grids may call helpers with literal templates, sizes, placements and
  records of expected sizes and offsets. A helper may set expectations for
  each record in its argument list and then call `checkLayout` once. Targets
  are IDs or the first element of a class. Every check reads the published
  positions after incremental layout, including named lines and collapsed
  `auto-fit` tracks. Both browser documents run the original script.
  [CSS Grid 2 §7](https://www.w3.org/TR/css-grid-2/#grid-definition)

  When a load handler edits tracks in stages, a grid can lack expectations
  until its first edit. Every call must visit all grids and check each
  edited grid. Require an unstyled root and body, class selectors in sheets
  and only relatively positioned, nonfloating grids with zero margins as
  visible body children. Reserve one line for progress after the first call.

  An initial check may precede the first edit. Changing a grid's
  `grid-auto-flow` or an in-flow item's `order` can move items without resizing.
  An invalid single identifier assigned to `grid-auto-flow` leaves its last
  value intact. CSS-wide keywords and unresolved values remain unsupported.
  Clearing `grid-template-areas` or `grid-auto-flow` requires an absent
  original declaration. Call `done()` last in the entry function or in the
  fonts-ready callback after it returns. Count expanded writes and checks
  toward the 256-action limit. Helpers change attributes and the harness
  can append a log, so refuse selectors that read attributes or depend on
  later siblings. End each checker selector in a class or an ID other than
  `#log`. Reserve the `exact-before-` prefix in markup, class replacements
  and checker selectors for the reading's `::before` styles.
  Resolve logical declarations and script writes in the target's initial
  writing mode and direction. The reading stores physical edges and
  inherited values inline, so refuse changes to either setting.
  Refuse computed arguments, edits that replace an important winner or
  change the calculation table, and writes through different properties
  that set the same physical longhand. Auto-placement also requires that
  the page has no existing harness log.
  [CSS Grid 2 §8.5](https://www.w3.org/TR/css-grid-2/#auto-placement-algo) ·
  [CSSOM §6.6](https://drafts.csswg.org/cssom/#dom-cssstyledeclaration-setproperty)

  Changing the grid height between a length and `auto` recomputes the
  flex fraction even when the grid sits in a fixed-height block. With
  4 px minimums and no content, 1fr and 2fr rows measure 36 and 72 px at
  108 px, then 4 and 8 px at automatic height.
  [CSS Grid 2 §12.7](https://www.w3.org/TR/css-grid-2/#algo-flex-tracks)

  A named load listener can resize an item and replace one class token
  to switch between intrinsic grid widths. Recompute the cascade for both
  class lists. Only the grid's width may change, and each check must still
  select that grid alone. A counted loop over literal records can set
  sizes and offsets to check on the direct items. Require unique IDs,
  a relatively positioned horizontal grid directly under the body and
  local measurements. Plain sibling text and an initially empty harness
  log can shift the grid without changing the items' offsets from it.
  The reading applies the new width through a rule scoped to the grid's
  ID and replacement class. Removing the rule must fail browser replay.
  [CSS Grid 2 §7.2.3](https://www.w3.org/TR/css-grid-2/#repeat-notation)

  A load handler can look up the sole grid of a class, read an offset,
  replace literal row or column lists and check the same class. Require a
  horizontal grid directly under the body. Only the direct items' margins
  and padding may be checked. Sibling text can shift the grid vertically
  without changing the inline sizes of the items' grid areas. Keep the
  text in both browser documents and refuse rules that read attributes or
  later siblings, generated boxes and a preexisting harness log.

  A named load handler that waits for fonts may iterate pairs of literal
  track limits with nested `forEach` calls. The minimum list extends the
  maximum list. Entries are `auto`, `min-content`, `max-content` or
  integer lengths from 0 px to 65,535 px. The handler appends the current
  limits to each original ID, writes a single `minmax()` track on rows or
  columns, then checks each generated ID. Count all three operations per
  target toward the 256-action limit. Preserve the order of writes and
  checks and require a unique ID for every check. Refuse ID and attribute
  selectors, later-sibling dependencies and a preexisting harness log.
  Keep local names distinct and preserve the bindings of `document`,
  `checkLayout` and `done`.
- **Flex block sizes after a layout read.** A final body script can read
  an item's `offsetHeight` by unique ID and set its padding to one
  nonnegative integer pixel length. Check its flex container by class
  on body load. With 17 px of padding, an empty item and its column
  both measure 34 px when their heights are automatic. Revalidate the
  column before the check. Keep the read, write and load handler
  in both browser documents.

  Two synchronous checks at the end of the body can enclose a
  `borderWidth` write to every absolute child in a static class query.
  Both checks select the same relatively positioned flex or block
  parents. Count both calls and every write toward the 256-action
  limit. Refuse logical or important border widths, floats, scroll
  containers and an existing harness log. Keep the paragraph labels
  and the absolute children's text in browser replay. Check only
  border-box sizes independent of those lines. With a 32 px stretched
  flex row, a 50% item remains 16 px tall as an absolute child's
  border grows from 1 px to 7 px.
  [CSS Flexbox §4.1](https://www.w3.org/TR/css-flexbox-1/#abspos-items) ·
  [CSS Grid §11](https://www.w3.org/TR/css-grid-2/#algo-overview)

  After a body offset read, a script can remove the final item from
  each checked flex container. Walk one live class collection from
  last to first. Reject global bindings that discard or coerce the
  collection. Require an empty item without data attributes so that
  no assertion leaves the tree. Apply every removal to the layout job
  before the load handler checks the surviving boxes. Removing a 108 px
  item lets a stretched sibling shrink to its 14 px minimum. For a
  vertical sibling, the inline minimum still sizes the row. With 3 px
  margins the row measures 20 px. The read, each removal and the
  check share the 256-action limit.
  [CSS Flexbox §9.4](https://www.w3.org/TR/css-flexbox-1/#cross-sizing) ·
  [DOM live collections](https://dom.spec.whatwg.org/#concept-collection-live)

  A body class can change the height of each checked block from a
  pixel length to `auto` before an immediate check. Each block must
  be a direct child of the body with one percentage-height flex
  container. Check physical height on the container’s block axis
  in horizontal writing and on its inline axis in vertical writing.
  Compare the cascade on both class lists. Require the
  same checker targets and exclude any other change. Restore the
  height rule in the reading so that the script can override the
  initial inline heights. Once the 160 px basis is gone, horizontal
  rows at 0% and 200% both fit 48 px of content. Vertical rows at
  0% and 50% use the 600 px viewport and measure 0 and 300 px.
  All four items remain 48 px tall.
  [CSS Sizing 3 §5.2.1](https://www.w3.org/TR/css-sizing-3/#cyclic-percentage-contribution) ·
  [CSS Writing Modes 4 §7.3.1](https://www.w3.org/TR/css-writing-modes-4/#orthogonal-auto) ·
  [Flexbox §9.2](https://www.w3.org/TR/css-flexbox-1/#line-sizing)

  Require static blocks and flex boxes under an unstyled root and body.
  Check only their border-box sizes. An unstyled `p` or `pre` label and
  the empty harness log can move boxes without changing these sizes. Keep
  them in both documents for the viewport checks. Exclude generated
  boxes, floats, selectors that read attributes or later siblings and
  padding writes that compete with logical or important declarations.
  [CSS Flexbox §9.3](https://www.w3.org/TR/css-flexbox-1/#main-sizing)
- **Intrinsic flex sizes.** A script may iterate one literal class
  with `for (const item of document.querySelectorAll(".class"))` and finish
  with `checkLayout` on that class. The loop may read `offsetWidth` or
  `offsetHeight` and set the width or height of each match or its first
  element child to `max-content` or a nonnegative integer pixel length.
  Replay visits the matches in document order and flushes pending edits
  at each layout read. The optional leading body read, expanded loop and
  final check share a 256-action limit. Selectors that read the style
  attribute and inline priorities on edited elements exclude this form.
  [CSS Flexbox §9.9](https://www.w3.org/TR/css-flexbox-1/#intrinsic-sizes) ·
  [DOM §4.2.6](https://dom.spec.whatwg.org/#dom-parentnode-queryselectorall)
- **Box sizing.** A synchronous named body load handler can check the elements
  of one class, set `style.boxSizing` to a literal `border-box` or `content-box`
  in a `for…of` loop, then check the edited elements. A guard of the form
  `if (!box.hasAttribute("keep-size"))` can leave marked divs unchanged when
  the second selector ends in `:not([keep-size])`. The marker must be an empty,
  hyphenated attribute on a loop target. Each check selects by the loop class,
  `[data-expected-width]` or `[data-expected-height]`, with the guard exclusion
  on the second check if present. These selectors stay stable when the harness
  appends its log or the reading adds styles and classes for generated boxes.
  The loop class cannot start with `exact-before-`. Match the authored selectors
  in DOM order and require the first to select every loop target and the second to
  select every edited element, with no extra matches. Both sets must be
  nonempty. The two checks and each loop iteration count toward the 256-action
  limit. The pinned harness registers both checks before load completion.
  Reserve `id="log"` for the harness, which replaces the contents of an
  existing log with progress text. A new log can increase the body height,
  so require an unstyled root and body and check only border-box sizes below
  the body. Exclude stylesheet selectors that read the style attribute
  or depend on later siblings. Appending the log can
  change which boxes match a rule such as `:last-child`. Important
  declarations on the edited property also exclude this replay.
- **Select client sizes.** A body script can save the client width and
  height of one uncontained select before assigning expectations in
  class loops. Each iteration can instead copy the target's `size` to
  the reference, using a literal fallback for zero, and read the new
  client height. Revalidate the reference's measured leaf before that
  read. For example, a list with 1 px of padding on each side measures
  66 px high at four rows and 50 px high at three.

  Require a unique reference ID, stable classes and one final check that
  includes every edited target and excludes the reference. Reject
  selectors that read attributes or depend on later siblings. Count
  each size write, client read, expectation assignment and checker call
  toward the 256-action limit. Replay the original script in both
  documents and compare the expectations even when the boxes agree.
  [HTML §4.10.7](https://html.spec.whatwg.org/multipage/form-elements.html#the-select-element) ·
  [CSSOM View §6](https://drafts.csswg.org/cssom-view/#extensions-to-the-element-interface)
- **Flex sizes with overlay scrollbars.** The last script in the body may
  look up one fixed-size inline-block probe by ID, read its
  `offsetWidth - clientWidth` and iterate a single class in document order.
  Require automatic overflow on both probe axes and a single ASCII letter
  for the global loop counter. The loop assigns each
  flex container an expected height or width. One empty marker on a div
  selects height. A second determines whether to add the measured difference
  to a nonnegative integer. For example, a 40.5 px probe with a 3 px right
  border gives 44 − 41 = 3 px. An expectation starting at 26 px becomes
  29 px only on the marked boxes. Preserve the script, markers and spaces
  between boxes in both browser documents.

  Require the body load handler's single check to select exactly the loop
  targets by class. The two reads, writes and check share the 256-action
  limit. Exclude other expectations, attribute selectors and selectors
  that depend on later siblings. With an unstyled root and body, the
  flex containers, probe and optional empty harness log are siblings.
  Wrapping can move them without changing their sizes. Exclude floats,
  out-of-flow or sticky boxes, generated content and text other than
  collapsible spaces.
  [CSSOM View §6](https://drafts.csswg.org/cssom-view/#extensions-to-the-element-interface) ·
  [CSSOM View §7](https://drafts.csswg.org/cssom-view/#extensions-to-the-htmlelement-interface)
- **Viewport sizes.** A viewport check may assign the selected element's expected width or
  height from `window.innerWidth` or `window.innerHeight` immediately before
  one final checker call. It may subtract one or two copies of a single
  `offsetWidth - clientWidth` measurement on a visible scrolling block.
  Both reads use the engine's physical width even in vertical writing modes.
  Refuse attribute selectors because assigning the expectation could change
  the cascade or the checked elements. Refuse an element with `id="log"`
  because the harness replaces its contents. The harness may also append
  a log, so exclude styles that depend on later siblings. The live replay checks
  [named access on the window](https://html.spec.whatwg.org/multipage/nav-history-apis.html#named-access-on-the-window-object).
  For example, a bare `screen` reads the browser's screen even when an
  element has that ID. The resulting `NaN` expectation fails the original
  checker and excludes the page.

  Text in a block inside the probe can change its height. Leave it unshaped
  only when the probe and the target are separate horizontal blocks directly
  under the body. Require a fixed probe width without width limits or
  a preferred ratio, static positioning throughout and no floats or generated
  content. Check only the target's border-box sizes. Both browser documents
  keep the text and run the original measurement and checker call.
- **Fonts.** Only the pinned regular Ahem face supplies glyph advances.
  Measuring text requires the Ahem sheet. The page can wait for
  `document.fonts.ready`. A static single-axis subgrid or a flex line
  can also check geometry in a load handler. Since the font set may
  still be loading, require the sole
  [font face](https://www.w3.org/TR/css-font-loading-3/#dom-fontface-status)
  to be Ahem with status `loaded` at the start of every checker call in
  both documents. Observe the face without requesting it or delaying
  the check.

  Check the face at load for visible regular Ahem text the checker
  visits inside a flex container. Resolve inherited family and weight
  as for layout. Exclude fallback text inside replaced elements.
  Require one call, stable selectors and no existing harness log.
  Check in-flow flex containers and their items. In a vertical column,
  the first baselines of two horizontal items with 30 px and 20 px
  Ahem differ by 8 px.

  The same call can check independent sizes under size containment.
  Keep a strictly contained label’s Ahem family even at bold weight.
  Its text cannot size the item, but the browser observes the label’s
  scroll width.

  The pinned browser truncates the face size to hundredths of a pixel
  for glyph advances and line metrics. It rounds ascent and descent
  separately to the nearest pixel, with ties down. Ahem at 13.126 px
  has a 13.12 px advance and a 10 px ascent. At 13.13 px the ascent
  is 11 px.

  Nearby sizes can share a cached face. At 16.88 px followed by
  16.885 px, both lines have a normal height of 16 px. Reverse the
  order and both measure 17 px. Refuse distinct face sizes that map
  to the same key, including sizes seen before a script edit.

  A horizontal block flex item can contain one relatively positioned
  text inline, including a `label` without a form association. Require
  one static check and verified Ahem. An opening edge after a full line
  can push the first fragment onto the next line. Read
  [`offsetTop`](https://drafts.csswg.org/cssom-view/#dom-htmlelement-offsettop)
  from that fragment. In a 100 px item, `top:50%` shifts every line
  down 50 px. Refuse horizontal offsets, totals and bounding boxes.
  Both browser documents still compare the inline’s bounding rectangle.

  [Split a horizontal inline](https://www.w3.org/TR/CSS22/visuren.html#anonymous-block-level)
  around one empty in-flow block. Keep the outer edges on their own lines
  and size the block in its block container. Require one static check of
  leaf block sizes, normal white space and room for both runs. Exclude
  generated boxes. Keep Ahem or default serif and the original DOM.

  In a shrink-to-fit block, a fixed-width inline block can set both
  intrinsic widths. Check only widths of automatic blocks between atoms.
  Each label must fit the widest atom and its own fixed-height box in
  one line of regular 16 px serif. Keep the text in both browser pages.

  For flex measurements at load, text labels and relative inline offsets,
  require uniform `white-space` within each run. Mixing preserved and
  collapsed spaces can change line breaks or count a hanging tab twice.

  Once ready, `ch` uses the pinned face’s zero advance and `ex` its
  x-height. At a CSS font size of 7.009 px, `100ch` is 700 px and
  `100ex` is 560 px. If truncation leaves the face with zero x-height,
  `ex` falls back to half the CSS font size. At 0.009 px, `1000ex`
  is 4.5 px and `1000ch` is zero. CSS font size determines `em` and
  unitless line heights. Font sizes use parent metrics.
  [CSS Values 4 §6.1.1](https://www.w3.org/TR/css-values-4/#font-relative-lengths) ·
  [CSS Font Loading 3 §3.4](https://www.w3.org/TR/css-font-loading-3/#font-face-set-ready)

  A horizontal line containing only an image still uses the parent font’s
  [strut](https://www.w3.org/TR/css-inline-3/#inline-height). For regular
  16 px serif, the replay uses the pinned browser’s 14 px ascent, 3 px descent
  and 1 px line gap. The normal line is 18 px tall. A 1 px image with zero
  margins starts 13 px from the top. A separate measurement supplies the
  space advance for the atomic inlines below.

  A [first line](https://www.w3.org/TR/css-pseudo-4/#first-line-pseudo)
  can set a text block's line height. A taller
  [first letter](https://www.w3.org/TR/css-pseudo-4/#first-letter-pseudo)
  enlarges it. Neither rule applies to a flex or grid container, including
  one with an anonymous text item. An ancestor's first letter cannot reach
  through that container or skip it to reach the next block.

  Check only border-box heights of text blocks and flex or grid containers.
  Require automatic sizing, horizontal flow and regular 16 px serif text
  in a single run. Allow a positive whole-pixel `line-height` and paint
  color on either pseudo-element. Keep the text and the winning line
  heights in the browser reading. Exclude generated boxes, script edits,
  attribute selectors and rules that depend on later siblings. Refuse a
  first line on a wrapper because it can change the surrounding line box.

  To exclude wrapping, allow one em per ASCII letter, digit, space or
  period and require a letter or digit first. In the pinned face the
  widest of these characters is `W` at 15.1015625 px. The body has 784 px
  available, enough for 49 characters at this bound. Count a flex row's
  labels together and each implicit grid row separately. The bound limits
  admission only. The solvers use the line height without a glyph advance.

  Require one check for these flex items. A later check can observe
  progress text in the harness log and a taller body.

  In a single-line flex column, apply the same bound separately to each
  text item. The column must be a block directly under an unstyled body.
  It fills the available width or has a fixed content width. Each item
  stretches across that width. Subtract the item's borders before testing
  the fit. Exclude margins, padding, width limits, preferred ratios and
  generated content. Check only the column and item border-box and client
  heights. An unstyled paragraph with text and plain inline `code` can
  move the column without changing these heights. Exclude any measurement
  of the paragraph or its contents.
  Keep the text in both browser documents. The flex solver uses the line's
  block size for the [automatic minimum](https://www.w3.org/TR/css-flexbox-1/#min-size-auto)
  and the content basis. In a column capped at zero height, an item with
  a 13 px line can shrink to zero with a percentage minimum. An automatic
  minimum keeps it at 13 px. In an auto-height column, a `stretch` minimum
  lets an item with a zero basis keep a zero client height even when its
  content needs an 18 px line.

  [Nested flex columns](flex-columns.md#nested-flex-columns) can use an intrinsic minimum
  with a zero basis. Preserve the text baseline of each one-character
  item and require every row to fit the body. A final body script can
  construct the columns before one synchronous class check. Replay
  the script in both browser documents and check every generated rule.

  In an auto-sized inline flex row, a single vertical item can supply
  the row's width from its line height. Require automatic sizes, no size
  limits or borders, and mixed text orientation. The run must fit the
  [fallback inline size](https://www.w3.org/TR/css-writing-modes-4/#orthogonal-flows)
  of 600 px. Use a positive whole-pixel line height. For example, one
  22 px line gives the row a width of 22 px. A height limit could wrap
  the text and double the width. Adjacent rows can contain an empty
  vertical item of fixed dimensions. Check only widths. The browser
  replay also compares heights, so shortening the run must fail replay.

  A literal `.style.fontSize` assignment can resize verified Ahem text between
  checks. The browser reading preserves inherited sizes and unitless line
  heights so the same script resizes descendants. The layout transaction
  updates each affected element's text style. It refuses changes that require
  restyling anonymous boxes, generated content or measured leaves, or
  recomputing other declarations fixed in the reading.

  In [normal block flow](https://www.w3.org/TR/CSS22/visuren.html#block-formatting),
  a block of text can move a sibling and its descendants together. Leave
  the text unshaped only if all expectations measure border-box sizes in
  sibling subtrees or offsets from relatively positioned ancestors inside
  those subtrees. No check may measure the text block or its ancestors.
  For a single static check, an unstyled paragraph directly under the body
  may mix text with unstyled, text-only `strong` elements. Keep their
  `bolder` weight in the browser reading because it can change line breaks.
  A following `fit-content` block with a 100 px minimum width gives its
  empty `fit-content` child a 100 px basis for `min-width: 100%`.
  Allow `visible`, `auto` or `scroll` overflow and scrollbar properties on
  the root. When the root has visible overflow on both axes, the body
  may use these declarations too.
  A stable gutter on the body still requires `scrollbar-width: none`.
  Follow horizontal blocks containing block-level boxes and collapsible
  whitespace. The body may also have zero padding and plain `br` separators.
  Along the path to the text allow margins and an automatic, fixed or
  percentage width. Floats must stay inside independent formatting contexts
  below the body. A single fixed-width block after an unstyled text block
  can also contain floats in the outer context. Allow only empty unstyled blocks
  before the text, zero block margins on the group's children and no
  scripted edits. Each child must float or establish an independent
  formatting context. Check only border-box sizes inside that group.
  Exclude sticky, fixed and generated boxes. At every layout read, recheck
  the containing widths. Allow changes to width, height, a grid's flow or
  its items' order. The same size and offset restrictions apply to the
  original expectations and every assignment by an auto-placement helper.
  Both browser replays retain the text and check viewport overflow.

  On a static page a relatively positioned block grid directly under
  the body can move together with its absolute descendants. The same
  restrictions on local sizes and offsets apply. Exclude selectors that
  depend on later siblings. An existing harness log must be a unique,
  empty, unstyled `div` directly under the body with only its ID. When
  an author sheet supplies rules, require a single checker call. A later
  call can see a new log styled by rules absent from the reading.

  Several fixed-size, relatively positioned blocks may follow a plain
  text block on a static page. Require an unstyled root and body. Each
  group starts with an empty float that fits within its width and height.
  The remaining children are empty blocks or flow roots with fixed widths,
  stretched heights and nonnegative top margins. Use whole pixels. The
  float ends within its group, so the next group has the full width.
  Check only the children's border-box sizes and offsets from their group.
  A 70 px flow root fits beside a 30 px float in 100 px. At 71 px it
  moves below the float and keeps the same stretched height.

  On a static page, text blocks can move a sibling flex container without
  changing its items' client sizes. Require every check to read a client
  size on a direct item of a block-level flex container directly under
  the body. Exclude existing harness logs and selectors that depend on
  later siblings. The browser rounds the padding-box size independently
  of the item's position.

  A single float can also take its width from a replaced child after
  a height change. At each layout read, follow static, marginless horizontal
  blocks from a definite pixel height through pixel or percentage heights.
  Require automatic widths and one block-level replaced child in the float.
  Each block has only one child. The preceding paragraph can move the
  chain but cannot change the percentage basis.

  A text block's own size can also be independent of its lines. Check
  one axis per document under an unstyled root and body. Require horizontal
  flow, visible overflow, normal whitespace and plain serif text in leaf
  blocks. Exclude intrinsic widths, preferred ratios, floats, generated
  boxes and rules that depend on later siblings or style attributes. Both
  browser documents retain the text and must fit the viewport.

  Follow width through blocks and single-line flex columns. Aligned blocks
  need whole-pixel widths. Keep inherited `-webkit-` values of `text-align`
  (LLP 1186.000 S7.2). Auto-width column items must stretch without auto
  inline margins. In a 240 px column, a stretched item with a
  10% left margin and `max-width:60%` is 144 px wide. Check only border-box
  widths below the body and horizontal offsets from a relatively positioned
  block parent. An existing harness log must be an empty, unstyled `div`
  directly under the body with only its ID. Allow scripts to change only
  width or height and recheck the constraints at each layout read.
  An edit to an expectation could add a check on the unmeasured axis.

  For height, allow blocks and single-line flex rows directly under the
  body and block items in those rows. Require whole pixels for heights,
  vertical padding and row widths. Align inline flex rows to the top.
  A height limit can be in whole pixels or `stretch`. A row's intrinsic
  width could change that limit through percentage margins. Check only
  border-box heights and the client heights of direct body children.
  Refuse scripted edits.
  [CSS 2 §10.3.3](https://www.w3.org/TR/CSS22/visudet.html#blockwidth) ·
  [CSS Sizing 4 stretch fit](https://drafts.csswg.org/css-sizing-4/#stretch-fit-sizing) ·
  [CSS Flexbox §9.4](https://www.w3.org/TR/css-flexbox-1/#cross-sizing)

  An unstyled `pre` directly under the body can separate relatively
  positioned blocks. Leave its text unshaped only in static documents
  without floats or out-of-flow boxes. Every checked box must be inside
  a positioned sibling. Keep the original spacing and monospace font in
  both browser documents so a long line can fail the viewport check.

  An offset inside a sibling can still depend on that sibling's font.
  For a row of fixed-size inline containers in a block directly under the
  body, require baseline alignment and the default serif font. Check the
  published layout for a single line with at least 1 em of ascent. This
  puts the baseline beyond the default font's ascent. Its descent can
  still change the row's height, so exclude that measurement. Checks
  limited to the sizes of the fixed containers and their children can
  span several lines under the spacing rules below.

  A horizontal `inline-block`, `inline-flex` or `inline-grid` directly under
  the body may contain one replaced element with pixel dimensions. Check
  the container's width and the element's size. The line strut beside an
  inline image can increase the container's height. Refuse any check of
  that height or either box's position.
  [CSS 2 §10.8](https://www.w3.org/TR/CSS22/visudet.html#line-height)

  The only out-of-flow boxes allowed here are empty, absolutely positioned
  grids directly under the body. Require automatic sizes, bounds and insets,
  default self-alignment and fixed tracks, gaps and edges. The intrinsic
  minimum equals the maximum, so moving the static position changes only
  placement. Only the border-box size can be checked.
  [CSS Position 3 §4.1](https://drafts.csswg.org/css-position-3/#abspos-auto-size)

  Anonymous flex and grid items group contiguous text across comments and elements that generate no box. A box,
  including an out-of-flow box, separates runs. Runs made entirely of document
  whitespace are suppressed.
- **Fieldset baselines.** A flex or grid item can be a `fieldset` with
  one in-flow block `legend`. Both boxes have automatic preferred sizes,
  static positioning and the container's writing mode and direction.
  The fieldset can override its inline minimum. The legend has zero
  margins. Both boxes contain only the empty inline-block lines described
  under forced breaks, with each atom aligned to the baseline. These checks
  require a stable document with no script edits.

  The fieldset defaults to a 2 px groove border, 2 px inline margins,
  0.75 em inline padding, 0.35 em and 0.625 em block padding and a
  min-content inline minimum. The legend has 2 px inline padding.
  Selectors and the checker see document order. Layout places the legend
  over the block-start border and takes both baselines from the remaining
  content. With a 20 px legend, a 10 px border and 10 px padding, the
  first line starts 30 px from the fieldset's block-start edge.
  [HTML §15.3.12](https://html.spec.whatwg.org/multipage/rendering.html#the-fieldset-and-legend-elements) ·
  [CSS Align 3 §9](https://www.w3.org/TR/css-align-3/#baseline-rules)
- **Flex fieldsets.** A legendless flex fieldset can sit directly under
  the unstyled block body. Use horizontal left-to-right flow, zero padding,
  static or relative positioning and automatic or pixel sizes. Check only
  border-box sizes and offsets in one static call. An unstyled paragraph
  can contain one plain break if the checks are independent of its text.

  The [anonymous content box](https://html.spec.whatwg.org/multipage/rendering.html#anonymous-fieldset-content-box)
  takes the flex properties and 100% height. A 200 px minimum height
  leaves the column itself sized to its items. With a definite 200 px
  height, the column has room to center a 100 px item at y = 50 px.
- **Vertical baseline alignment.** The inherited `text-orientation: sideways`
  uses the alphabetic baseline without changing the writing mode or direction.
  Verify Ahem before measuring the ascent. In a vertical grid, a missing
  horizontal baseline then comes from the bottom border edge.
  [CSS Writing Modes 4 §4.2](https://www.w3.org/TR/css-writing-modes-4/#text-baselines)

  With `text-orientation: mixed`, a vertical line with a positive, even
  integer pixel line height has a central baseline halfway across the line.
  The converter can pass that height and baseline to the solver without
  measuring the word's advance. Each line must contain a single word of
  ASCII letters or digits in regular `serif` or `monospace`, with normal
  wrapping. Only an unstyled `br` may separate words.

  The unstyled body must contain one flex or grid container with a fixed
  width and automatic height. The items must occupy a single flex line
  or a grid with only automatic and fixed tracks. All items must be
  baseline-aligned with automatic sizes. A nested flex row or grid may
  contain a single unstyled text block.
  Refuse aspect ratios, percentage edges, bounds, generated boxes and
  scripted changes. Only the direct items' horizontal offsets may be checked.

  In a vertical flex column, the items may instead share the first
  baseline of horizontal words. Require `nowrap`, a fixed or automatic
  width and the same regular monospace size and line height throughout
  the group. Only vertical offsets qualify. Subtracting the common
  ascent shifts the group's baseline and every item's baseline by the
  same amount, so each offset stays the same.

  In either writing mode a nonwrapping flex column may contain an
  orthogonal HTML table with one row and one baseline-aligned cell.
  An unstyled block in the cell supplies the words. The item shares its
  first line with its peers, including the distance from the table edge
  through the border, padding, spacing and cell edges.

  Both browser documents retain the words, line breaks and font families
  and must fit the viewport.
  [CSS Align 3 §9](https://www.w3.org/TR/css-align-3/#baseline-rules) ·
  [CSS Writing Modes 4 §4.2](https://www.w3.org/TR/css-writing-modes-4/#text-baselines)
- **Grid placement.** A stretched block can contain an unmeasured label when
  fixed tracks determine its size. The grid must be a relatively positioned
  child of the body, with fixed explicit tracks and text-only items. If either
  implicit track list can depend on content, every item must occupy one cell
  in an explicit row, with automatic column placement in source order. When
  implicit columns can depend on content, any item that might reach one must
  have a definite width. The grid solver places and sizes every box.

  Checks may read border-box sizes below the body and offsets relative to a
  positioned child of the body. Floats, out-of-flow or generated boxes,
  scripted mutations and baseline alignment exclude this case. Both browser
  documents retain the labels and must fit the viewport.
  [CSS Grid 2 §8.5](https://www.w3.org/TR/css-grid-2/#auto-placement-algo) ·
  [CSS Grid 2 §11](https://www.w3.org/TR/css-grid-2/#alignment)
- **Absolute grid alignment.** A relatively positioned inline grid at
  the start of an unstyled body can align absolute children independently
  of later static blocks. Require an unstyled root, fixed tracks on both
  axes, verified Ahem in the grid and no in-flow grid items. Exclude
  `auto-fill` and `auto-fit` even beside fixed tracks. Check only
  direct children's border-box sizes and offsets from the grid.
  Leave only serif labels unmeasured in later static `div` blocks. Require
  visible overflow, normal white space and plain breaks. Measure verified
  Ahem text for viewport overflow. Exclude floats, generated boxes, edits,
  an existing harness log and selectors that depend on later siblings.
  Require a single checker call when an author sheet supplies rules.
  Keep the blocks, text and breaks in both browser documents.
  [CSS Grid 2 §10](https://www.w3.org/TR/css-grid-2/#abspos)
- **Anonymous blocks in the body.** Text and plain `br` elements can move a
  block-level flex or grid container without changing its internal layout.
  Require an unstyled root and body. Every other visible child element of
  the body must be a block-level flex or grid container.

  Leave the lines unmeasured only for checks inside relatively positioned
  boxes below the body. A check can read the box's own border-box size.
  An offset requires a positioned ancestor, which can be the container
  or an item inside it. For example, 25% left padding on a positioned
  flex item in a 240 px row places its child 60 px from the item's left
  padding edge, regardless of how many lines precede the row.
  Exclude floats, out-of-flow boxes, generated boxes, scripted changes,
  sticky offset checks, later-sibling selectors and an existing harness log.
  Both browser documents retain the text and breaks and must fit the viewport.
  [CSS 2 §9.2.1.1](https://www.w3.org/TR/CSS22/visuren.html#anonymous-block-level)
- **Vertical alignment.** Inline blocks, inline grids and inline flex containers
  accept `vertical-align: baseline`, `top` and `bottom`. The line solver aligns
  each box independently. Children start at the initial baseline alignment.
  [CSS 2 §10.8.1](https://www.w3.org/TR/CSS22/visudet.html#propdef-vertical-align)
- **Spacing between atomic inlines.** Measure spaces with the verified font
  whenever it is available. A space can wrap an atomic inline onto a
  new line without changing its available width. When the body mixes inline
  containers, replaced inlines or empty blocks, the solver can leave such
  spaces unmeasured if the checker observes only border-box sizes below the
  body and child offsets relative to a positioned atom. Require an unstyled
  root and body. Empty blocks in the default writing mode with static
  positioning can size themselves from a preferred ratio and borders. Floats,
  out-of-flow boxes, generated boxes and scripted mutations exclude this case.
  For body rows of inline containers alone, a script must leave expectation
  attributes unchanged and all possible check targets must satisfy the
  same geometry limits.

  Plain `br` elements and empty static blocks such as horizontal rules can
  separate rows of relatively positioned inline-blocks. Moving a row leaves
  each child's offset from its parent's padding edge unchanged. In standards
  mode, allow checks of absolute children's border-box sizes and local
  offsets when their parents have fixed pixel dimensions. Apply the same
  inset, writing direction and overflow alignment limits as for offsets on
  pages with positioned tables.
  The root and body must be unstyled. Exclude floats, generated boxes,
  script edits and checks affected by the harness log. Both browser
  documents retain the spaces and separators.

  A block in the body can group text-free inline containers with fixed
  sizes. Check only their border-box sizes or those of their direct
  children. The block's own height depends on wrapping.

  In a horizontal block with regular 16 px serif and normal line height,
  keep the pinned browser's 4 px spaces between baseline-aligned replaced
  inlines and inline-blocks in the line breaker. Require normal whitespace,
  nonnegative pixel margins on the boxes, no generated content in the
  row and no script edits. An inline-block can be empty or contain one
  empty block or inline-block. A container with a child must have visible
  overflow and the same line metrics as the row. Exclude block children
  that create scroll containers. The browser can use their synthesized
  baseline even when the child has no line of text.

  Keep these spaces between fixed-width inline blocks containing one flex
  container each. One static call can check flex widths there and in an
  unstyled body with an unstyled root. Count a leading empty `div#log`
  styled only as an inline-block with `line-height: 0` before a block flex
  container. Keep a visible log in independent body flow. Reject checks on
  the log, its detached contents and boxes its progress can resize or move.

  A 100 px canvas, a space and a 50 px inline-block fit a 154 px line.
  At 153 px the inline-block wraps. Its baseline comes from the last
  line if it has one, or the bottom margin edge otherwise.
  [CSS Text 3 §4.1](https://www.w3.org/TR/css-text-3/#white-space-processing) ·
  [CSS 2 §10.8.1](https://www.w3.org/TR/CSS22/visudet.html#leading)

  In a block with a fixed pixel width, an inline-block can shrink to the
  minimum contribution of a single replaced child. A cyclic percentage
  width or maximum width on the child resolves against zero for that
  minimum. If each inline-block's nonnegative whole-pixel side margins
  alone exceed the line width, intervening spaces collapse at line edges.
  In this case allow only border-box and client widths of the inline-blocks.
  Require normal wrapping in horizontal flow and no floats, generated
  boxes or script edits.
  Both browser documents retain the spaces and must fit the viewport.
  [CSS Sizing 3 §5.2.1](https://www.w3.org/TR/css-sizing-3/#replaced-percentage-min-contribution) ·
  [CSS 2 §9.4.2](https://www.w3.org/TR/CSS22/visuren.html#inline-formatting) ·
  [CSS 2 §10.3.9–10](https://www.w3.org/TR/CSS22/visudet.html#inlineblock-width)
- **Offsets inside floated grids.** An unstyled paragraph of plain text can
  move following floats without changing their local geometry. The solver
  can leave the paragraph text unmeasured when the checker observes only
  border-box sizes on a relatively positioned grid float and its direct
  children or child offsets relative to that grid. The root and any empty
  blocks before the paragraph must be unstyled. Generated boxes and absolute
  or fixed positioning exclude this case.

  For static checks, require an unstyled body and fixed inline sizes in
  the default writing mode. For track edits, the body may set margins and
  each grid must have an automatic inline size and a fixed block size.
  The paragraph cannot change the available width or the track limits.
  Allow breaks that clear both sides. Only the grids may receive track
  edits and checks. Check all expectation attributes for locality up front.
  Both browser documents keep the paragraph and must fit the viewport.
  [CSS 2 §9.5](https://www.w3.org/TR/CSS22/visuren.html#floats) ·
  [CSSOM View §7](https://www.w3.org/TR/cssom-view-1/#extensions-to-the-htmlelement-interface)
- **Forced breaks.** An unstyled, non-clearing `br` emits a forced break
  in a block or inline-block with normal white space. In a measured text
  run, each line contains ASCII letters or digits in verified Ahem, with
  optional internal spaces. The baseline cases above need no glyph advances.
  In horizontal flow, keep trailing absolute blocks with a top or bottom
  inset after the measured lines. A grid item's lines can extend below
  the grid's maximum height while the grid still supplies the bottom edge.
  In an atomic run, each line contains one empty, in-flow inline-block
  with the parent’s writing mode, nonnegative pixel margins, a definite
  block size of at least one parent em and no maximum block size. The
  parent has zero line height and its rounded strut contributes no
  descent. Keeping the break inline preserves both line baselines.
  Leading, trailing and consecutive breaks in these runs are refused.
- **Replaced content in flow.** Direct body text may form anonymous blocks
  between normal-flow containers of replaced elements. With an unstyled root
  and body, the lines can shift the containers vertically. Check only the
  containers' client widths and their replaced children's client sizes
  or bounding rectangle sizes, which stay the same under this shift.
  The converter refuses floats, positioning, generated boxes, style mutations
  and containers with automatic scrollbars in this case. Both browser documents
  retain the text and must pass the viewport checks.
  [CSS 2 §§9.2.1.1 and 9.4.1](https://www.w3.org/TR/CSS22/visuren.html#anonymous-block-level)
- **Local scroll geometry.** Text in an unstyled sibling block can move a
  scroll container without changing its size. With an unstyled root and body,
  the solver may leave that text unmeasured when every check observes a
  border-box size of a body-level scroll container, its direct child or a
  scrolling item of a body-level flex or grid container. Offsets are allowed
  only for direct children of relatively positioned body-level scroll
  containers. Floats, out-of-flow boxes, generated boxes and scripted
  mutations exclude this case. Both browser documents keep the text and
  whitespace and must fit the viewport.
  [CSS Overflow 3 §3.1](https://drafts.csswg.org/css-overflow-3/#overflow-properties)
- **Resizing scrollport content.** A script can flush layout, set the height
  of a child in an automatic scrollport by ID and check the horizontal offsets
  of items in a body-level flex container. A preceding unstyled paragraph
  may include unstyled `em` text. Its lines can move the row vertically
  without changing the available width. Refuse an intrinsic body width,
  which can depend on the paragraph. Require normal horizontal flow
  with static boxes, no floats or generated content, and an unchanged set
  of targets. Check these conditions again after the height edit. Keep the
  emphasized text in both browser documents.

  Preserve `visibility: hidden` and `visible` in the reading. Both keep
  the box in layout. Refuse `collapse`, which can affect flex line sizing.
  When a square inside a scrollport grows from 50 to 90 px, its flex item
  can grow by 40 px. In a 320 px row, the item's automatic side margins
  then fall from 135 to 115 px.
  [CSS Display 3 §4](https://www.w3.org/TR/css-display-3/#visibility) ·
  [CSS Flexbox §8.1](https://www.w3.org/TR/css-flexbox-1/#auto-margins)
- **Grid scrollports.** A body-level block with positive pixel dimensions,
  zero padding and automatic overflow can report its scroll height when
  its only child is a grid. Require horizontal left-to-right flow, static
  positioning on the block and only static or relatively positioned
  blocks and grids in its contents. Read the reachable height of the
  block from its published scroll geometry. A shifted descendant can
  extend it through the grid unless the grid clips the overflow.
  When only these scroll heights are checked, a sibling paragraph may
  move the block without changing its scrolling area.

  A grid with fixed pixel columns and gaps, row auto-placement and a
  vertical scrollbar can contain a single anonymous text item. Its
  min-content and max-content widths agree even if a word overflows
  the first column. Require only width checks on these body-level grids
  and no preferred ratio. Keep the text in both browser documents.
  Neither case permits scripted edits.
  [CSS Grid 2 §12.4](https://www.w3.org/TR/css-grid-2/#algo-init) ·
  [CSS Overflow 3 §2.2](https://www.w3.org/TR/css-overflow-3/#scrollable)
- **Float sizes after text.** A leading text block can move a group of floats
  down without changing the width available to them. The solver can leave
  that text unmeasured when every check reads a border-box size on a float
  or its descendants. The root, body, text-only block and any earlier empty
  blocks must be unstyled and use the default writing mode. Only floats and
  breaks that clear both sides may follow in the body. Scripted changes,
  generated boxes and boxes with absolute or fixed positioning exclude this case.
  Both browser documents keep the text and must fit the viewport.
  [CSS 2 §9.5](https://www.w3.org/TR/CSS22/visuren.html#floats) ·
  [CSS 2 §10.3.5](https://www.w3.org/TR/CSS22/visudet.html#float-width)
- **Block alignment between labels.** Plain text on a separate line can move
  a fixed-size inline-block without changing a child's offset from it.
  The root must be unstyled and the body may have only margins in the
  default writing mode. Unstyled `br` elements separate label lines from rows
  of relatively positioned inline-blocks with fixed pixel dimensions.
  The same restrictions on local geometry, floats, generated boxes and
  scripts apply. The solver leaves the labels unmeasured. Both browser
  documents keep them for viewport checks.
  [CSS Align 3 §4.4](https://www.w3.org/TR/css-align-3/#overflow-values) ·
  [CSS Align 3 §6.1.1](https://www.w3.org/TR/css-align-3/#justify-block)

## Comparison

The following expressions are from the pinned `resources/check-layout-th.js`.
The assertion is `assert_equals` in `resources/testharness.js`, which checks
type and then SameValue. Empty attributes are skipped. For a nonempty numeric
attribute the checker succeeds when the difference is strictly under 1.
At exactly 1 it takes the equality path and fails. It coerces the attribute
with JavaScript `Number` rules, so whitespace-only input means zero and
a nonnumeric attribute fails against a finite CSSOM observation.

| Order | Attribute or step | Pinned expression | Observation |
| --- | --- | --- | --- |
| Before checks | Selector | `document.querySelectorAll(selectorList)` | Snapshot at the call, in document order |
| Per selected node | Visit | `checkExpectedValues(t, node.parentNode, prefix)`, then `checkSubtreeExpectedValues(t, node, prefix)` | Parent, then the selected node and descendants in preorder. Require an expectation per target except for the isolated flex progress log and grids awaiting their first track edit. Limit all calls together to 65,536 visits. |
| Per visited node | Keys and presence | `assert_true(validData.has(name), name + " is a valid data attribute")`, then `output.checked \|= !!result` | Recognized keys, with the checker's `data-test*` exception |
| 1 | `data-expected-width` | `assert_tolerance(node.offsetWidth, expectedWidth, ...)` | Snapped border-box width |
| 2 | `data-expected-height` | `assert_tolerance(node.offsetHeight, expectedHeight, ...)` | Snapped border-box height |
| 3 | `data-offset-x` | `assert_tolerance(node.offsetLeft, expectedOffset, ...)` | Horizontal offset |
| 4 | `data-offset-y` | `assert_tolerance(node.offsetTop, expectedOffset, ...)` | Vertical offset |
| 5 | `data-expected-client-width` | `assert_tolerance(node.clientWidth, expectedWidth, ...)` | Viewport width for the root, padding-box width for other boxes |
| 6 | `data-expected-client-height` | `assert_tolerance(node.clientHeight, expectedHeight, ...)` | Viewport height for the root, padding-box height for other boxes |
| 7 | `data-expected-scroll-width` | `assert_tolerance(node.scrollWidth, expectedWidth, ...)` | Rounded reachable scroll width under size containment, zero without a box |
| 8 | `data-expected-scroll-height` | `assert_tolerance(node.scrollHeight, expectedHeight, ...)` | Rounded reachable scroll height under size containment or around a grid, zero without a box |
| 9 | `data-expected-bounding-client-rect-width` | `assert_tolerance(node.getBoundingClientRect().width, expectedWidth, ...)` | Fractional border-box width |
| 10 | `data-expected-bounding-client-rect-height` | `assert_tolerance(node.getBoundingClientRect().height, expectedHeight, ...)` | Fractional border-box height |
| 11 | `data-total-x` | `var totalLeft = node.clientLeft + node.offsetLeft;` | Horizontal offset plus client-left border |
| 12 | `data-total-y` | `var totalTop = node.clientTop + node.offsetTop;` | Vertical offset plus client-top border |
| 13 | `data-expected-display` | `var actualDisplay = getComputedStyle(node).display;` | Exact computed display string |
| 14 | `data-expected-padding-top` | `actualPaddingTop = actualPaddingTop.slice(0, -2);` | Exact string after removing `px` |
| 15 | `data-expected-padding-bottom` | `actualPaddingBottom = actualPaddingBottom.slice(0, -2);` | Exact string after removing `px` |
| 16 | `data-expected-padding-left` | `actualPaddingLeft = actualPaddingLeft.slice(0, -2);` | Exact string after removing `px` |
| 17 | `data-expected-padding-right` | `actualPaddingRight = actualPaddingRight.slice(0, -2);` | Exact string after removing `px` |
| 18 | `data-expected-margin-top` | `actualMarginTop = actualMarginTop.slice(0, -2);` | Exact string after removing `px` |
| 19 | `data-expected-margin-bottom` | `actualMarginBottom = actualMarginBottom.slice(0, -2);` | Exact string after removing `px` |
| 20 | `data-expected-margin-left` | `actualMarginLeft = actualMarginLeft.slice(0, -2);` | Exact string after removing `px` |
| 21 | `data-expected-margin-right` | `actualMarginRight = actualMarginRight.slice(0, -2);` | Exact string after removing `px` |
| Numeric | Tolerance | `if (isNaN(expected) \|\| isNaN(actual) \|\| Math.abs(actual - expected) >= 1)` then `assert_equals(actual, Number(expected), message);` | JavaScript number coercion followed by the strict tolerance and equality fallback |

[CSSOM View](https://drafts.csswg.org/cssom-view/#extensions-to-the-htmlelement-interface)
defines the offset-parent walk and the padding-edge origin. The walk stops
at the body or a nearer positioned ancestor. For a static box it also stops
at an HTML table or cell. Fixed boxes use the initial
containing block and the body's own offset is zero. For the body as offset
parent, the reader uses the browser's canvas origin when it is static and its
border-box origin when it is positioned.
[Chromium's body offset handling](https://chromium.googlesource.com/chromium/src/+/9e85c2dcfd5346dc545992315b13e8cac5ce3155/third_party/blink/renderer/core/layout/layout_box_model_object.cc#1054)

The pinned browser rounds each offset size from the border box and each
client size from the padding box, independently of the box's origin. A
200.5 px scrolling block with a 3 px right border at x = 0.5 px reports
`offsetWidth` 204 and `clientWidth` 201. The measured gap is 3 px.

For absolute and fixed boxes, the converter keeps the display before
blockification for the static position (CSS 2.2 §10.3.7). The browser
reading uses that display too. A check of `data-expected-display` still
observes the computed display. Anonymous text shares the line’s bidi
context and introduces no inline box edge around words. Either an extra
isolate or a box edge can change which line holds the static position
and how much space remains for `stretch` (CSS Writing Modes 4 §2.2 and
CSS Text 3 §5.1).

For `position: sticky`, each check uses the current layout's sticky constraints
at zero scroll. The checker adds the box's shift before rounding its offset.
A descendant and its offset parent move together. The shift leaves their
relative offset, box sizes and scrollable overflow unchanged. A sticky
box's own offset can change when text moves its parent within the scrollport.
Checks of that offset require measured paragraph text before floated grids
and measured spaces between atomic inlines. Even an empty inline-block
shares its line with a strut from the parent font. Its height can move a box
beside a float or into another flex column. Checks on either axis require
those metrics and rule out treating a body `<br>` as a zero-height separator.
The converter refuses sticky root and body boxes, non-atomic inlines,
`display: contents`, automatic margins, padded scrollports and nested sticky
boxes in the same scrollport.
It also refuses percentage margins when the sticky box and its containing
block have perpendicular inline axes. The projection uses the box's own
inline basis for those margins.
[CSS Position 3 §3.4](https://www.w3.org/TR/css-position-3/#sticky-pos)

Padding and margin string checks accept integer pixel lengths. For a
visible in-flow grid item they also accept percentages that resolve to
whole pixels. Read padding from the published fragment and resolve
margins against its grid area's inline size after each layout. All four
sides use that basis, including on an orthogonal item. For a visible
absolute descendant, also accept whole-pixel percentage padding when
the grid establishes its containing block. Resolve lines in that grid
even through static ancestors. Compare the resulting string exactly
after removing `px`.
[CSS Grid 2 §6.4](https://www.w3.org/TR/css-grid-2/#item-margins) ·
[CSS Grid 2 §10.1](https://www.w3.org/TR/css-grid-2/#abspos) ·
[CSSOM §9](https://drafts.csswg.org/cssom/#resolved-values)

For `auto` margins, require a non-replaced block or flow root directly
inside another such box. The DOM, layout tree and published fragment
must agree on the parent.
Keep automatic margins in layout units until the CSSOM read. The pinned
browser converts the result to single-precision pixels before formatting
six significant digits. For example, 524288.515625 px rounds to 524288.5 px
and prints as `524288`. Compare the strings exactly and refuse exponential
notation.

- In horizontal block flow, measure a static, non-floating box from its
  parent’s content edges. A float narrows the space for placement and
  counts in the distance back to that edge. Automatic block-axis margins
  are zero. [CSS 2 §10.3.3](https://www.w3.org/TR/CSS22/visudet.html#blockwidth)
- For an absolutely positioned box, require a positioned parent. Measure
  from its padding edges after applying the insets. If the insets cross,
  keep the parent’s start inset and leave zero space between the insets.
  An automatic inset makes automatic margins on that axis zero.
  [CSS Position 3 §4.2](https://drafts.csswg.org/css-position/#abspos-margins)

Keep a viewport meta element only with `width=device-width` and
`initial-scale=1`, once each, in either order. Both documents must still
pass the viewport checks at every call.

The layout viewport is 800 by 600 CSS px. Root overflow, or body overflow
when the root is visible on both axes, propagates to the viewport. The
source box then has used overflow visible. Both the margin edge and visible
descendant overflow must fit. Measure the end margin from the border edge.
Bound percentage and `calc()` margins by the widest box or the viewport.
Check the left edge too when the root or body is right-to-left.

An inner scroll container clips its contents at the scrollport. Its border
box and end margins still count toward viewport overflow. A live replay
checks that downward overflow in an `overflow: auto` box leaves both client
dimensions unchanged in the pinned browser. Admit horizontal automatic
overflow on the size-contained scrollports above and on flex items with
zero minimum sizes, automatic overflow on both axes and one child with
positive pixel sizes. Require both item and child to be static, in-flow
blocks in horizontal left-to-right flow. Negative automatic scroll
origins remain unsupported.
[CSS Overflow 3 §2.2](https://www.w3.org/TR/css-overflow-3/#scrollable) ·
[§3.3](https://www.w3.org/TR/css-overflow-3/#overflow-propagation)

The pinned profile reserves no space for scrollbars. On macOS and Linux
the launcher selects `OverlayScrollbar:mode/overlay` in Chrome. Hiding
classic scrollbars still reserves 15 px per edge when the root requests
a stable gutter on both sides.

The live replay checks forced scrollbars on the root and the body. Even with
`scrollbar-gutter: stable both-edges` on the root, `100vw` by `100vh` remains
800 by 600 px. Thin overlay scrollbars also leave both client dimensions
unchanged. Inner scroll containers receive the computed overflow pair and
zero gutter insets. The browser reading retains the gutter policy. For
inner boxes, allow `scrollbar-gutter: stable` with `scrollbar-width: none`
or on the size-contained scrollports above with automatic overflow.

Visible inline geometry requiring fragment unions and other
unavailable CSSOM values are refused. The ledger preserves the first difference
in checker order and counts expectation occurrences, including repeated visits.
Layout families are assigned in the order positioned, grid, flex, block.
