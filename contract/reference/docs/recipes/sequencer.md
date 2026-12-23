# Recipe: a step sequencer

**Unavailable in the Exact 3 beta.** No beta target plays a Contract
`sequence`, runs the sampler or provides `exactTransport()` or `exactMIDI()`.
Keep a sequencer on Exact 2 if it needs these features.

A syntax rewrite can succeed and `exact check app.contract` can pass even
when the app cannot run. Check a copy with `exact check web`, `exact check ios`
or `exact check android` for each platform you ship.

The `device.midi` grant only clears a warning. For voice notes,
[`@exact/media`](../../../../modules/PACKAGES.md#exactmedia) can return a
finished recording on the web and standalone iOS. Contract cannot import
its live `pcmTap` stream. The beta has no `@exact/media-capture` package.
