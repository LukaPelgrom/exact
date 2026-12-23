<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a corner overlay

Put a badge button on the corner of a picture, and keep the picture and the badge as two separate buttons.

Let the picture set the size of a relatively
positioned view. Place the badge button itself at the corner. The two buttons
are siblings, so a tap on the exposed picture and a tap on the badge can
perform different actions.

**Targets** Web

```contract
component App:
  state selected = ""
  action openProfile:
    selected = "Profile"
  action openUpdates:
    selected = "Updates"
  view:
    column:
      view align-self="flex-start" position="relative":
        button press=openProfile aria-label="Open profile" display="block" padding=0 border-width=0:
          image "assets/profile.png" alt="" display="block" width=96 height=96
        button press=openUpdates aria-label="Open updates" position="absolute" inset-block-start=0 inset-inline-end=8:
          text "3"
      text selected
```

Supply the picture at `assets/profile.png`. In a wider column,
`align-self="flex-start"` lets the positioned view fit the picture. Edit the
picture's width to move the corner. The badge can grow without resizing the
picture. The image has empty alternate text because its button supplies the
accessible name.

In horizontal writing, `inset-block-start=0` puts the badge at the top.
`inset-inline-end=8` leaves 8 pixels on the right in a left-to-right subtree
and on the left in a right-to-left subtree. iOS, Android, macOS and Linux
refuse these two properties: write `top=0 right=8` there. That corner stays on
the physical right in both directions. Use one coordinate system for
declarations that could set the same edge.

## When both items should size the stack

Place both items in row 1, column 1 of a grid. Both participate in sizing.
A long caption can widen the stack and a tall picture can set its height.
Linux refuses this grid.

**Targets** Web, iOS, Android, macOS

```contract
component App:
  view:
    column:
      view display="grid" align-self="flex-start":
        image "assets/profile.png" alt="Profile"
          display="block"
          width=96
          height=96
          grid-row="1"
          grid-column="1"
        text "Updates from this profile" grid-row="1" grid-column="1" align-self="end"
```
