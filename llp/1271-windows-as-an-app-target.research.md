# LLP 1271: Windows as an app target

**Type:** Research
**Status:** Active, 2026-12-23
**Systems:** `host/windows/`, `cli/`, `host/linux/`, Windows delivery and checks
**Related:** LLP 1197 (Windows host, D1 to D7), LLP 1197.000, LLP 1207 (D8), LLP 1209.010 (D3), LLP 1231.000 (Linux packages), LLP 1258 (macOS surface), LLP 1269, LLP 1271.000 to LLP 1271.007

## Summary

An app is a Windows target when its author can run `exact check windows`,
`exact dev windows` and `exact build windows` in the app directory, and
everything the check accepts works in the window. Without the packaged
runner neither holds: `exact-windows` runs a loose plan, and richer behaviour
needs a Rust executable written for one app.

This document measures the gap, divides the work into LLP 1271.000 to
LLP 1271.007 and says what each closed. LLP 1197 keeps every
platform decision it made. Windows stays outside the release matrix until
the trials and delivery checks in LLP 1209.010 D3 pass.

## 1. What the loose-plan runner accepts

Compile each app under `apps/`, without its fixtures, for the target and
apply that host's admission. At `4b296f962e`, before the packaged runner:

| Host | Real apps accepted, of 36 |
|---|---:|
| Linux | 28 |
| macOS | 27 |
| Windows, general runner | 6 |

No app passes on Windows and fails on Linux. The 30 refused apps are
blocked by the following. An app can need several.

| Missing | Apps and documentation samples blocked |
|---|---:|
| More than one plain text field | 21 |
| Packaged pictures and `symbol:` icons | 16 |
| App functions in `app.ts` or Rust | 16 |
| HTTP writes, headers and reads from the app's origin | 7 |
| SVG | 6 |
| `showModal` and `close(id)` | 6 |
| Native modules and views | 5 |
| `copyText` | 5 |
| Canvas worlds | 4 |
| `saveFile` | 4 |

## 2. What that runner accepts and does not do

Its admission also lets through constructs the window does not perform. These
are worse than refusals, because the author learns of them from a user.

| Construct | What happens |
|---|---|
| `select` | Draws every option's title as one label. A press does nothing. |
| `checkbox`, `switch`, `radio` | The state changes. The box looks the same. |
| Date, time and file inputs | An empty box. A press does nothing. |
| `state … persist` | The value is discarded at close. |
| Swipes, long presses, drags and double clicks | The listeners never run. |
| `exactTime()` beside a GET | Reads as 1970 in UTC and `en-US`. |
| `exactViewport()` | Refused, unless the app also declares a GET. |
| Keyframes, transitions and `box-shadow` | Not drawn. |
| Font family, letter spacing, decoration and line clamping | Ignored by the Windows text code. |
| Text, headings, lists, links and buttons | Absent from UI Automation. |
| A long page | Scrolls with no scroll bar. |

The first cause is that Windows names only the constructs it refuses. Linux
names the styles and properties it accepts and refuses the rest.

## 3. The program

| RFC | Decides | Keep only if |
|---|---|---|
| [1271.000](1271.000-windows-app-package-and-admission.rfc.md) | One package, one admission table and the prebuilt runners | The check, the build and the runner agree on every app in the census, and packaged Hello links no editor, network client, image decoder or rasterizer |
| [1271.001](1271.001-windows-commands-and-packaging.rfc.md) | `check`, `dev`, `build` and `setup` | Hello and one app with a GET go from a clean directory to a running window with those commands alone, and a failed build leaves the running app open |
| [1271.002](1271.002-windows-fields-and-controls.rfc.md) | Several fields, the form controls and scroll bars | Each accepted control works by mouse, keyboard and UI Automation in the real window, and moving focus loses no text or undo history |
| [1271.003](1271.003-windows-pictures-and-vectors.rfc.md) | Packaged pictures, symbols and SVG | A symbol and a static vector match the shared geometry at 96 and 192 DPI |
| [1271.004](1271.004-windows-data.rfc.md) | Saved state, host facts, HTTP writes, the local store and app functions | Notes loads, edits, saves and reopens. Saved state survives a kill during a write. A write whose result is unknown is never sent twice |
| [1271.005](1271.005-windows-desktop-behaviour.rfc.md) | Window settings, dialogs, commands and system appearance | Each accepted command has an observed effect in the real window |
| [1271.006](1271.006-windows-accessibility-tree.rfc.md) | The UI Automation tree | An external client can read and operate every accepted control |
| [1271.007](1271.007-windows-text-and-frames.rfc.md) | Text drawing and the frame time of the CPU painter | Text matches its measured layout, and a full redraw meets the time in its D3 |

### Order

Build whole journeys, and add to each only what its app needs.

1. Measure the painter and settle text (007).
2. Packaged Hello, with the four commands and its accessible text (000, 001,
   006).
3. An app that reads over HTTP and scrolls.
4. Notes: load, edit, save and reopen (002, 004).
5. A form with several fields and a dialog (002, 005).
6. Pictures, vectors and app functions (003, 004), then the rest of 005.

A control's role, state and actions land with the control. Each step adds
the admission rows it makes true. A construct that fails its bar stays
refused, with the reason and the line in the app.

### The measure

The packaged runner accepts 16 of the 36, and
[a test](../host/windows/app/tests/census.rs) holds that list. The loose-plan
runner accepts 6. Of those, Hello, Apple Tabs, Apple Text, Product Tabs and Text
Benchmarks (`tier2-text`) remain. Apple Gestures leaves,
because its listeners never run. These join:

| App | Needs |
|---|---|
| Notes | A field in each of two pages, PATCH and the local store |
| Apple Fields, Apple Alerts, Apple List | Fields |
| Navigation Forms, Studio | Fields, writes, `showModal` and a loopback server |
| Apple Navigation, Forma Starter | Symbols |
| Apple Images | Packaged pictures and image events |
| Apple Vectors | SVG |
| Apple Appearance | Scroll snapping, sticky headers, grouped lists and hover |

An accepted app counts only after its main journey has run in the packaged
runner on Windows x64. On 2026-12-23 each of the 15 beside Hello ran its journey
through UI Automation on the reference PC, in a program that
`exact build windows` had made. Apple List had no server to give it rows, and
the two text apps only had to show their page. Their windows opened in 58 to
99 ms, except at a first start that waited for the system's virus scan.

### What holds and what is owed

| RFC | Verdict | Owed |
|---|---|---|
| 1271.000 | Keep. The check, the build and the runner agree on all 36 apps | Link `standard` from prebuilt parts. Remove the forms runner's `apps` mode. Build Hello by the same route as every other app |
| 1271.001 | Keep, revised. Verify and develop with the installed program, because Windows scans each new copy | A signature, an installer and an icon |
| 1271.002 | Keep, revised. One editor serves every field | Radio buttons, `textarea`, and date, time, file and colour inputs |
| 1271.003 | Keep | Animated vectors |
| 1271.004 | Keep. 200 kills during a write left no wrong value | `PUT`, `DELETE`, headers and collections |
| 1271.005 | Keep | Popovers, motion, `box-shadow`, `reload()`, `openWindow`, and a back button drawn by the host |
| 1271.006 | Keep, revised. One root lives as long as its listeners | The Scroll and Window patterns, a progress bar's value, and a check with Narrator |
| 1271.007 | Keep. The CPU painter meets its limits | Packaged fonts and `text-transform` |

Hello alone builds from source into one file, which needs the Rust and C++
tools, takes minutes and publishes nothing to UI Automation. Every
other app stamps a prebuilt program in under a second. Two routes behind one
command are hard to explain, so choose one before Windows enters the release
matrix.

## 4. Left out

- **Fieldbook.** Six of its functions need a native document store, and it
  opens a second window.
- **The server-driven demo.** It needs remote screens and widget surfaces.
- **Notes Document.** It is a Markdown editor with files, search and
  recovery, and it keeps its own executable.
- **Touch gestures.** Decide which have a mouse form before accepting any.
- **Canvas worlds.** They need Direct3D 12, which is
  [deferred](../rules/DEFERRED.md). Refuse them by name.
- **Native modules and views.** Each app would need its own build of the
  host. Settle the package first, then decide how a module links to it.
- **Accounts and origin collections.** They need a browser sign-in and
  qualified durable storage (LLP 1197 D6).
- **Files, Player, Sheet, Chat and Local Chat.** They keep their own
  executables. Their host functions are Windows bindings written for one
  app. Linux and macOS refuse the same five.
- **A signed installer and self-update.** They need a certificate and
  clean machines (LLP 1197 D6). LLP 1271.001 ships a portable directory.
- **Several windows in one process, a menu bar, tray items, notifications
  and drag and drop.** No app in the target set needs them on Windows.
- **A GPU presenter.** LLP 1197 D4 and W1 own that trial.

## 5. What one machine can show

The checks run on Windows 11 x64. They say nothing about ARM64, Windows
10, another GPU vendor or a move between monitors of different scale. LLP
1197 D7 keeps those rows open. Portable logic runs headless on every gate
host, and cross-compilation checks only that Windows code type-checks.
