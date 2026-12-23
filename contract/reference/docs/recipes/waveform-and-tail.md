<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: a voice note's waveform and a bubble's tail

Draw a voice note's waveform and a chat bubble's tail, each as one `svg` in the row.

**Targets** Web, iOS, macOS

Android and Linux refuse an `svg` path that comes from data.

The waveform is one `path` that `app.ts` writes, not 40 boxes.

```contract
type Note = {
  id: string,
  wave: string,
  duration: string,
}

component Voice:
  resource notes = loadNotes() as shape Note[] else empty()
  view:
    list virtualized=true listStyle="none" flex=1 min-height=0:
      for n in notes key=n.id:
        row align-items="flex-end" padding="3px 12px":
          row align-items="center"
            gap=8
            padding="8px 12px"
            border-radius="18px 18px 4px 18px"
            background-color="light-dark(#e5e5ea, #2c2c2e)"
            testId=`note-${n.id}`
            image "symbol:play" aria-label="Play" font="-exact-headline"
            svg viewBox="0 0 160 28" width=160 height=28 aria-hidden="true" testId=`wave-${n.id}`:
              path d=n.wave fill="light-dark(#6c6c70, #aeaeb2)"
            text n.duration font="-exact-caption1" color="-exact-secondary-label"
          svg viewBox="0 0 8 13" width=8 height=13 aria-hidden="true" testId=`tail-${n.id}`:
            path d="M0 0 C0 6 2 11 8 13 H0 Z" fill="light-dark(#e5e5ea, #2c2c2e)"
```

```ts
function wave(levels: number[]): string {
  return levels.map((level, i) => {
    const height = 4 + 24 * level;
    return `M${i * 4} ${(28 - height) / 2}h2v${height}h-2z`;
  }).join("");
}

export function loadNotes(): { id: string; wave: string; duration: string }[] {
  const levels = Array.from({ length: 40 }, (_, i) => Math.abs(Math.sin(i / 3)));
  return [{ id: "1", wave: wave(levels), duration: "0:23" }];
}
```

```contract-test
test "a note shows its waveform, its duration and its tail":
  clock data
  expect tree has "wave-1"
  expect tree has "tail-1"
  expect text "note-1" == "0:23"
```

- One `path` per waveform is one node to lay out and paint, where 40 boxes are 40; the
  row's height stays its own.
- Shape the path once, in app.ts, when the note loads; the view does no arithmetic.
- The tail is a second `svg` beside the bubble, whose corner on that side is nearly square
  (`4px`), so the two meet without overlapping. Theirs: the `svg` before the bubble, the small corner bottom-left,
  and the mirrored path `M8 0 C8 6 6 11 0 13 H8 Z`.
- iOS, Android and macOS refuse a role such as `-exact-fill` as an `svg` paint. Use a colour, or
  `light-dark(light, dark)` to follow dark mode. The bubble uses the same pair as its tail.
