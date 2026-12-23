# Size containment

A horizontal inline block directly under an unstyled body can use
`contain: size`. An empty `div`, `span` or
`button` may have a generated block. Keep the button's native font
and default border box. Its generated block can use root-relative
lengths. Lengths in `em` depend on the unmeasured native font and
can change overflow even when the button's size stays fixed.
Each axis of `contain-intrinsic-size` takes
`none` or a nonnegative pixel length. One value sets both axes.
Physical and logical longhands take part in the same cascade.
With a 37 px inner width, 5 px of padding and a 2 px border on each
side, the box measures 51 px even if its generated child is 83 px wide.
[CSS Containment 2 §3.1](https://drafts.csswg.org/css-contain-2/#containment-size)
· [CSS Sizing 4 §5.2](https://drafts.csswg.org/css-sizing-4/#intrinsic-size-override)

Empty `select` controls directly under an unstyled body keep their
native font and appearance. The converter uses a 16 by 17 px client
box for a menu with zero padding. The native arrow width can vary by
host. The scripted checks copy the reference menu's width in each
document, so both menus use the same native width. An empty
[list box](https://html.spec.whatwg.org/multipage/rendering.html#list-box)
has zero inner width and 16 px per row. A multiple select defaults
to four rows. Exclude a one-row multiple menu because its width
depends on a localized label.

With `contain: size`, each explicit inner size replaces the native
contribution on its own axis. A zero width removes the menu's 16 px
contribution but leaves the 17 px height. Use horizontal controls,
pixel padding and margins, and only border-box or client sizes.
Keep the controls and intervening spaces in both browser documents.

An inline flex container in the same position can have one text-only
item with `contain: strict`. Its label cannot contribute to the item's
size or align a sibling. Keep all labels in both browser documents.
Check only local border-box and client sizes. Unstyled sibling paragraphs
and spaces between boxes can move a line. Exclude scripted changes and
selectors that depend on later siblings. An existing harness log must
be an empty, unstyled `div` directly under the body.

A size-contained inline block with `auto`, `scroll` or `hidden`
overflow on both axes can also report its scrolling area. Require
pixel padding and a single generated block with positive pixel sizes,
no size limits, margins or padding, and normal content alignment.
A 37 by 65 px scrollport containing an 83 by 42 px block has an
83 by 65 px scrolling area. Adding 5 px of inline padding on each
side increases the client width to 47 px and the scroll width to 93 px.
[CSSOM View §6](https://drafts.csswg.org/cssom-view/#extension-to-the-element-interface)

An empty size-contained inline block can have columns. Require a
positive count, a column width of at least 1 px and a pixel or
`normal` gap. With a 16.5 px font, the pinned browser uses 17 px
for a normal gap and keeps an explicit 16.5 px gap.
The column solver measures three 32 px columns with
two 5 px gaps at 106 px for `max-content` and 0 px for `min-content`.
With `contain-intrinsic-width: 42px`, the entire column set contributes
42 px at both limits. An explicit zero sets both limits to zero.
[CSS Multi-column Layout 1 §3](https://drafts.csswg.org/css-multicol-1/#the-number-and-width-of-columns)

## Skipping contents

With `width` and `height` both set to `max-content`, a box that
[skips its contents](https://drafts.csswg.org/css-contain-2/#using-cv-hidden)
uses the same intrinsic sizes as a box with `contain: size`. Only the
latter lays out its generated child. A generated block 870 px wide
therefore overflows the viewport under size containment and contributes
no overflow with `content-visibility: hidden`.

Check only client sizes on horizontal boxes with their default display
under an unstyled body or one unstyled block wrapper. Explicit inline
blocks with `contain: size` keep their box and column checks even when
both sizes are `max-content`. Allow pixel padding and borders. The
built-in padding on a button adds 12 px of width and 2 px of height.
An empty fieldset adds 24 px and 15.59375 px before rounding. A select
can keep text-only options. Its native empty size still supplies each
axis without an intrinsic override. Both browser documents retain the
options and native fonts.

A contained image, canvas, outer SVG, empty video or empty frame has
no natural size or ratio for layout. An SVG with `viewBox="0 0 2 1"`
and a 23 px intrinsic width measures 23 by 0 px. Require a verified
image source and exclude dimension hints. The HTML attributes on a
72 by 36 canvas can still supply a ratio. In the pinned browser an
11 px intrinsic width then gives a 5.5 px height.

## Comparing templates with their copies

A load listener can take two sets of client measurements on each
size-contained child of one unstyled wrapper. It first adds the common
class and makes up to 16 [deep copies](https://dom.spec.whatwg.org/#dom-node-clonenode).
It measures the template after adding one class, then adds a second
class and measures again. Only the intrinsic overrides can change
between reads. Require both sizes to be `max-content`. A rule can
select a class, optionally below another class, or the selected
element's `::before`. No sibling can affect a measured size.

Lay out the templates once, save both client dimensions, then apply
the second class's overrides in one layout transaction. Read the
new dimensions from the published fragments. Each copy takes its
width and height expectations from its own template. For example,
a button with a 43 px intrinsic width and no height override takes
its 55 px client width from the second read and its 2 px client
height from the first.

Keep the copies in fragment append order. The script replaces the
templates with the fragment, adds a class to the wrapper and checks
all copies once after an animation frame. Count the wrapper lookup,
fragment creation, child collection, three final writes, frame and
check as eight actions. Each template uses four client reads, three
class changes and one append. Each copy adds one class change and
two expectation writes. Limit the script to 256 actions and the
copied subtrees to 256 nodes, including text and comments.

Both browser documents start with the original templates and run
the original script. The reading uses child positions and the class
changes to apply the computed styles at each read and at the check.
Changing only the template's 43 px width to 41 px must fail replay
even when every copy keeps its size.
