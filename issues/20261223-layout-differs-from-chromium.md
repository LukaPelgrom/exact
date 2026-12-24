# Layouts that differ from Chromium by choice

**Status** Open · 2026-12-23

**Systems** Layout (`layout/grid/src/lanes.rs`, `layout/grid/src/lib.rs`)

**Related** LLP 1186

The cold and general solvers agree on each case, and follow the specification where Chromium 156
does not.

## How often each occurs

Random trees that differ from Chromium, of every 10,000 with a grid, a block or grid lanes at the
root. The trees nest up to three containers of any of these kinds and flex, and use percentages,
sizing keywords, spans, baselines, right-to-left text and absolute boxes far more often than pages
do. A rate below 1 comes from 100,000 trees or more.

| Difference | Grid | Block | Lanes |
|---|---|---|---|
| Percentage inset of a relative item in a lane | 34 | 30 | 299 |
| `justify-self: baseline` in a right-to-left container | 4 | 6 | 38 |
| Static position of an absolute box in an aligned lanes item | 0 | 0 | 23 |
| Percentage padding or height in an item stretched along its lanes | 0 | 0 | 2 |
| `auto-fit` in lanes | 0.2 | 0 | 1.5 |
| Rows repeated to fill a height that the parent assigns | 0.7 | 0 | 0.3 |
| Baseline alignment with percentages | 0.2 | 0 | 0.1 |
| Baseline space beside an authored minimum in lanes | 0 | 0 | 0.5 |
| Sparse placement after an item over several rows | 0.1 | 0 | 0 |
| Free space shared among implicit tracks | 0.1 | 0 | 0 |
| Lanes with a negative automatic height | 0 | 0.1 | 0.1 |

Without these cases no block, grid or lanes difference is left in 200,000 trees of each kind. What
still differs there is inside flex containers: 9, 4 and 5 trees of the 200,000.

The trees above have no wrapping flex columns. With them, 14 flex, 5 grid, 1 block and 1 lanes tree of
10,000 differ, nearly all in the width of an item of such a column. Firefox agrees with Exact on each
it can lay out.

Trees with `calc()`, `min()`, `max()` and `clamp()` in place of half their percentages differ no more
often than trees without.

The trees also have no floats, tables, vertical text, subgrids, scroll bars, fragmentation or
`flow-tolerance` other than 0. The gaps that LLP 1186.000 names are not counted.

Trees with images or aspect ratios differ more often. Of 10,000 of each kind, without the differences
in the table:

| Trees with | Grid | Block | Lanes | Flex |
|---|---|---|---|---|
| Aspect ratios | 38 | 31 | 37 | 16 |
| Images | 36 | 0 | 4 | 5 |

Not all of these are by choice. The ones that are stand under "Images and aspect ratios" below.

One more difference is in the cold path alone; the general solver agrees with Chromium. An item of a
wrapping column can be widened by a percentage width or maximum around a box of fixed width that
grows. Chromium then breaks the column's line at its content height, and the cold path keeps it
(LLP 1186.001): 2 of 100,000 trees made for this shape.

## Each difference

- A percentage inset of a relatively positioned item in a lane, `left` or `right` in column lanes and
  `top` or `bottom` in row lanes, resolves against the lane, which is the item's containing block in
  that axis (CSS Grid 3 §4.4). Chromium resolves it against the container's size, but the item's own
  size against its lane.
- A percentage padding or height in an item that stretches along its lanes resolves against the
  item's containing block (CSS Box 4 §4, CSS Sizing 3 §5.1). Chromium lays the item out again with
  the item's own size in place of its containing block.
- The static position of an absolute box in an item moves with the item when the item aligns along
  its lanes (CSS Position 3 §4.1). In Chromium it stays where the item was before.
- `auto-fit` keeps the repeated tracks that items can fill (CSS Grid 2 §7.2.3.2). With implicit
  tracks before the first line, Chromium keeps tracks at the end of the repetition instead. An item
  that the lanes place also sizes each track it could take (CSS Grid 3 §3.4); in Chromium it does not
  size the repeated tracks that only an item with a set place keeps.
- An item with `justify-self: baseline` in a right-to-left container is measured at its used width
  (CSS Grid 2 §11.5). Chromium measures it at its max-content width.
- Row lanes with `repeat(auto-fill, ...)` rows, inside other row lanes, get their width from the
  number of rows that fit their own row's height, which is definite by then (CSS Grid 2 §6.2, §7.2.3.2).
  Chromium's lanes measure that width as if one repetition fitted, so two 200px texts in two lanes
  are in a box 400px wide. A grid around the same lanes gives 200px in Chromium too.
- An item placed automatically goes to the first free place after the one before it (CSS Grid 2
  §8.5, "sparse"). After an item over several rows whose column was automatic too, Chromium can skip a
  row that has room: in three columns, with an item in the first, one over three rows, and one at
  column 2 and row 2, an item over two columns fits row 3. Chromium puts it in row 4.
- An implicit track is maximized by itself (CSS Grid 2 §12.6). Chromium first shares the free space
  among groups of equal tracks and counts a run of implicit ones as one group: in 320px, a `1fr`
  column, a 200px text and a 200px text over three implicit columns get 0, 120 and 200px here, and
  20, 100 and 200px there.
  What an item over several tracks adds to them is shared the same way.
- Grid lanes are never less than 0px high (CSS Sizing 3 §2.1). In Chromium, items whose negative
  margins take more than the gap after them give their lanes a negative automatic height, which moves
  the boxes below up. At -1px it also drops their `min-height`.
- `justify-self: baseline` leaves an item's percentage margins and padding to resolve against its area
  (CSS Box 4 §3, §4). Chromium lays such an item out with the size it had while they were unknown: with
  `margin-bottom: 10%` in a row 74px high and 320px wide it stretches to 74px, not to 42px. The same
  happens to an item with `align-self: baseline` in row lanes when a `max-width` or padding of the
  lanes, or a margin or width of the item, is a percentage.
- The space that sharing a baseline puts before an item counts in lanes as it does in a grid, where it
  does not add to an authored minimum. Chromium adds it to one in lanes if the lanes place the item, or
  the one it shares the baseline with.
- The flex base size of a grid is its content's size without its `min-width` or `min-height` (CSS
  Flexbox 1 §9.2, step 3). Chromium stretches the grid's automatic tracks to that minimum (CSS Grid 2
  §12.8) and takes the result as the base: in a column 200px high, a grid at `min-height: 60px` and a
  box, both with 20px of content and `flex-grow: 1`, are 120 and 80px high there, and 100px each here
  and in Firefox. This is about 1 of 10,000 trees with flex at the root.
- An item of a wrapping flex column that does not stretch fits its content into the container's width
  (CSS Flexbox 1 §9.4, step 7). In Chromium it can be as wide as its line: next to a box 150px wide in a
  column 136px wide, a 200px text is 150px wide there, and 136px here and in Firefox.
- A scroll bar takes no room, as on iOS, Android and a Mac with a trackpad, where it is drawn over
  the content. Chromium on Linux and Windows takes 15px from a box with `overflow: scroll`, and from one
  with `overflow: auto` whose content is larger. Whether hosts with such bars should take the room is
  open.

## Images and aspect ratios

The numbers count the trees among 80,000, with a grid, lanes, flex or block at the root and either
ratios or images. Firefox agrees with Exact on each, unless the line says otherwise. It has no grid
lanes to compare.

- 19 trees: a `box-sizing: border-box` with a ratio, padding or a border and no content is as wide as
  its padding and border when it is sized to its content (CSS Sizing 3 §5.1). In Chromium it is as wide
  as the ratio makes its vertical edges: `padding: 10px 0` at 2:1 gives 40px, and 0 here.
- 15 trees: lanes and grids with a ratio can be higher than it gives, since they are no less high than
  their content (CSS Sizing 4 §4.3). `align-content` shares the space of that final height. Chromium
  uses the height from the ratio: 80px of text in lanes 60px wide at 3:2 starts at -40px with
  `align-content: end`.
- 9 trees: the percentage rows and row gaps of such a grid keep the size they have at the height that
  the ratio gives. Chromium resolves them again against the final height: at 60px
  and 3:2, `grid-template-rows: 50% auto` with 80px of text gives a first row of 20px here and 50px
  there.
- 6 trees: a grid item with a ratio, holding a box with a ratio and a percentage height, keeps the
  width of its column. Chromium takes the inner box's width as the item's minimum and lays both out
  again larger: in a 320px column, a 1:2 item around `height: 50%` at 3:2 is 480 by 960px there and
  320 by 640px here.
- A percentage height without a basis gives a flex container or a grid with a ratio no minimum height
  from its content. This follows Chromium, as blocks do. CSS Sizing 4 §4.3 gives the minimum, and so
  does Firefox for blocks and grids.
- Without a width, a grid takes the percentages of repeated tracks from its minimum width, as
  Chromium does. CSS Grid 2 §7.2.3.2 names no basis, and Firefox takes none.
- 1 tree: `align-content` in a flex container differs by 0.22px, from another order of rounding.
- 1 tree: a grid 44px wide with a 74px row, an image at `height: 50%` and wrapped text is 106px high
  here and in Firefox, and 154px in Chromium.
- 1 tree: an image with `max-width: 100%` adds nothing to a `min-content` grid or an automatic lane
  (CSS Sizing 3 §5.2.2). In Chromium it adds its natural width if it has `width: max-content`, and
  nothing with any other width.
- 2 trees are not settled, since all three differ: `min-block-size: max-content` on a grid 6px high
  with images at 100%, and an empty box at 3:2 in a grid at 1:2 in a grid 300px wide, where the inner
  grid is 900px wide in Chromium and 300px here and in Firefox, with a box 900px wide here and 300px
  in Firefox.

## Controls, canvases and positioned boxes with a ratio

Unless the line says otherwise, these are gaps and not choices.

- A border that an author writes on a checkbox: Chromium and Firefox draw their own checkbox and leave
  the border out. A web page made by Exact does so too, and a native host should show the border.
- A height limit of a canvas does not reach its automatic width: `max-height: 30px` gives 300 by 30 px,
  and 60 by 30 px in both browsers; `min-height: 200px` gives 300 by 200 px, not 400 by 200. With
  `box-sizing: border-box` its limits are off by the padding. Without a width it is not stretched across
  a flex column, and a width of `min-content` or another keyword differs.
- By choice, a range 10px wide at 2:1 keeps the height of the platform's range. The browsers make it 5px
  high.
- An absolute box with a width, a height and a ratio is at least as wide as its content:
  `width: 10px; height: 20px` at 16:9 around a box 44px wide is 44px wide. Chromium does this too, and
  Firefox gives 10px, as CSS Sizing 4 §4.3 does, since the ratio does not set the width. For a control,
  and with `overflow: clip`, both browsers give 10px.
- By choice, an absolute control with `top`, `bottom` and a ratio but no width is at least as wide as its
  content, as other boxes are in Chromium. Both browsers give the control the width from the ratio.

## Out of an app's reach

A table keeps its size when a `tbody` or `tr` is removed and the boxes in it are not. No turn an app
can make does this: a removed row takes everything in it along (`retire_row` in
`engine/core/src/keyed.rs`). Only a direct call of `Turn::remove` with that one box can.
