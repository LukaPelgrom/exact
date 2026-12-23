# Recipe: motion

`transition` handles changes; `keyframes` and `animation` handle entrances or loops;
`-exact-exit-animation` for removal, `-exact-layout-transition` for layout.

**Targets** Web, iOS. The web skips exit and layout animations.

```contract
keyframes rise:
  from opacity=0 translate="0px 8px"
keyframes leave:
  to opacity=0 scale=0.96 animation-timing-function="ease-in"
keyframes breathe:
  50% opacity=0.4

type Media = {
  prefersReducedMotion: bool,
}

component App:
  resource media = exactViewport() as shape Media
  derive still = media.prefersReducedMotion
  state items = ["Kick", "Snare", "Hat"]
  state open = false
  action toggle:
    open = !open
  action remove(name: string):
    items = items.filter(i => i != name)
  view:
    column padding=16 gap=8:
      button press=toggle testId="toggle":
        text "Details"
      text "Saving…" animation=(still ? "none" : "breathe 1.6s ease-in-out infinite")
      column height=(open ? "auto" : "0px")
        overflow="hidden"
        inert=(!open)
        -exact-layout-transition=(still ? "none" : "320ms ease")
        text "Shown" opacity=(open ? 1 : 0) transition=(still ? "none" : "opacity 200ms ease")
      for name in items key=name:
        row gap=8
          animation=(still ? "none" : "rise 300ms both")
          -exact-layout-transition=(still ? "none" : "320ms ease")
          -exact-exit-animation=(still ? "none" : "leave 200ms ease-in both")
          text name flex=1
          button press=remove(name) testId=`remove-${name}`:
            text "Remove"
```

- **Animates:** translate, scale, rotate, opacity, colours, `box-shadow`, SVG geometry,
  numeric `height`, `font-weight`, `font-stretch`, `font-variation-settings`. Other layout
  properties are refused; use `-exact-layout-transition`. A native `button` animates
  only opacity and transforms.
- On the web, use `transition="filter 200ms ease"` to animate a change from
  `blur(2px)` to `blur(6px)`. For a list, keep the functions in the same order
  at both ends. Native hosts do not animate filters.
- **Spring:** `-exact-spring(stiffness, damping, mass)` is transition timing without
  duration; `animation` refuses it.
- **Hover/focus scale:** `:hover` and `:focus-visible` accept `scale=1.08`. Set
  `transition="scale 150ms ease"` on the node. Paint and hits grow; layout stays fixed.
  Leaving restores it.
- **Keyframes:** literals or app `fn` on constants.
- **Exit:** an `if` arm or `for` row leaves layout at once, inert; siblings use their layout
  transitions. The exit must end. Unsupported in a screen being popped, and on Linux.
- **Layout:** moves/resizes the surface; children jump, unscaled.
  Matching `sharedElement` names pass validation on iOS, macOS and Android, but the hosts do not animate the handoff.
- **Expand/collapse:** keep content mounted in a clipped wrapper; toggle `height` between `"0px"` and `"auto"`. An `if` row appears at full size; siblings slide over it.
- **JS target:** bound exit/layout values must be binding literals.
- **Stagger:** use delays. After motion, use gated `after(ms, action)`.
- **Reduced motion:** gate on `exactViewport()`; drive `prefer prefers-reduced-motion reduce`.
- **Check:** `clock settle` ends it; `screenshot .exact/m.png over 600 every 50` films it.

## Resizing a preview on iOS

With Reduce Motion off, run each example as `app.contract`. Tap **Toggle size**,
wait for the preview to reach full size, then tap again.

In the first example, both branches name the same preview and request an
800 ms layout transition. The preview jumps to its new size in both
directions because switching branches replaces the box.

**Targets** iOS

```contract
style Resize:
  -exact-layout-transition="800ms ease"

component App:
  state large = false
  action toggle:
    large = !large
  view:
    column padding=24 gap=16:
      button press=toggle:
        text "Toggle size"
      if large:
        box class=Resize sharedElement="preview" width=260 height=160 background-color="AccentColor"
      else:
        box class=Resize sharedElement="preview" width=80 height=60 background-color="AccentColor"
```

When both sizes belong to one screen, keep the box mounted. This version
animates the same box in both directions.

**Targets** Web, iOS, Android. The web changes the size without animating it.

```contract
style Resize:
  -exact-layout-transition="800ms ease"

component App:
  state large = false
  action toggle:
    large = !large
  view:
    column padding=24 gap=16:
      button press=toggle:
        text "Toggle size"
      box class=Resize
        width=(large ? 260 : 80)
        height=(large ? 160 : 60)
        background-color="AccentColor"
```
