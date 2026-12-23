<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: files and grants

Pass values to a function in `app.ts`, and choose where an app keeps settings, files and records.

**Targets** Web, iOS, Android, macOS, Linux

A named function in `app.ts` receives exactly the arguments in its Contract
call. To keep a small value across launches, mark root state with `persist`
and pass the value to the function. Set `app.id` in
`app.json`. Keep each encoded value within 256 KiB on iOS, Android and macOS,
or 65,536 UTF-16 code units on the web. Linux does not save it.

```contract
component Journal:
  state draft = "" persist
  resource summary = summarize(draft) as shape string else empty()
  action edit(value: string):
    draft = value
  view:
    column:
      input value=draft input=edit aria-label="Draft" testId="draft"
      text summary testId="summary"
```

```ts
export function summarize(draft: string): string {
  return draft.trim() || "No draft";
}
```

This example needs no grant. Use a literal `export const grants` in
`app.ts` for capabilities the host supplies, such as `clock` for
`Date.now()`. Put each grant on its own line.

## Choose where to keep data

- For settings and short drafts, see [a remembered setting](persisted-setting.md).
- For read-only JSON, Markdown or text bundled with the app, use
  [shipped data](shipped-data.md). A native module can also read files
  packaged as resources.
- For records, check [which hosts support collections](../../../../docs/site/pages/data.md#check-which-hosts-run-it).
- For a SQLite database on iOS, an [app-owned module](../../../../modules/AUTHORING.md)
  must provide the database operations. Keep the connection in the module
  and expose each transaction as one async operation. On iOS and in the
  hostless runner, each named call starts with fresh TypeScript module state.

The host does not pass a `Storage` object to a named source. Native builds and
the hostless runner refuse `sqlite.open` in `app.ts`. Export each function that
Contract calls by its own name, as `summarize` is here.
