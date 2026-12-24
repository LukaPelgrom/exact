<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Contract elements and styles on the web

The [website guide](AUTHORING.md) shows how to publish an app. Each row below gives the web projection for an authored element or style.

Use `clip-path="inset(50%)"` to clip a whole box while preserving its layout size. A binding such as `clip-path=(clipped ? "inset(50%)" : "none")` changes which points can receive pointer input. The button keeps its accessible name and keyboard focus behavior.

To animate a sibling as a card scrolls into view, set `timeline-scope="--card"` on a common ancestor, `view-timeline="--card block 20px"` on the card and `animation-timeline="--card"` on the sibling with the animation. The inset moves both edges of the visible range inward by 20 CSS pixels.

A `scale` keyframe can give separate horizontal and vertical factors, as in `scale="0.4 0.55"`. A single factor applies to both axes. With `animation`, the browser runs the rule as CSS.

To shrink a departing box and its contents together, give it a literal `-exact-exit-animation` with unequal scale factors and optional opacity. Put the box directly inside an outer `if` that changes with local state on a standalone page without a router. A page that only reads a GET resource cannot play the exit.

Keep the box and its parents free of other animations and transforms. Place it outside `scroll` and `list` containers and parents that clip, mask, filter, set opacity or use `backgroundMaterial`. Its children can include plain boxes, text, buttons and text fields. A passive copy plays at the box’s last position while the replacement takes input. Reduced motion skips the exit.

Other exits and `-exact-layout-transition` take effect immediately. The declarations keep their layout consequences as on every host. A node with either effect is a containing block for absolutely positioned descendants. For example, a default button with a layout transition or a color-changing exit is drawn by Exact instead of by the platform. Only the motion is missing.

Use values the publisher can check, such as a choice between literal strings. Both `exact check web` and the web build give one notice per app with motion that will be skipped. It counts each kind in the source files before shared components expand. Exact still computes the resources, derives and props the expressions read. Passing either style through a prop expands the shared component for each use. In a release build with 500 uses of one row, omitting the exit or writing it literally produced 31,936 bytes. Passing the exit through a prop produced 44,153 bytes.

On the web, define an SVG `filter id="raised"` inside `defs` and apply it with `filter="url(#raised)"`. A fixed filter needs no script. To move a shadow, bind its offset to numeric state with `feOffset dy=shift`. A horizontal path has a bounding box of zero height. Use `filterUnits="userSpaceOnUse"` and give the filter a region that covers the stroke, such as `x=0 y=0 width=160 height=80` for a `viewBox="0 0 160 80"` drawing.

## Text, dates, images and lists

Write numeric `line-height` without quotes.

Place a `link` beside the heading it relates to. For an inline link in a `text` paragraph, put `href` on the `text` run. That run renders as an `<a>` element. Use `rel` on the same run to specify HTML link types.

```contract
text:
  text("See ")
  text("details", href="https://example.org/details", rel="noopener noreferrer")
  text(" here.")
```

The web publisher rejects `rel` on a run without `href` (`<span>`) and on standalone `text` (`<div>`), even with `role="tab"`.

For a static list, use `column role="list"` with `role="listitem"` on each row.

Use `text markup="markdown"` for constant text or baked static `data` fields. When the publisher renders Markdown at build time, including text settled on a static page or rows baked at publication, headings become `<h1>` through `<h6>`, lists become `<ul>` or `<ol>` with `<li>` items, and quotations become `<blockquote>`. A numbered item keeps its source number. If the publisher cannot match the reader's paragraphs to their runs, it publishes the whole value without this structure.

In a resource row, standalone `text` with a fixed `role="heading"` renders as `<h2>` if you omit `aria-level`. With that role fixed, a constant `aria-level` from 1 to 6 selects `<h1>` through `<h6>` and a constant level above 6 fails the build.

When the role or level can change, Exact updates the `role` and `aria-level` attributes you supply on the existing element. For example, `text row.title role=(row.head ? "heading" : "note") aria-level=2` keeps the same `<div>` when a refresh changes the role of a keyed row.

Each possible role must be a constant string. The web publisher rejects `role=(row.head ? "heading" : row.title)` because `row.title` can contain arbitrary response text. This check also applies when the level can change.

To show a local date, bind epoch milliseconds with `time datetime=event.at`. Add `format="relative"` for a live age. The browser sets the UTC `datetime` and updates the label. For a page without script, use formatted `text`.

Describe each file image and standalone symbol with `alt="A train approaching the station"` or `alt=caption`. Use `alt=""` for decoration. A named control already hides its unlabelled symbols. Local PNG, JPEG, WebP and GIF assets supply intrinsic dimensions and scale proportionally when you set one axis. Use `loading="eager"` for a hero image above the fold.

For a local image that changes, give the publisher each complete path. For example, `image(name == "red" ? "assets/red.png" : "assets/blue.png", alt="Swatch")` publishes both files. The publisher cannot discover files from the parts of a template such as `` `assets/${name}.png` ``. It checks the `assets/` paths of `image` elements in the initial HTML. A path first computed after a press can still be missing.

The web publisher writes `content-visibility` (`visible` or `auto`) and `contain-intrinsic-height` (`none` or `auto <n>px`) as authored. Other hosts ignore them. A native list lays out only the rows it shows. While the browser skips a row, it uses the declared height and clips the row to its box. Check rows that paint outside their boxes or differ from the declared height, since they can look different on the web.

## Form controls

To label a field, give the adjacent `text` an `id` and set `aria-labelledby` on the field to that ID.

For saved logins, put a single-line input with `autocomplete="username"` or `autocomplete="email"` before an `input type="password" autocomplete="current-password" submit=signIn`. Keep the two fields consecutive among text inputs in the same branch and autofill section. Labels and separate columns are fine. The browser sees one form, and Enter runs only the focused field’s `submit` action.

Bind a string to `input type="date"` or `input type="time"`. Use `YYYY-MM-DD` for a date and `HH:mm` for a time in minutes. The browser’s native picker sends its local value through `input` and `change`.

To fill a compact cell with a native color well, set `appearance="none" padding=0 border-width=0` on the color input, give it the cell’s width and height, and set `border-width=0` inside its `::color-swatch` block.

A native range input has three parts you can style.

- `::slider-track` accepts `height` and `background-color`.
- `::slider-fill` accepts `background-color`. The fill follows the current value and bounds, including updates from another control.
- `::slider-thumb` accepts `width`, `background-color` and `box-shadow`. Its width sets the diameter of the round thumb.

Use `:hover::slider-thumb` and `:active::slider-thumb` to change the shadow on hover and drag. Inside `::slider-thumb`, `transition="box-shadow 110ms ease"` animates the shadow unless the user requests reduced motion or forced colors.

## Themes and animation

Leave `color-scheme` unset to inherit the scheme. Use `light` or `dark` to fix a subtree’s scheme, or call `setScheme("system" | "light" | "dark")` inside an action to build a theme toggle. Form controls use browser defaults unless you set `background-color` or `color`. Set `opacity` on `disabled` buttons with an explicit `background-color`.

To dim the page behind an open dialog, set `background-color="light-dark(#00000066, #00000099)"` in a `::backdrop` block on the dialog or in its style. A hex color or a Forma color token works too. The backdrop follows the dialog’s scheme without closing the dialog or resetting its fields.

To blur what lies behind a box, name a material: `backgroundMaterial="glass"`, or another name from `contract vocab glass`. The box takes the material’s tint for the page’s color scheme, unless it has its own `background-color`. A material replaces a `backdrop-filter` on the same box. A modal route keeps its opaque ground, so put the material on a box inside it. `backgroundMaterial="progressive-blur"` fades from a blur at the top of the box to nothing at its bottom, for a header over a scrolling list; `progressiveBlurRadius` sets the blur at the top. When the reader asks for reduced transparency or forced colors, the box loses the blur and its default tint becomes the opaque page color.

Use `::selection` with `color` and `background-color` on the editor that owns a selection theme. For a scrolling panel, `scrollbar-color="rail.ink transparent"` sets the thumb and track. These colors accept Forma color tokens, inherit through the subtree and yield to forced colors.

To change a hover color with selection, declare a Forma token such as `tool-hover` with values for `selection=idle` and `selection=selected`. Set `-exact-mode=(on ? "selection=selected" : "selection=idle")` on the button and use `background-color="var(--tool-hover)"` in its `:hover` block.

On macOS, `-webkit-font-smoothing="antialiased"` requests grayscale smoothing. Omit it to use the browser default or set `"auto"` to reset an inherited choice. Browsers that do not support the property ignore it.

Use a Contract `keyframes` declaration and the `animation` shorthand on a standalone page (for example `animation="appear 200ms ease-out both"`). A state binding can switch between that shorthand and `"none"`, and a constant animation can ship zero JavaScript. See the [two-animation example](../contract/corpus/keyframes.contract).

<!-- Generated admission table -->

## Elements

| Contract element | Web projection |
|---|---|
| `card`, `container` | Contract spelling — a box is `view` (or `column`, `row`), styled by a `style` declared in this file. |
| `divider` | Contract spelling — a divider is `hr`. |
| `div` | Contract spelling — a flex container is `column` or `row`, and a plain box `view`. |
| `grid` | Contract spelling — a grid is `view display="grid"` with `grid-template-columns`, or a `column` of `row`s. |
| `heading` | Contract spelling — a heading is `h1` (to `h6` for the level). |
| `flex`, `hstack`, `stack`, `vstack` | Contract spelling — a horizontal stack is `row`, a vertical one `column`. |
| `label` | Contract spelling — a label is `text` beside its field, and the field is named by `aria-label` (or `aria-labelledby` with the text's `id`). |
| `br` | Contract spelling — a line break is a new `text`, or `\n` in a string with `white-space="pre-line"`. |
| `a` | Contract spelling — a link is `link`. |
| `meta`, `title` | Contract spelling — a page's title and description are `head title=… description=…`. |
| `spacer` | Contract spelling — a spacer is `view flex=1` in a `row` or `column`. |
| `icon` | Contract spelling — an icon is `image "symbol:<role>"`, or an `svg`. |
| `img`, `picture` | Contract spelling — an image is `image`. |
| `code`, `paragraph`, `pre`, `small`, `subtitle` | Contract spelling — text is `text`, styled by its attributes (`font-size`, `font-family`, `white-space`). |
| `b`, `i`, `span` | Contract spelling — text is `text`. |
| `details`, `summary` | Contract spelling — there is no `details`: keep `open` in state, show the body `if open`, and toggle it from a `button`. |
| `form` | Contract spelling — there is no `form`: a field's Enter is its `submit` (`input … submit=save`), and a `button`'s `press` acts. |
| `head` | Document metadata |
| `canvas` | Drawing only. Otherwise refused because a drawing surface needs its renderer and lifecycle. |
| `article`, `aside`, `audio`, `button`, `caption`, `dialog`, `em`, `footer`, `h1`, `h2`, `h3`, `h4` | HTML element of the same name |
| `h5`, `h6`, `header`, `hr`, `iframe`, `input`, `li`, `main`, `nav`, `ol`, `option`, `progress` | HTML element of the same name |
| `section`, `select`, `strong`, `table`, `tbody`, `td`, `textarea`, `tfoot`, `th`, `thead`, `time`, `tr` | HTML element of the same name |
| `ul`, `video` | HTML element of the same name |
| `input type="radio"` | Refused. control Radio projection: radio needs controlled group selection; use a select. |
| `dd` | Refused. semantic element dd needs its web cases. |
| `dl` | Refused. semantic element dl needs its web cases. |
| `dt` | Refused. semantic element dt needs its web cases. |
| `circle`, `clipPath`, `defs`, `ellipse`, `feBlend`, `feColorMatrix`, `feComponentTransfer`, `feComposite`, `feConvolveMatrix`, `feDiffuseLighting`, `feDisplacementMap`, `feDistantLight` | SVG element of the same name |
| `feDropShadow`, `feFlood`, `feFuncA`, `feFuncB`, `feFuncG`, `feFuncR`, `feGaussianBlur`, `feMergeNode`, `feMerge`, `feMorphology`, `feOffset`, `fePointLight` | SVG element of the same name |
| `feSpecularLighting`, `feSpotLight`, `feTile`, `feTurbulence`, `filter`, `foreignObject`, `g`, `line`, `linearGradient`, `marker`, `mask`, `path` | SVG element of the same name |
| `pattern`, `polygon`, `polyline`, `radialGradient`, `rect`, `stop`, `svg`, `symbol`, `tspan`, `use` | SVG element of the same name |
| `link` | `<a>` |
| `blockquote`, `box`, `column`, `list`, `p`, `row`, `scroll`, `text`, `view`, `widget-surface` | `<div>` |
| `remote-surface` | `<exact-slot>` |
| `image` | `<img>` |
| `input type="checkbox"`, `input type="date"`, `input type="datetime-local"`, `input type="file"`, `input type="range"`, `input type="time"` | `<input>` |

## Styles

| Contract style | Web projection |
|---|---|
| `-exact-layout-transition` | Accepted on ordinary elements. Layout changes are immediate |
| `translate` | CSS `translate` for x and y offsets. Static pages refuse a nonzero z offset |
| `--exact-safe-area-inset-bottom`, `--exact-safe-area-inset-left`, `--exact-safe-area-inset-right`, `--exact-safe-area-inset-top`, `-webkit-font-smoothing`, `-webkit-text-stroke-color`, `-webkit-text-stroke-width`, `accent-color`, `align-content`, `align-items`, `align-self`, `animation-range` | CSS property of the same name |
| `animation-timeline`, `animation`, `appearance`, `aspect-ratio`, `backdrop-filter`, `backface-visibility`, `background-attachment`, `background-clip`, `background-color`, `background-image`, `border-bottom-color`, `border-bottom-left-radius` | CSS property of the same name |
| `border-bottom-right-radius`, `border-bottom-style`, `border-bottom-width`, `border-left-color`, `border-left-style`, `border-left-width`, `border-right-color`, `border-right-style`, `border-right-width`, `border-spacing`, `border-top-color`, `border-top-left-radius` | CSS property of the same name |
| `border-top-right-radius`, `border-top-style`, `border-top-width`, `bottom`, `box-shadow`, `box-sizing`, `break-after`, `break-before`, `break-inside`, `caret-color`, `clip-path`, `clip-rule` | CSS property of the same name |
| `color-interpolation-filters`, `color-scheme`, `color`, `column-count`, `column-fill`, `column-gap`, `column-rule-color`, `column-rule-style`, `column-rule-width`, `column-width`, `contain-intrinsic-height`, `content-visibility` | CSS property of the same name |
| `corner-shape`, `cursor`, `cx`, `cy`, `direction`, `display`, `dominant-baseline`, `dynamic-range-limit`, `field-sizing`, `fill-opacity`, `fill-rule`, `fill` | CSS property of the same name |
| `filter`, `flex-basis`, `flex-direction`, `flex-grow`, `flex-shrink`, `flex-wrap`, `flood-color`, `flood-opacity`, `font-family`, `font-feature-settings`, `font-optical-sizing`, `font-size` | CSS property of the same name |
| `font-stretch`, `font-style`, `font-variant-ligatures`, `font-variant-numeric`, `font-variation-settings`, `font-weight`, `grid-auto-flow`, `grid-column`, `grid-row`, `grid-template-columns`, `grid-template-rows`, `height` | CSS property of the same name |
| `hyphens`, `image-rendering`, `inset-block-end`, `inset-block-start`, `inset-inline-end`, `inset-inline-start`, `interpolate-size`, `isolation`, `justify-content`, `justify-items`, `left`, `letter-spacing` | CSS property of the same name |
| `lighting-color`, `line-height`, `margin-bottom`, `margin-left`, `margin-right`, `margin-top`, `marker-end`, `marker-mid`, `marker-start`, `mask-image`, `mask-type`, `mask` | CSS property of the same name |
| `max-height`, `max-width`, `min-height`, `min-width`, `mix-blend-mode`, `object-fit`, `opacity`, `order`, `orphans`, `outline-color`, `outline-offset`, `outline-style` | CSS property of the same name |
| `outline-width`, `overflow-wrap`, `overflow-x`, `overflow-y`, `overscroll-behavior-x`, `overscroll-behavior-y`, `padding-bottom`, `padding-left`, `padding-right`, `padding-top`, `paint-order`, `perspective-origin` | CSS property of the same name |
| `perspective`, `pointer-events`, `position-area`, `position-try-fallbacks`, `position`, `r`, `resize`, `right`, `rotate`, `row-gap`, `rx`, `ry` | CSS property of the same name |
| `scale`, `scroll-behavior`, `scroll-margin-bottom`, `scroll-margin-left`, `scroll-margin-right`, `scroll-margin-top`, `scroll-padding-bottom`, `scroll-padding-left`, `scroll-padding-right`, `scroll-padding-top`, `scroll-snap-align`, `scroll-snap-stop` | CSS property of the same name |
| `scroll-snap-type`, `scroll-timeline-axis`, `scroll-timeline-name`, `scrollbar-width`, `shape-margin`, `stop-color`, `stop-opacity`, `stroke-dasharray`, `stroke-dashoffset`, `stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit` | CSS property of the same name |
| `stroke-opacity`, `stroke-width`, `stroke`, `text-align`, `text-anchor`, `text-box-edge`, `text-box-trim`, `text-decoration-line`, `text-indent`, `text-overflow`, `text-shadow`, `text-transform` | CSS property of the same name |
| `text-wrap-style`, `timeline-scope`, `top`, `touch-action`, `transform-box`, `transform-origin`, `transform`, `transition`, `user-select`, `vector-effect`, `view-timeline-axis`, `view-timeline-inset` | CSS property of the same name |
| `view-timeline-name`, `visibility`, `white-space`, `widows`, `width`, `x`, `y`, `z-index` | CSS property of the same name |
| `-webkit-text-stroke`, `border-bottom`, `border-color`, `border-left`, `border-radius`, `border-right`, `border-style`, `border-top`, `border-width`, `border`, `column-rule`, `columns` | Expands to CSS longhands |
| `flex`, `font`, `gap`, `inset`, `margin-block`, `margin-inline`, `margin`, `marker`, `overflow`, `overscroll-behavior`, `padding-block`, `padding-inline` | Expands to CSS longhands |
| `padding`, `scroll-margin`, `scroll-padding`, `scroll-timeline`, `text-box`, `view-timeline` | Expands to CSS longhands |
| `-exact-mode` | Forma mode selection |
| `-exact-hit-slop-bottom`, `-exact-hit-slop-left`, `-exact-hit-slop-right`, `-exact-hit-slop-top`, `-exact-hit-slop`, `::placeholder color` | Literal color on the control’s CSS state or part |
| `press_background_color`, `press_color`, `press_cursor`, `press_scale` | No direct style attribute |
| `-exact-exit-animation` | Plays two-factor scale exits on plain boxes leaving an `if` branch |
| `-exact-additional-safe-area`, `-exact-content-transition`, `-exact-control-size`, `-exact-corner-style`, `-exact-glass-tint`, `-exact-hover-effect`, `-exact-safe-area-ignore`, `-exact-safe-area-padding`, `-exact-safe-area`, `-exact-scroll-edge-effect-hidden`, `-exact-scroll-edge-effect-style`, `-exact-scroll-edge-effect` | Refused by the CSS projector (a native host's behaviour, with no CSS property) |
| `-exact-smart-invert`, `-exact-symbol-effect`, `-exact-symbol-palette`, `-exact-symbol-rendering`, `-exact-symbol-value`, `-exact-tint-adjustment` | Refused by the CSS projector (a native host's behaviour, with no CSS property) |
| `-exact-press-opacity-to`, `-exact-press-opacity` | Refused by the CSS projector (a pressed look the host applies while a press is held) |
| `shape-outside` | Refused by the CSS projector (a structured value needing a dedicated CSS printer and browser cases) |
| `wrap-flow` | Refused by the CSS projector (absolute exclusions need layout integration; Chrome does not implement wrap-flow) |
| `vertical-align` | Refused by the CSS projector (inline image and atom paint rows need the paragraph atom projection) |
| `-exact-drag-timeline`, `-exact-translate-velocity` | Refused by the CSS projector (motion the engine runs; a static page carries none) |
| `-exact-animation-trigger` | Refused by the CSS projector (starting an animation when a virtualized row first appears requires tracking its visibility) |
| `-exact-fit` | Refused by the CSS projector (text shrinking needs measured font scaling; CSS has no equivalent property) |
| `zoom` | Refused by the CSS projector (zoom needs a web preview size and zoom projection) |
| `-exact-press-haptic` | Requests vibration on primary pointer-down on an enabled control when the browser supports it |
| `line-clamp` | `-webkit-line-clamp` |
| `animation-delay`, `animation-direction`, `animation-duration`, `animation-fill-mode`, `animation-iteration-count`, `animation-name`, `animation-play-state`, `animation-timing-function` | `animation` |
| `-exact-tint-color` | `color` |
| `outline` | `outline-style` |
| `text-decoration` | `text-decoration-line` |
| `text-wrap` | `text-wrap-style` |
