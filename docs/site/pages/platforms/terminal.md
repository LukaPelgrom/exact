# Develop and build for the terminal

A terminal app draws its views as text in character cells and runs its TypeScript in Exact's own runtime. `exact tui dev` runs it with live reload, and `exact tui build` packs it into one executable.

## Install the runner

On a Mac or Linux computer, follow [Install Exact](../start.md#install-exact), then install the terminal runner from the clone.

```sh
cargo install --locked --path host/tui-stub
```

This installs `exact-tui-build` and `exact-tui-stub` beside `exact`, where `exact tui` looks for them. `exact setup` does not check the terminal.

## Write a terminal app

A terminal app has its own Contract file, `terminal.contract`, and a TypeScript file, `app.ts`, for its data. Sizes are in character cells: `ch` for columns and `lh` for rows.

```contract
component App:
  resource greeting = hello() as shape string
  view:
    column padding="1lh 2ch" border="1px solid" border-radius=1:
      text greeting
```

```ts
export function hello(): string {
  return "Hello from the terminal";
}
```

A terminal can only draw some styles. The terminal compiler refuses the rest with these IDs:

- `terminal-length`: a length that is not `Nch`, `Nlh`, a percentage, `auto` or 0. A bare number means pixels.
- `terminal-refused`: a style a terminal cannot draw, such as `opacity`, `font-size`, `transform` or `box-shadow`.
- `terminal-tag`: an element a terminal cannot show: `canvas`, `video`, `audio`, `iframe`, `svg` or `picture`.

## Run and build it

```sh
exact tui dev terminal.contract app.ts
exact tui build terminal.contract app.ts -o my-app
./my-app
```

`exact tui dev` takes over the terminal and reloads in place after you save either file, then shows `Reloaded gen 1` and the time the reload took. Pass `--mode inline` to draw below the prompt and keep the terminal's scrollback, instead of the default full screen. Press Ctrl+C to quit. `exact tui build` writes one executable at the `-o` path.

## Read what a person types

A terminal app reads text with `input`, as other apps do. An exported function in `app.ts` answers a `resource` or a `send`, and `tui.invalidate` asks for a resource again. This app keeps a list and adds a line to it when you press Enter:

```contract
type Ack = { ok: bool }

component App:
  resource items = getItems() as shape string[]
  mutation added as shape Ack
  state draft = ""

  action write(value: string):
    draft = value
  action onKey(key: string):
    if key == "Enter" && draft != "":
      send added = addItem(draft)
      draft = ""

  view:
    column padding="0 1ch":
      for item in items key=item:
        text `- ${item}`
      row gap="1ch":
        text ">"
        input value=draft input=write keydown=onKey flex=1 aria-label="New item"
```

```ts
const store = tui.hot.state("items", () => ({ items: ["Milk"] }));

export function getItems(): string[] {
  return store.items;
}

export function addItem(item: string): { ok: boolean } {
  store.items = [...store.items, item];
  tui.invalidate("getItems");
  return { ok: true };
}
```

`tui.hot.state` keeps its value when `exact tui dev` reloads `app.ts`, so an edit does not empty the list. The second argument makes the first value. In a built app it runs once, at launch. To stop a timer before the next version starts, pass a function to `tui.hot.dispose`.

## Control reloads

`exact tui dev` accepts these flags:

| Flag | What it does |
| --- | --- |
| `--mode inline` | Draws below the prompt instead of filling the screen |
| `--reload manual` | Holds each edit until you press Ctrl+Alt+R |
| `--overlay errors-only` | Hides normal reload messages while still showing error and rollback banners |
| `--overlay off` | Hides all automatic overlays, including error banners (`Ctrl+Alt+D` still opens them) |
| `--emit-dts <file>` | Writes the types that `terminal.contract` expects from `app.ts` |
| `--watch <path>` | Also reloads when this file or directory changes |
| `--no-watch` | Runs the app without watching its files |
| `-- <arguments>` | Passes the rest of the line to the app |

If a new version fails as it starts, the last working one returns and shows the error. Ctrl+Alt+D shows the details, and Ctrl+Alt+Z goes back one version.

## Package files and types

`exact tui build` accepts these flags:

| Flag | What it does |
| --- | --- |
| `--mode inline` | Makes the built app draw below the prompt |
| `--embed <path>` | Adds a file or directory to the executable. Use `--embed <path>=<mount>` to pick its mount path, and repeat for more |
| `--emit-dts <file>` | Writes the types that `terminal.contract` expects from `app.ts` |
| `--stub <path>` | Uses this copy of `exact-tui-stub` as the runner |

`app.ts` reads an added file under `/$ibex/`, by the file's own name. For example, after `--embed note.txt`:

```ts
import { readFileSync } from "node:fs";

export function readNote(): string {
  return readFileSync("/$ibex/note.txt", "utf8");
}
```

The [terminal harness](../terminal-harness.md) is a larger terminal app. It edits its own files while it runs and keeps TypeScript values across reloads with `tui.hot.state`.
