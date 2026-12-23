# Two sessions in one AppKit window

To build and run this example, or to use its pattern in an app, read
[Embed game sessions in an AppKit window](../../../guide/APPKIT.md).

`tests/Check.swift` sends key events through an AppKit window and supplies
display timestamps so it can compare Play against an uninterrupted control. It
switches between ticks, leaves a movement key held across focus loss and sends a
new press after closing and reopening. With `--live-display`, on a visible,
unlocked display, it also requires a tick from the reopened view's own display
link.
