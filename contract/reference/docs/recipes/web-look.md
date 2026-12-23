<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: the web look

Style buttons for the web, and see how each native control and bar looks in a browser.

**Targets** Web, iOS, Android, macOS, Linux

The web ignores `buttonStyle`. A `button` keeps the browser's default appearance
even with `buttonStyle="bordered-prominent"`. An enabled `destructive=true`
button uses system red for its text unless you supply a color or the button
belongs to a grouped list.

For a custom button, omit `buttonStyle` and set the background, border or
corner radius directly. Use `appearance="none"` to remove the browser's
default styling even without those properties.

If the component declares `parts`, the `control` group reserves the button for
native styling. Keep the part's name and change its groups to match the styles
you supply. Here `paint` allows the background, `text` the label color,
`shape` the corners and `space` the padding.

```contract
component App:
  state count = 0
  action add:
    count = count + 1
  parts:
    control: paint text shape space
  view:
    button `Count: ${count}` press=add part="control"
      appearance="none"
      background-color="-exact-secondary-background"
      color="-exact-label"
      border-radius=8
      padding=12
```

## Other controls and navigation

The web draws the browser's own elements, with the styles you write.

| You write | The web draws |
|---|---|
| a `link` | an `<a>` with no hover or pressed style |
| `row role="radiogroup"` of `button role="radio"`; `row role="tablist"` | a row of the browser's buttons |
| a route's `header` | a `<header>` with your contents; add your own Back link |
| a sheet's `header` of a heading and buttons | a dialog with the same header row at its top |
| `dialog role="alertdialog"` | an alert dialog; its `aria-label` is read aloud and not shown |
| a checkbox, a range, `input`, `select`, a date or time | the browser's control |
| a row's `forward-chevron` | a chevron |

For page, card and text colors, use a role such as `-exact-secondary-background`
or a `light-dark(light, dark)` pair. A single hex value stays the same in both schemes.

- `destructive=true` on anything that deletes, asked first with a `dialog
  role="alertdialog"`. An icon is `image "symbol:<role>"` ([symbols](symbols.md)), never a
  character (▦ ☏ ★) or an emoji.
- **Compose for a wide window by what the content is.** One number and its actions: a
  centred column, `max-width` a phone's width or a little more. A list and its detail, or a
  dashboard of cards: two columns. For a layout chosen by
  width, use [columns that wrap on a phone](responsive-columns.md).
- **A route is a page.** Its title is the `head` title, else the top-level `name` in
  `app.json`. Focus follows a push and
  returns on Back; a sheet is a dialog to a screen reader. A row that only
  navigates is a `link href=path(…)`, so new tabs and "Copy Link" work
  ([navigation](navigation-stack.md)).
