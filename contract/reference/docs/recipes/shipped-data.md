<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Recipe: data the app ships

Ship a JSON, Markdown or text file with the app and read it in Contract, with its types checked at build time.

**Targets** Web, iOS, Android, macOS, Linux

Declare a `.json`, `.md` or `.txt` file with a top-level `data <name>: <Type> from "./path"`. The
build checks it against its Contract type, and reading it needs no JavaScript. On the web it also
works on pages rendered at build time (`render=build pages=…`).

```contract
type City = {
  id: string
  name: string
  country: string
}

data cities: City[] from "./cities.json"

component Cities:
  view:
    list(listStyle="none"):
      for c in cities key=c.id:
        row(gap=8, padding="8px 16px"):
          text(c.name, testId=`city-${c.id}`)
          text(c.country, color="-exact-secondary-label")
```

Put `cities.json` beside `app.contract`. The path is relative and stays inside the app's folder. A
file can be up to 16 MiB. The build refuses unknown and duplicate JSON keys.

```json cities.json
[{ "id": "1", "name": "Lyon", "country": "France" }, { "id": "2", "name": "Osaka", "country": "Japan" }]
```

- Share static data across `.contract` files via `use cities from "./cities.contract"`.
- To transform or index the data in TypeScript, pass it to a function in `app.ts`:
  `resource names = cityNames(cities) as shape string[] else empty()`. It needs no grant. The
  web refuses a function that imports the JSON file itself.
- For a file that a native module opens at run time, list it in `host.ios.resources` or
  `host.macos.resources` in `app.json` and read it in Swift with `Bundle.main`
  ([files and grants](files-and-grants.md)). `from` is any file or folder in the app except
  secrets and signing keys.
