# Accessibility and screen readers

Exact passes names, roles and states to the platform's screen reader: VoiceOver on iOS and macOS, TalkBack on Android, Orca on Linux, and whichever one a reader uses with their browser. Each platform is told a different amount. This guide shows what to write so that the same app works with all of them, and where to add a visible cue because a host leaves something out.

[Accessible names and roles](controls.md#accessible-names-and-roles) has the rules for naming a control and the roles each host accepts.

## A list that reads well

```contract
type Message = { id: string, from: string, subject: string, unread: bool }

component App:
  state messages: Message[64] = [
    Message(id="m1", from="Garden club", subject="Picnic on Sunday", unread=true),
    Message(id="m2", from="Travel desk", subject="Train times", unread=false),
  ]
  state note = ""
  action archive(id: string, from: string):
    messages = messages.filter(m => m.id != id)
    note = `Archived the message from ${from}.`
  view:
    main:
      column padding=16 gap=12:
        h1 "Inbox"
        text note role="status" aria-live="polite" testId="note"
        if messages.length == 0:
          text "No messages"
        list listStyle="none" gap=8:
          for m in messages key=m.id:
            row role="listitem" gap=8 align-items="center":
              column role="group" flex=1 a11y-merge=true testId=`about-${m.id}`:
                text m.from
                text m.subject
                if m.unread:
                  image "symbol:mail" alt="Unread"
              button press=archive(m.id, m.from) aria-label=`Archive ${m.subject}` testId=`archive-${m.id}`:
                image "symbol:delete" aria-hidden=true
```

This app passes `exact check` on the web, iOS, macOS, Android and Linux.

- `a11y-merge=true` joins the text and `alt` into one label. With `role="group"` the first message appears in the browser's accessibility tree as a group named "Garden club, Picnic on Sunday, Unread". The button stays a separate stop.
- Use a literal `true` or `false` for `a11y-merge`. Keep it inside the `for` and omit `aria-label` on the same element.
- Each Archive button names its message. Six buttons called "Archive" are hard to tell apart.
- The symbol inside the button is hidden, because the button already has a name.
- The status text is always on the page and starts empty. [Announce a result](#announce-a-result) explains why.

## Names, images and headings

- Give an image an `alt`. Use `alt=""` for a decorative one. The web refuses an image with neither. The other hosts accept it without a warning, so check the web even if you do not ship it.
- Use `h1` to `h6`, or `role="heading"` with `aria-level`. macOS reads a heading as plain text, so VoiceOver on a Mac cannot jump between them.
- Name a control with `aria-label` in an app that ships on Linux, which refuses `aria-labelledby`. On iOS, macOS and Android, `aria-labelledby` works for the literal `id` of a `text` in the same part of the view. They ignore any other `id` without a message, and the control has no name.
- `aria-description` adds a hint on the web and on iOS. `aria-describedby` works only on the web. Put help that everyone needs in visible text.

## States

A state that a host does not pass on is silent there, even though `exact check` accepts it. Linux is stricter and refuses most of the ones it cannot use.

| Attribute | Web | iOS | macOS | Android | Linux |
| --- | --- | --- | --- | --- | --- |
| `disabled` | Yes | Yes | Yes | Yes | Yes |
| `aria-selected`, `aria-checked`, `aria-pressed` | Yes | As "selected" | Yes | Yes | On the matching role |
| `aria-expanded` | Yes | No | No | Android 16 and later | Yes |
| `aria-invalid` | Yes | No | No | Yes | On fields |
| `aria-busy` | Yes | No | No | No | Yes |
| `aria-current`, `aria-required`, `aria-disabled` | Yes | No | No | No | Refused |

- Use `disabled`, not `aria-disabled`.
- For a section that opens, change the button's text too, such as "Show options" and "Hide options". On iOS and macOS, `aria-expanded` alone says nothing.
- On Linux, use `input type="checkbox" switch` for a switch. A `button role="switch"` says whether it is on only in an app that [draws its own window](platforms/linux.md#run-and-build-the-app), and is silent about it in a GTK window.

On the web, a state bound to one of these attributes can be refused. [State-bound attributes on the web](controls.md#state-bound-attributes-on-the-web) shows how to write it.

## Announce a result

Contract has no announce command. A screen reader speaks when the text of a live region changes. Write both the role and `aria-live`, because the hosts look for different ones:

| On a `text` | Web | iOS | Android | Linux | macOS |
| --- | --- | --- | --- | --- | --- |
| `role="status"` alone | Browser decides | Speaks | Speaks | Silent | Silent |
| `aria-live="polite"` alone | Browser decides | Silent | Speaks | Speaks | Silent |
| Both | Browser decides | Speaks | Speaks | Speaks | Silent |

macOS announces no live region, so show the result on screen as well. For an error, use `role="alert" aria-live="assertive"`, which interrupts what the screen reader is saying:

```contract
component App:
  state email = ""
  state problem = ""
  action typeEmail(v: string):
    email = v
  action join:
    let valid = email.includes("@")
    problem = valid ? "" : "Enter an email address with an @ sign."
    if !valid:
      focus("email")
  view:
    main:
      column padding=16 gap=12:
        h1 "Join the garden club"
        text "Email"
        input id="email" type="email" value=email input=typeEmail aria-label="Email" aria-invalid=(problem != "") testId="email"
        text problem role="alert" aria-live="assertive" testId="problem"
        button "Join" press=join testId="join"
```

- **Keep the region on the page and change its text.** On Linux, a region that an `if` adds is silent until its text changes. iOS is the opposite: it also speaks a region that already has text when the screen opens.
- **Put `role="status"` on the `text`,** not on a `column` around it. iOS reads only the element's own text. A `role="alert"` can hold several texts.
- **End each message with a full stop.** iOS holds back quick changes until a sentence ends or the text rests for about a third of a second.
- **`aria-live="off"`** silences a region on iOS, Android and Linux.
- **On Android, a region inside another region** is spoken by itself and left out of the outer one.

## Focus

`focus("id")` moves keyboard focus. On iOS and Android it reaches only a text field, so it cannot send VoiceOver or TalkBack to a heading or a button.

The hosts move the screen reader themselves when a screen changes:

- **iOS:** opening a sheet moves VoiceOver into it. Closing it returns to the element that opened it, and scrolls that row back into view if needed.
- **Android:** TalkBack goes to the first item of a new sheet. Each screen remembers where TalkBack was and returns there when you come back.
- **Linux:** closing a dialog returns focus to the control that opened it.
- **Web:** the browser handles dialogs and popovers.

`tabindex` works on the web and macOS. On iOS it can also make a separator with a `keydown` handler adjustable. `inert` hides a part of the page from input and from the screen reader on every host but Linux, which refuses both attributes.

## Actions beyond a press

- **Reorder.** A row that can be dragged by a handle also gets "Move up" and "Move down" on iOS, macOS and Android. iOS and Android add "Move to" for each other list that takes the row. The host announces the move.
- **Swipe to delete.** Give the row a visible delete button too. The web and Linux refuse `delete` on a row.
- **Sliders.** VoiceOver adjusts an `input type="range"` on iOS. Android refuses one, so offer buttons that step the value.

You cannot add custom actions of your own.

## Adapt to the reader's settings

`exactViewport()` reports what the device says about the reader's preferences. A host that does not measure a setting returns a fixed value, and [Viewport fields](../../@main/modules/BUILTINS.md#viewport-fields) lists which host measures what.

```contract
type Reader = {
  screenReader: string,
  accessibilityTextSize: bool,
  prefersContrast: string,
}

component App:
  resource reader = exactViewport() as shape Reader
  view:
    main:
      column padding=16 gap=8 flex-direction=(reader.accessibilityTextSize ? "column" : "row"):
        text "Departures" font="-exact-headline"
        text "09:12 to San Jose" font="-exact-body"
        if reader.prefersContrast == "more":
          text "On time" color="CanvasText"
        else:
          text "On time" color="GrayText"
        if reader.screenReader == "on":
          text "The next stop is Central Station."
```

- `accessibilityTextSize` is `true` on iOS once the reader picks one of the large accessibility sizes. Use it to stack a row that no longer fits.
- `screenReader` is `"on"` or `"off"` on iOS and `"unknown"` everywhere else. Treat `"unknown"` as "maybe".
- [Respect reduced motion](motion.md#respect-reduced-motion) covers `prefersReducedMotion`.

**Text size.** Text set in `rem` or in a named font, such as `font="-exact-body"`, follows the reader's text size on iOS, Android and the web. A plain number does not. macOS and Linux keep one size.

**Touch targets.** Give a small button padding. `-exact-hit-slop=12` enlarges the target without moving anything on the web, iOS and macOS. It does nothing on Android, and Linux refuses it. Nothing warns about a small target or low contrast between text and its background.

## Windows and the terminal

The Windows preview exposes only its text field to Narrator: no buttons, text or announcements. Do not rely on it for people who use a screen reader.

A terminal app is characters on a grid. A screen reader reads what the terminal shows, with no names or roles from your app.

## Test it

Save this test in `app.test.contract` beside the inbox example. Run `exact test` to check the button's name and the text of the live region.

```contract
test "archiving a message says so":
  expect name "archive-m1" == "Archive Picnic on Sunday"
  tap "archive-m1"
  expect text "note" == "Archived the message from Garden club."
```

- `exact verify` opens every screen it can reach and reports a control with no role or no name.
- `contract previews app.contract --verify --json` prints the role, label and position of each element in your [previews](testing.md#preview-a-component), with merged labels joined.
- No test step reads a state such as `aria-checked`. Check the state behind it with `expect state`.

These checks do not run a screen reader. Before you ship, move through the app with the real one: VoiceOver and Accessibility Inspector on Apple platforms, TalkBack and Accessibility Scanner on Android, Orca on Linux, and the accessibility panel in your browser's developer tools.
