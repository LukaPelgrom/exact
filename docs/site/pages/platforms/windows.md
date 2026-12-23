# Develop and build for Windows

The Windows host is an alpha. It shows an app in a native window on 64-bit x86 Windows 11. Check an app for Windows on any computer, then run and build it on Windows.

## Check an app for Windows

`exact check windows` works on any computer. It reports everything the host cannot show yet, with the line in your app:

```sh
exact check windows
```

For example, a column that should scroll produces this message.

```text
Windows scrolls only a `scroll` or a list. Use one in place of `overflow` on this element.
```

The build and the window apply the same check, so an app that passes opens.

## Install the tools

On Windows x64, install [Git](https://git-scm.com), [rustup](https://rustup.rs/), [Bun](https://bun.com/) and the [Visual Studio C++ build tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). Follow [Install Exact](../start.md#install-exact). The `exact` command looks beside itself for three programs, one of which it copies into each app. Install them from the clone.

```sh
cargo install --locked --path host/windows/app --bin exact-windows-plain
cargo install --locked --path host/windows/app --bin exact-windows-standard --features standard
cargo install --locked --path host/windows/app --bin exact-windows-script --features script
```

The last one runs `app.ts`. Building it needs LLVM's `clang-cl`, with `CC_x86_64_pc_windows_msvc=clang-cl` set, and your app needs the [TypeScript tools](../start.md#typescript-tools). Skip it if your apps have no `app.ts`: `exact setup` then names it as missing, and other apps still build.

You need the C++ tools only to install these programs. Building an app copies one of them and compiles nothing in C++ or Rust.

## Run the app

```sh
exact dev windows
```

The app opens in its own window and restarts after each valid change. After an error, the previous window stays open and the terminal shows the message. An app that saves data closes before its next copy opens, so that two copies never write the same files.

## Build the app

```sh
exact build windows
```

The build writes a folder, `target/exact-windows/build/<app.name>/`, with the app's program and an `app.exact` file that it needs beside it. Move the folder anywhere and open the program. It needs no installer. The first time it opens on a computer, Windows can scan it for up to a minute because it is unsigned. To replace a build that is running, close the app first.

Add `--release` to also write a zip of the folder. The program is not signed, so Windows can warn people who download it. There is no installer or automatic update yet.

## Build Hello from source

`apps/hello` in the checkout that built your CLI is an exception. There, on Windows x64 with MSVC and the Windows SDK, `exact build windows` compiles one executable that holds the app. Start in the root of the checkout.

```powershell
cargo fetch --locked
cd apps/hello
exact build windows --plan --json
exact build windows
.\.exact\build\windows\Hello.exe
```

The plan checks the source and host. The build also checks that the executable can load its embedded plan. If that check fails, fix the reported error in `app.contract` and build again. The previous executable stays in place.

Copy just `Hello.exe` to try it elsewhere. This build is unsigned. Release builds of Hello and toolchains selected through `EXACT_TOOLCHAIN_ROOT` remain blocked.

## Set the window

In `app.json`, set the opening content size and the smallest size under `host.windows.window`. The defaults are 960 by 720, and 320 by 240.

```json
{
  "host": {
    "windows": {
      "window": { "width": 1100, "height": 760, "minWidth": 360, "minHeight": 420 }
    }
  }
}
```

The app opens where the person last left it, and maximized if they left it so. Its title is `app.name` until a `head` in the app sets another.

## What Windows shows

| Area | Runs | Refused by the check |
| --- | --- | --- |
| Text | Headings, paragraphs with mixed styles, links, lists, fonts, spacing, underline and line limits | `text-transform` |
| Layout | Columns, rows, grids, `scroll`, long lists, sticky headers and scroll snapping | Scrolling by `overflow` on any other element |
| Fields | Text, search, email, telephone, URL, number and password fields, any number of them | `textarea`, and date, time, file and color inputs |
| Controls | Buttons, checkboxes, switches, sliders, `select` and progress bars | Radio buttons |
| Pictures | Packaged PNG, JPEG and static WebP, pictures over HTTP, `symbol:` icons and static SVG | Animated vectors |
| Motion | | Animations, transitions and `box-shadow` |
| Dialogs | `dialog`, alerts, `showModal(id)` and `close(id)` | Popovers |
| Commands | `copyText`, `openURL`, `saveFile` with text, `setScheme`, `focus`, `blur` and `scrollIntoView` | `scrollIntoView` with a row number, `openWindow` and other host commands |
| Facts | `exactTime()`, `exactViewport()` and `exactPage()`, whose `platform` is `"windows"` | `exactDelivery()` |
| Logic | Actions, routes and [TypeScript functions](../typescript.md) | Native modules and canvas drawing |

A field's Enter key, input method and undo work as in other Windows programs. Links to web addresses open in the person's browser. The window follows the system's light or dark setting until the app calls `setScheme`. The system's text size enlarges the whole page, and a contrast theme replaces the app's colors with the person's. A `progress` without a value is a still ring. Screen readers can read the page and use its controls through UI Automation.

## Data

- **Small values.** A root `state` with `persist` keeps its value between launches.
- **HTTP.** A `source` can `GET`, and `POST` or `PATCH` with a JSON body, over HTTPS or to `127.0.0.1` and `[::1]`. Custom headers and paths on your own server are refused. Windows never sends a write twice. If the app stops before the answer arrives, the next launch says that the last change may not have been saved.
- **Sample rows.** `local` under `host.windows` in `app.json` serves an address from a file in the app and keeps the person's edits, as [Notes](https://github.com/expo/exact/blob/main/apps/notes/app.json) does.
- **Collections.** An app with a `collection` is refused.

An app that saves anything needs an `app.id` in `app.json`. A built app keeps its data in `%LOCALAPPDATA%\Exact\apps\<app.id>`, and `exact dev windows` keeps separate data in `%LOCALAPPDATA%\Exact\dev\<app.id>`. Opening an app that saves data a second time brings its window forward.

## Build an app with its own Windows host

These five apps build their own executables with the `exact-windows` crate. Each embeds its plan, enables the Cargo features it needs and supplies its own functions. To try Files, run these commands from the root of the clone on Windows.

```powershell
cargo build --release -p exact-windows --features files --bin exact-files
.\target\release\exact-files.exe
```

| Example | Feature | Binary | What it adds |
| --- | --- | --- | --- |
| Files | `files` | `exact-files` | A folder picker, a text filter, picture previews and `copyText` |
| Player | `player` | `exact-player` | WAV, MP3 and MP4 playback, sliders and Windows media controls |
| Sheet | `sheet` | `exact-sheet` | Text fields, TypeScript functions, saving a text file and a warning before closing unsaved work |
| Chat | `chat` | `exact-chat` | A text field, TypeScript functions and pictures inside the conversation |
| Local Chat | `local-chat` | `exact-local-chat` | HTTP requests to a model server on the same computer |

These examples draw text with DirectWrite. To build Sheet, Chat or Local Chat, follow the [Windows TypeScript build setup](https://github.com/expo/exact/blob/main/host/windows/README.md#calculate-a-table) for the pinned tools (`EXACT_TS_TOOLS_DIR`) and LLVM's `clang-cl` (`CC_x86_64_pc_windows_msvc=clang-cl`). In these examples HTTP reaches only `127.0.0.1`.

The [Windows notes](https://github.com/expo/exact/blob/main/host/windows/README.md) describe each feature, a separate forms runner with native text fields and how to write a host for your own app.

## Before you ship

Try the app on the oldest computer you support. Windows draws with the CPU, so a very large window full of text costs more there. The host has been tried on Windows 11 x64 only. Arm computers, Windows 10 and signed delivery are still being qualified. Direct3D 12 is [out of scope for the beta](index.md#not-in-the-beta).
