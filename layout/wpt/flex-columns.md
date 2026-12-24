# Flex items and lines

## Flex basis

Keep the grow and shrink factors together. A unitless
zero can be a factor. Discard a static `flex: 1 0% 1` before the cascade
and refuse the same scripted assignment.

On an in-flow item, `content` measures the content even when `auto`
would use a preferred main size. A definite cross size can supply the
basis through an aspect ratio. With `stretch`, fit the margin box to the
container's inner main size, using content if that size is indefinite.
In a 120 px row, 20 px of margins and 20 px of padding and borders
leave an 80 px shrink weight. Beside a 120 px item with the same shrink
factor, the two border boxes measure 52 px and 48 px.
[Flexbox §7.1](https://www.w3.org/TR/css-flexbox-1/#flex-property) ·
[§7.2.3](https://www.w3.org/TR/css-flexbox-1/#flex-basis-property) ·
[CSS Sizing 4 §3.2](https://drafts.csswg.org/css-sizing-4/#stretch-fit-sizing)

## Balanced wrapping

Accept `balance` alone or beside `wrap` or `wrap-reverse` in either order.
In `flex-flow`, the direction goes before or after the complete wrap value.
Refuse `nowrap balance` and explicit line counts.

With a positive main size, the [flex solver](../flex/src/layout/balance.rs)
keeps the greedy line count and minimizes the sum of squared unused
space across lines. At zero, pinned Chrome gives each item its own
balanced line, even when two zero-width items have no gap.

At a line break, Flexbox 2 §9.7 puts a zero-size item on the preceding
line if it fits there. Pinned Chrome can place it on the next line to
reduce the squared error. For widths of 90, 0 and 80 px in a 100 px row
with 10 px gaps, the last two items share a line. Both lines use 90 px.

Four 25 px items in a 100 px row with 10 px gaps split two per line.
The replay checks the third item's offset because ordinary wrapping
puts it on the first line without changing the container's height.
Count a negative outer size as zero only when choosing breaks. Signed
margins still affect the free space each line distributes.
[CSS Flexbox 2 §9.7](https://drafts.csswg.org/css-flexbox-2/#algo-balance)

In an `inline-flex` row, the same four items give a max-content width
of 100 px with a 10% column gap. Pinned Chrome uses zero for the gap
when measuring that width and 10 px when breaking lines. Ordinary and
balanced wrapping use the fitted width whether the parent supplies it
or the row fits itself.

A 2∶1 ratio turns a fitted 120 px width into a 60 px height. With
three 40 px items at 25% height and a 10% gap on each axis, the last
item starts the second line. The 6 px line gap leaves 54 px to divide
between the two lines, so that item starts 33 px from the top.

The harness counts checks across the whole call. A single call during
parsing can select every in-flow item in document order and check
border-box sizes on just some of them. Require one flex container,
visible items without descendant elements, no existing log and no
selectors that depend on later siblings. Visit every item in both
browser documents and validate every key. A 150 px item can occupy
the first line alone even when all three width checks apply to the
second line.

The solver uses the root's padding box for the
[initial containing block](https://www.w3.org/TR/CSS22/visudet.html#containing-block-details).
For a flex box, wrapper or descendant positioned against the viewport,
require a borderless root whose measured inline size fills the viewport.
Centering a 300 px row in a 400 px root would put it at 50 px. The
800 px viewport puts it at 250 px. A local containing block can still
position the row at 50 px.

The root's block size comes from the document. Refuse dependence on
the viewport's block size for sizing or placement. In horizontal
writing, even a 20 px row needs the viewport height for `top:50%` or
a bottom anchor. In vertical writing, a box with `width:50%` needs
the viewport width. In `vertical-rl`, two automatic horizontal insets
can put the static position at the right edge of the viewport.

After parsing, the harness can append its log before measuring the
first target. A positioned body can then grow and stretch a row from
0 to 18 px, even through a positioned wrapper. Check the containing
block at each call, including scripted calls. A pixel block size with
automatic or pixel limits stays fixed. An intrinsic minimum can let
the body grow even when its preferred block size is zero.

Between opposing insets, default alignment can shift an overflowing
margin box toward the containing block's padding edges. In a 10 px
container with zero insets, changing `align-self:unsafe center` to
`align-self:center` moves a 20 px row from −5 px to 0 px. Resolve the
preference again after each style edit, including `place-self`.

With 4 px insets in that container, a stretched box starts at 4 px
when it fits the 2 px space. An 8 px width moves it to 2 px and a
20 px minimum moves it to 0 px. Refuse explicit `unsafe` with `left`,
`right`, `self-start` or `self-end` on positioned boxes. These edge
values store only whether alignment is safe, so they lose the
distinction between default and unsafe overflow.
[CSS Align 3 §4.4.1.2](https://drafts.csswg.org/css-align-3/#auto-safety-position)

For a positioned flex child, `align-self` sets the static position
on the flex cross axis. Between opposing insets it also aligns the
child on the containing block's block axis. In a right-to-left
column, `self-start` on a left-to-right child can mean left on the
first axis and top on the second. Keep the edge for both decisions.
Refuse explicit `safe` on `align-self` if either axis uses a static
position. The static rectangle cannot express safe overflow, and
orthogonal writing modes can make either axis depend on it.

## Nested flex columns

An inline flex column can contain a second flex column as its sole item.
Both columns use automatic sizes and a single flex line. A zero flex
basis can still produce a positive height. With 1 px borders, a 6 px
basis limited by an 18 px line and a 27 px basis give the inner column a
49 px intrinsic minimum. A zero minimum lets it shrink to its zero basis.

## Resizing a column

A block flex column can fill the body and stretch its items to that
width through several changes of height. Require one flex line at each
level. A block item with `overflow-y:hidden` can hold an unstyled `ul`.
Each `li` must be a direct child of the list.
The [outside marker](https://www.w3.org/TR/css-lists-3/#list-style-position-property)
leaves the text the full width after the list's 40 px indent. In regular
16 px serif, bound each ASCII letter, digit, space and period by one em
to exclude wrapping. Keep the list, markers and text in browser replay.

Give the block solver each list item's line height. Three 18 px lines
and two 16 px list margins give an 86 px content basis. When an inner
column has `max-height:100%`, changing the body height from 24 px to
70 px lets the inner column grow to 70 px. At 125 px the column needs
only 86 px. Apply each nonnegative pixel height or unitless zero
through the style transaction and honor every layout read. Refuse a
nonzero number that rounds to zero during parsing. Otherwise an invalid
write such as `height:1e-46` could clear a previously set height.
Allow one check of column and item heights.

Require standards mode, horizontal left-to-right flow, default line
height and normal whitespace. Allow only `height` on the root and body.
Replay would turn `block-size` into `height` before a script could write
the physical property, losing the order of the declarations.
Exclude nested lists, authored list styles, generated boxes and an
existing harness log. Refuse selectors that can change when the script
writes a style or the harness adds its log.

## Text and the body line

Each inner item holds one ASCII letter or digit in regular 16 px serif.
The character cannot wrap, so the [reader](tests/model/first_line/flex_items.rs)
uses the line height for the item's block contribution. Check only
border-box and client heights.

Keep the text baseline even when flex sizing shrinks the item below
its line height. At the end of a column, a 6 px item with an 18 px line
can add 12 px to the surrounding line box. The first baseline comes
from the item at block-start. With `column-reverse` this is the last
item in flex order.

Whole columns can wrap in the body. Require each row to fit using the
widest item in each column, all horizontal borders and 4 px per collapsed
space. In the pinned face a digit occupies 8 px and 16 px bounds each
letter. Use these bounds only to exclude wrapping. A single unstyled
`br` may end a row. A standalone break would add an unmeasured line box.

[CSS Flexbox §4.5](https://www.w3.org/TR/css-flexbox-1/#min-size-auto) ·
[CSS Flexbox §8.5](https://www.w3.org/TR/css-flexbox-1/#flex-baselines)

## Constructing the columns

A final body script can build these columns in nested `for…of` loops
over literal strings. Each combination fills one [template](tests/mutations/columns.rs)
of locally declared `div` elements. A shallow clone copies the inline
style and height expectations, leaving out text and descendants.
An append consumes the detached child. One loop can append a `br`
after each group.

Allow up to eight lists, 256 combinations and 16 elements per template.
The expanded tree may contain at most 1,280 new elements, counting each
break at its own loop depth. Require an unstyled document with at most
an empty harness log before the script and one final class check.
The check runs synchronously while the document is still parsing, so
the harness can fill an existing log but cannot append one yet.

## Cloning a flex item with a canvas

A detached flex box can contain an item with a square canvas. The
[script reader](tests/mutations/construct.rs) tracks the classes and
basis at each deep clone. The three literal lists select a container
class, an optional item class and a basis keyword. Limit their product
to 256. Each clone keeps both expected dimensions and its own canvas.

A stretched cross size supplies the percentage basis for the canvas.
In a 50 px square container, a canvas at 100% of that size contributes
50 px on the main axis through its natural ratio. Check both axes
with automatic and explicit stretch in rows and columns.

Only the clones have classes. Require selectors to start with a class
and exclude attribute selectors and pseudo-elements. The wrapper and
the optional empty log that follows it keep their default styles.

[Flexbox §9.2](https://www.w3.org/TR/css-flexbox-1/#line-sizing) ·
[Flexbox §9.8](https://www.w3.org/TR/css-flexbox-1/#definite-sizes)

## Replaying constructed boxes

The converter expands only the solver input. Keep the wrapper and its
following siblings in the markup. The original script creates each box
in both browser documents. The [reading](tests/reading.rs)
selects each new element by child position, resets the script's inline
declarations and applies the converter's styles with `!important`.

A script can also copy a group already in the body. Select it by
one class, add a different class to each group and write a literal
`dataset.expectedHeight` to each matching descendant. Insert the copy
right after the original and check the same class once. Count every
cloned node and write toward the 256-action limit. Require a single
template of `div` and `span` elements without IDs, earlier expectations
or important inline styles. Both browser documents start with one group.
Use the template's inline declarations in both cascades. Omit the raw
`style` attributes from the reading and apply the computed declarations
to each group by position. This preserves a 1 px left border overriding
a 3 px border shorthand even when the CSSOM returns an empty shorthand.

The replay captures the reading's stylesheets at `DOMContentLoaded`,
before the harness appends its results stylesheet. It checks the number
of parsed rules and parses each generated declaration in isolation.
Otherwise the reset can hide an invalid declaration by giving its
property the value `revert`.

[DOM §4.4](https://dom.spec.whatwg.org/#dom-node-clonenode) ·
[CSS Cascade 5 §7.3](https://www.w3.org/TR/css-cascade-5/#defaulting-keywords)
