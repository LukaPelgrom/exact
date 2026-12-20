# LLP 1019: Fonts: declared, not loaded

**Type:** RFC
**Status:** Stub; public text pending

A font is a declaration in the Contract, compiled to plan tables and registered by the host before first layout, never loaded while the app runs. A bundled family gets an id from the compiler, and installed or generic families are named as lists.

Declare each face as a TrueType or OpenType file under `assets/`. Native hosts that bundle fonts keep the source bytes. The web build encodes each face as [WOFF2](https://www.w3.org/TR/WOFF2/) to reduce download size. It transforms `glyf` and `loca` together when present and declares `format("woff2")`. The build record tracks the source file. The published URL and artifact revision identify the encoded bytes (LLP 1240.006 D1).

The rest of its public text has not been written. Cite it by number, and do not rely on content it does not yet have.
