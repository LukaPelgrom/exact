# Replaced elements in the layout WPT reader

[The dimension reader](tests/replaced.rs) supplies
natural sizes and ratios for supported `img`, `canvas` and `svg` elements.

## Images without a resource

An `img` with an empty `src` and no `alt`, `width` or `height` attributes
can take both sizes from CSS. Require pixel lengths or percentages in
a horizontal block or flow root with pixel dimensions. Keep the image
in flow with static positioning, no ratio and no intrinsic limits.
A percentage in the image's preferred, minimum or maximum size needs
a basis on that axis. Refuse it when the parent has intrinsic limits
or participates as a flex item in main-axis sizing. The solver can ask
for the image's size before the parent establishes that basis.
The measurement fails if the solver asks for either natural dimension.

An inline `img` can also omit `src` when it has no alternate text,
dimension attributes or authored ratio. Keep the attribute absent in
the reading. Require static in-flow images whose sizes and any limits
resolve to pixels. Their horizontal block or flow root must have a
pixel width with no intrinsic width limits. Its height may be automatic.
On a 40 px line, a 50 px image and a 10 px image with a −20 px start
margin fit together. At −19 px the second image wraps.
[CSS 2 §10.3.2](https://www.w3.org/TR/CSS22/visudet.html#inline-replaced-width)

Check these lines in standards mode without scripted edits. Use
normal wrapping and spacing, uniform Ahem at a multiple of 5 px up to
10,000 px and whole-pixel line heights. Allow ASCII letters, digits
and collapsible spaces, tabs and line breaks. A text inline must
immediately follow an image and contain one run without leading or
trailing whitespace. Exclude generated boxes, decorated end edges
and a space before an image with a negative horizontal margin. Each
can change the first available break.

## Images that acquire a source

A final body script can assign a verified PNG to one image with no
source, alternate text or dimension hints. The [script reader](tests/mutations/image.rs)
requires a unique image ID and a single check of that image or an ancestor.
Both browser documents start without `src` and run the original script.

- A direct assignment uses a lowercase ID free on the pinned window and
  harness. A random query after a literal `?` leaves the resource path
  unchanged. The script reads `offsetTop` before the body checks layout
  at load.
- A zero-delay `step_timeout` can call a function that assigns the source
  by `getElementById`. The function's name cannot start with `on` because
  it could replace a window event handler. The image's own load handler
  calls a second function to check layout. That name must be `loaded` or
  end in `Loaded` and be distinct from document IDs. Inline handlers look
  on the element and document before the window. Neither object supplies
  these names in the pinned browser.

Run layout once with no natural dimensions or ratio. Read the PNG
dimensions from the verified bytes. Refuse dimensions outside the
`LayoutUnit` range before updating the measured leaf and its preferred
ratio in one transaction. Revalidate from the root before the
check. For example, a 120 px wide image with `height:100%` in a block of
automatic height is 60 px tall for a 2∶1 image and 240 px for a 1∶2 image.
[CSS 2 §10.5](https://www.w3.org/TR/CSS22/visudet.html#the-height-property) ·
[CSS 2 §10.6.2](https://www.w3.org/TR/CSS22/visudet.html#inline-replaced-height)

Require an unstyled root and body, horizontal blocks and optional nested
flex rows. Admit automatic sizes, pixel lengths and percentages. A plain
paragraph or an empty harness log may move the image. Check only sizes of
the image and its flex rows. Refuse generated content and selectors that
can change when the source is set or the log appears.

A row can contain one nonbreaking space per text node, surrounded by
spaces, tabs or segment breaks. Refuse form feed because the browser
can render a fallback glyph. A lone nonbreaking space becomes an anonymous
item in regular 16 px serif. Its 4 px advance leaves 76 px for a growing
row in an 80 px container. With an ordinary space the item disappears
and the growing row takes all 80 px.
[CSS Flexbox §4](https://www.w3.org/TR/css-flexbox-1/#flex-items) ·
[CSS Text 3 §4.1.1](https://www.w3.org/TR/css-text-3/#white-space-phase-1)

## Video and SVG

A `video` without a source, poster, controls, dimension attributes or
child elements uses a 300 × 150 px fallback. Only CSS can supply a ratio,
so a 72 px height limit alone leaves the width at 300 px.
[CSS Sizing 3 §5.1](https://www.w3.org/TR/css-sizing-3/#intrinsic-sizes)
Two positive absolute SVG dimensions supply the ratio ahead of `viewBox`.
A `viewBox` alone supplies a ratio with no natural dimensions. The layout
solver resolves the used size from the available space and CSS constraints.
Static SVG shapes with geometry and paint attributes remain in the
browser reading. The outer SVG is one measured leaf. Refuse nested SVGs,
style declarations, scripted edits and expectations on the shapes.
Allow only text inside `title` and `desc` because the HTML parser can
create HTML elements there.
[SVG 2 §8.12](https://www.w3.org/TR/SVG2/coords.html#IntrinsicSizing)
