<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a second window

Open a second window from a link on the Mac, with the same saved state as the first window.

**Targets** iOS, Android, macOS

A `link` whose `target` names a window opens that window at the link's route,
as HTML's does. On the Mac it is its own session, rooted at the
route (that screen alone, no sidebar), sharing the app's store. The next press
brings it forward, at the link's route. iPhone, iPad and Android navigate in place.

```contract
routes nav:
  inbox "/":
    compose "/compose"

type Page = {
  name: string,
}

component App:
  state draft = "" persist
  resource page = exactPage() as shape Page
  action follow(url: string):
    nav = go(nav, url)
  action edit(v: string):
    draft = v
  view:
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "inbox":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            header display="flex" align-items="center":
              text "Inbox" role="heading" aria-level=1 flex=1
              link href="/compose" target="compose" aria-label="New Message" testId="new-message":
                image "symbol:compose"
            text (draft == "" ? "No draft" : `Draft: ${draft}`) testId="draft-line"
        if e.name == "compose":
          column navigationKey=`${e.id}` position="absolute" inset=0 padding=16 gap=12:
            header display="flex" align-items="center":
              text "New Message" role="heading" aria-level=1 flex=1
            textarea value=draft input=edit aria-label="Message" flex=1 testId="draft"
            text `This window is ${page.name}` testId="window-name"
```

Run it on the Mac with `exact dev macos` or `exact build macos`, or check the
route transitions in a hostless session (`exact open /`, `exact press new-message`,
`exact show`).

What to know:

- **Names.** Empty, `_self`, `_parent` and `_top`, in any case, navigate in
  place. `_blank` requests a new unnamed window on each press. A literal name
  that starts with `_` and is no keyword, or is `window-<n>` (the agent's label
  for a window with no name), is refused; a bound one that starts with `_`
  navigates in place.
- **iPad.** The link above runs `follow` and opens New Message in the
  current window. To request a second scene, replace the link with a button
  whose action calls `openWindow("/compose")`. A standalone iOS app built
  with `core` can open a second scene rooted at `/compose`. An app stamped
  on a prebuilt host (`exact build ios --host-pack`) keeps one scene and
  opens `/compose` in the current window.
- **Which window.** On the Mac, `exactPage().name` is `main` in the first
  window, the `target` in a named window and empty in a `_blank` window.
  On iPad it is empty in every scene. Each window runs the root's tasks.
  If a saved value changes an enabled task's key, the task restarts in
  each window that takes the value. To limit a task to the Mac's first
  window, use `task sync when page.name == "main"`.
- **One store.** Store writes reach readers in the other windows. On a Mac,
  saving a root `persist` state wakes the other windows. Each reads the latest
  saved value before its next action. If two windows append to the draft in
  turn, both edits survive. Concurrent replacements keep the last save.
  Web tabs share settings unless scoped to the window. UIKit scenes and
  Android activities read the saved value only when they open.
- **Closing.** Closing a window ends its session. `main` holds the app: under
  `keepRunning` or with a status item placed, closing it hides it, and a Dock
  click shows it again.
- For the Mac's Settings window, see [a Settings window](settings-window.md).
