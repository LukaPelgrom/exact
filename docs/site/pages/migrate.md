# Moving from Exact 2

Exact 3 is the default version of [expo/exact](https://github.com/expo/exact). The two versions have separate Git histories. Keep local edits and uncommitted work in your existing checkout.

## Keep an app on Exact 2

Use the [archived Exact 2 guides](https://exact.expo.dev/docs/exact2/start) and [final source release](https://github.com/expo/exact/releases/tag/exact2-final). To make a separate copy of that release, run this from the parent directory.

```sh
git clone --branch exact2-final https://github.com/expo/exact.git exact2
```

Keep the app pointed at its Exact 2 checkout. The development branch for that history is [exact2-release](https://github.com/expo/exact/tree/exact2-release).

## Try Exact 3 alongside it

Choose a new directory for Exact 3. From the same parent directory, run the following commands. Replace `../my-app` with the path from `exact3` to your Exact 2 app.

```sh
git clone https://github.com/expo/exact.git exact3
cd exact3
cargo run --locked -p exact-cli --bin exact -- migrate ../my-app --from-exact2
```

This prints a migration checklist and leaves your app unchanged. Without a path, the command checks the current directory, which is the `exact3` checkout. [Run Hello](start.md) in the new checkout, then try a small part of your app with a copy of its data. Check the [CLI reference](../../@main/cli/REFERENCE.md#migrate) before moving your build or update process.

## Read the checklist

The first lines describe what each host supports and which migration tools are planned. They appear even for an empty project. A pass means the command finished inspecting the source. It leaves installed data, credentials and updates untouched.

The remaining lines name files in your app, as in this output for an Exact 2 app.

```text
app.json#/rust: Use a value allowed by the manifest schema.
app.contract: ready for `exact migrate --write`.
drums.contract: the sampler, transport, MIDI and sequence playback are unavailable in the beta. Keep these features on Exact 2.
```

- **`app.json`.** Each line names a field by its JSON pointer and says what Exact 3 expects there.
- **Contract files.** The scan includes nested `.contract` files and skips symbolic links, `.git`, `node_modules` and `target`. A line and column point to a manual edit. **Ready** means the syntax can be rewritten. **Unchanged** means the rewriter found no edits. Check each target even when the rewrite succeeds.
- **Unavailable in the beta.** Keep those parts on Exact 2 or remove them from the port. For example, no beta target plays a Contract `sequence` or accepts `exactTransport()` or `exactMIDI()`. A `device.midi` grant only clears a warning. The beta has no `@exact/media-capture` package, and Contract cannot import the live `pcmTap` stream from `@exact/media`.

## Check Siri and Shortcuts metadata on iOS

Exact 3 has no manifest equivalent for a custom Siri question when a value is missing or an offer to open the app on failure. For a tool named `addItem`, the migration checklist identifies both fields.

```text
app.json#/intents/tools/addItem/apple/openOnFailure: Remove unknown key `openOnFailure`.
app.json#/intents/tools/addItem/parameters/name/prompt: Remove unknown key `prompt`.
```

Remove the parameter's `prompt` and the tool's `apple.openOnFailure`, along with `apple.systemImage` and `apple.tool` if present. For these keys, `exact check` reports `[app-manifest]` and `exact build ios --plan` stops with `build.stamp-refused`.

If you keep a [tool descriptor](../../@main/contract/reference/APP-JSON.md#system-integration), each entry in `intents.tools` needs a `title`. Explain inputs with parameter `title` and `description`. String parameters can name an `entity` and numbers can specify `"type": "integer"`. The only Apple settings are `apple.phrases` (each phrase includes `${applicationName}`) and `apple.authentication` (`required`, `local` or `always`).

The prebuilt iOS host cannot run these tools through Siri or Shortcuts. Run `exact build ios --plan --json` in the app directory. Even with a valid descriptor, the plan reports `stampable: false` with `/intents` and `table.tools` in `native_reasons`. Removing `intents` alone leaves `table.tools`.

To use that host, remove both `intents` and the Contract `tool` declarations. Keep the actions and call them from the app's controls. Ask for missing values and let the user correct an error and retry in the app.

## Update Contract files

`exact migrate --write` uses the same rewriter as `contract migrate`. It changes one file in place, so run it on a copy or a committed file for each `.contract` file the checklist marks ready. From `exact3`, run the following command.

```sh
cargo run --locked -p exact-cli --bin exact -- migrate ../my-app/app.contract --write
```

For an Exact 2 file, it updates retired syntax, such as ending each block's first line with a colon and turning a `shape` into a `type`. This Exact 2 declaration:

```contract
shape Note
  id: string
  title: string
```

becomes:

```contract
type Note = {
  id: string,
  title: string,
}
```

If migration stops, the file stays unchanged. Fix each reported problem and run the command again. With `--json`, each finding has a `range` in the original file. If an error appears only after conversion, the message gives the converted line and column and `range` is `null`.

Then check the app for each platform you ship. A check without a host can pass even when every target refuses the app. For example, check the iOS build with this command.

```sh
cargo run --locked -p exact-cli --bin exact -- check ios ../my-app/app.contract
```

Exact 3 has 15 `@exact/*` packages: `auth-session`, `background`, `clipboard`, `device`, `in-app-browser`, `keyboard`, `local-auth`, `local-server`, `maps`, `media`, `notifications`, `oauth`, `photos`, `sign-in` and `webview`.

Check [which operations run on each host](../../@main/modules/PACKAGES.md#where-packages-run) before porting a package call. The web runs selected operations. iOS, Android, macOS and Linux support `writeText` from `@exact/clipboard` as a statement. Standalone iOS and macOS apps without collections support `scheduleLocal`. Adding a grant cannot enable a missing operation.

On the web, record audio with `@exact/media`. Standalone iOS, macOS and Android apps without collections can use the same calls. On iOS the app must also omit Canvas drawers and `worlds`.

For a [live voice meter](../../@main/modules/PACKAGES.md#show-a-live-recording-level), import `audioLevel` from `@exact/media` and declare `resource level = audioLevel() as shape number`. The active recorder supplies a peak from 0 to 1 every 60 ms. The level returns to 0 on stop. Keep the history in the view and clear it when starting a new recording.

For a dismissible source link, add [`@exact/in-app-browser`](../../@main/modules/PACKAGES.md#exactin-app-browser) to `packages` in `app.json`. Import `openBrowser` and `BrowserResult` from that package. Send `openBrowser(url=link)` to a mutation from a press. iOS presents Safari, Android presents a Custom Tab and the web opens a new tab. On macOS the default browser takes over and the call returns `dismissed: false`.

## Move test steps

| Exact 2 step | How to exercise the behavior |
| --- | --- |
| `tap "@browser" dismissed` | Put `answer call "openBrowser" with {"dismissed":true}` before the tap that opens the link. |
| `answer source` | For a declared URL, use [`answer fetch`](testing.md#answer-requests). For a named app source, use [`answer source "load" with "Ready"`](testing.md#answer-a-source-or-module) or run the export in `app.ts`. Use `fail call "load" as unavailable times 1` to exercise a failure. |
| `scroll` | Trigger the app's `scrollIntoView` action with `tap` and assert `expect layout "row" top == 80`. A wheel or touch gesture needs a host. |
| `hold fetch` | In `exact test`, omit the reply and check `expect request` to leave a read pending. A later `answer fetch` applies only to future requests. For a late success, use the session commands below. |
| `request POST` | Drive the action that sends the write and check its method, URL and body with `expect request POST`. For a direct setup write, [set the loopback server](testing.md#set-up-a-test-server) and keep the `request POST` step. |

To test a late read in `apps/notes`, answer the write first. Use the ticket numbers from `exact requests`. Here 3 is the PATCH and 2 is the earlier GET for the same URL. Both reads of the title should print `Ideas, sorted`.

```sh
exact open /notes/2
exact type title --text "Ideas, sorted"
exact press save
exact requests
exact answer 3 --body data/note-2-saved.json
exact clock +100
exact show title
exact answer 2 --body data/note-2.json
exact show title
exact close
```

The test clock stays fixed across writes. If each save sends one mutation and the next press needs a distinct timestamp, put `clock +1` after each save. Use `clock data` for replies alone and `clock settle` to run a pending one-millisecond timer.

For a shared safe-area guide, place the guide above the route loop so both screens can measure it. If the guide belongs to the first route and the test fixes the viewport, check its edge before navigating, for example `expect layout "guide" right == 390`. Then use `expect layout "next" right <= 390`. The runner refuses taps on controls behind the active route.

## Migrate an SVG chart to iOS

UIKit can update a path's `d` value, but the build fixes the number of shapes in each `svg`. If `exact check ios` reports `host.ios.vector` for a loop of independent paths, move the loop outside the `svg`. Give each series a stable ID so it keeps its identity when paths change or coincide.

```contract
type Series = { id: string, d: string }
component App:
  state series = [Series(id="sales", d="M0 0L10 10"), Series(id="costs", d="M0 10L10 0")]
  view:
    column width=20 height=20 position="relative":
      for s in series key=s.id:
        svg position="absolute" inset=0 width=20 height=20 viewBox="0 0 20 20":
          path d=s.d stroke="#127654" fill="none"
```

The column keeps the chart's size even when the list is empty. Give every SVG the original dimensions, `viewBox` and `preserveAspectRatio` so the paths line up in list order. Keep paths that share a clip, blending or group opacity in one drawing. Splitting them can change how overlaps look.

## Shade the inside of an SVG stroke on the web

For fixed artwork, save the complete drawing with its filter as `assets/raised.svg` and use `image "assets/raised.svg" width=160 height=80 alt=""` for a decorative image.

The web publisher refuses inline `fe*` primitives. To keep the path editable, replace the filter definition and its reference with two masks. Each mask cuts a shifted, blurred copy out of a white rectangle. The white areas let the highlight or shade show through along the inside edge of the stroke. Use `userSpaceOnUse` because a horizontal path has a bounding box of zero height.

```contract
component App:
  view:
    svg width=160 height=80 viewBox="0 0 160 80" background-color="#808080":
      defs:
        path id="line" d="M20 40H140" fill="none" stroke-width=12 stroke-linecap="round"
        mask id="light" maskUnits="userSpaceOnUse":
          rect width=160 height=80 fill="white"
          use href="#line" stroke="black" y=3 filter="blur(1.2px)"
        mask id="dark" maskUnits="userSpaceOnUse":
          rect width=160 height=80 fill="white"
          use href="#line" stroke="black" y=-3.6 filter="blur(2.4px)"
      use href="#line" stroke="#406090"
      use href="#line" stroke="black" opacity=0.15 mask="url(#dark)"
      use href="#line" stroke="white" opacity=0.8 mask="url(#light)"
```

For a changing line, replace the first `path` in `defs` with the group below and set `state paths = ["M20 40H140"]` in the component. An action can move the stroke with `paths = ["M20 32H140"]`. Keep the ID on the group. An ID inside the loop belongs to one iteration, so the five `use` elements outside it would lose their reference.

```contract
g id="line":
  for line in paths key=line:
    path d=line fill="none" stroke-width=12 stroke-linecap="round"
```

## Keep custom video controls in full screen on the web

Give the container holding the video and its controls an `id`. Call `requestFullscreen` directly from the button's press action so the browser can use the gesture. No JavaScript module is needed.

```contract
component App:
  state full = false
  action changed(fullscreen: bool):
    full = fullscreen
  action toggle:
    if full:
      exitFullscreen()
    else:
      requestFullscreen("player")
  view:
    column id="player" fullscreenchange=changed:
      video id="clip" src="https://example.com/clip.mp4" width=320 height=180
      button (full ? "Exit full screen" : "Full screen") press=toggle
```

Let `fullscreenchange` update the label. It sends `true` when the container enters full screen and `false` when it leaves, including when the user presses Escape. If the browser declines the request, the label stays the same.

To show the video alone, use `requestFullscreen("clip")` and move `fullscreenchange=changed` to the `video`. The button is then outside the full-screen element.

## Move app logic and data

On the web, iOS, Android, macOS and Linux, replace the `answer` dispatcher with [one named export per app source](typescript.md#export-a-function) in `app.ts`. Declare HTTP reads and writes in Contract `source` blocks. A standalone iOS account app can run TypeScript and display images. Keep private records in its account collection. The macOS collection host still refuses `app.ts`.

| Exact 2 feature | What to use in Exact 3 |
| --- | --- |
| Authenticated requests | A static site can use a [public OAuth client](sign-in.md#sign-in-from-a-static-site). For a cookie session, set [`auth.web.origin`](sign-in.md#sign-in-on-the-web) to a separate account server. The iOS and single-window macOS account builds can fill a `{secret:name}` header from the data protection Keychain. macOS sign-in is unverified for distribution. Linux account requests are limited to the issuer's `GET /api/me`. [Android](sign-in.md#sign-in-on-android) can read the signed-in identity for this activity. It discards the token after UserInfo. For two APIs, see [paired Apple clients](sign-in.md#sign-in-to-two-apis-on-apple-hosts) or [browser PKCE](sign-in.md#sign-in-from-a-static-site). |
| A live feed | The web supports [declared server-sent events](../../@main/web/DATA.md#follow-a-declared-stream). The four native targets refuse `event_streams`. The old `fetch` option `exactStream` cannot open a WebSocket in an Exact 3 app source. WebSocket support for data actors is planned for web, iOS and Android. |
| Files for a named source | On iOS, macOS and Android, [install the storage module](../../@main/modules/AUTHORING.md#keep-files-between-launches). On iOS, an account app keeps its [files separate by account](../../@main/modules/AUTHORING.md#files-for-a-signed-in-account-on-ios). On the web, enable `app-sources` and use `import.meta.storage.fs`. |
| A setting or draft | Declare [root state with `persist`](data.md#save-a-small-value). Web, iOS, Android and macOS can save it. Linux starts from the declared value on each launch. On the web, `web_settings.slots` can [import an older key](../../@main/web/DATA.md#offline-data-on-the-web) on the same origin. |
| Durable rows | macOS and Linux support local collections. iOS, Linux and single-window macOS apps support account collections. [macOS sign-in](sign-in.md#try-sign-in-on-macos) is unverified for distribution. Local iOS collections are limited to a qualification build. Web and Android refuse both forms. See [offline web storage](../../@main/web/DATA.md#offline-data-on-the-web) for alternatives. |

For an app that scans labels, [port the image source](../../@main/modules/AUTHORING.md#port-a-label-scanner) with `exact module install scanner` on iOS and macOS.

## Plan the installed app upgrade

No host performs an in-place Exact 2 upgrade for you. Test with a copy of the app's data before replacing any installation. Choose the handoff for each store.

| Store | Migration |
| --- | --- |
| `persist` | Carry over explicitly declared settings. Declaring a new slot alone does not import an Exact 2 value. |
| `secret.keep` | Preserve credentials in the platform store under the same app ID. Allow for sign-in again until that handoff is available. |
| `storage.fs` | On iOS and macOS, [copy and verify named files before activation](../../@main/modules/AUTHORING.md#import-exact-2-files-on-apple-platforms). The storage provider is app-wide. Keep private records in an account collection. |
| `storage.sqlite` | Provide a native reader called `@exact/migrate-v2` and browser export scripts. Neither ships today. The app must define how its tables map to the new records. |
| Over-the-air updates | Transfer trust through a store binary and retire the old update directory after a successful launch. Keep the two update streams separate today. |

Ship a new mobile binary for Exact 3. For [signed Exact 3 updates](../../@main/toolchain/guides/app.md#opt-a-build-into-signed-updates), source builds on iOS and macOS can bundle `delivery.json`. The prebuilt iOS development host refuses it and the Android hybrid builder omits it. Linux requires `host.linux.updates`. A full web page can stage updates but still runs the embedded build.

## Read the host kind in TypeScript

Exact 3 has no `exactHost()` global in `app.ts`. In `app.contract`, declare `type Page = { platform: string }` above your component. Inside it, use `exactPage()` to pass the platform to a [TypeScript source](typescript.md#export-a-function).

```contract
  resource page = exactPage() as shape Page
  resource host = readHost(page.platform) as shape string
```

`page.platform` is `"web"` in a browser. Native hosts report names such as `"ios"`, `"android"`, `"macos"` and `"windows"`. To keep the two values that `exactHost()` returned, add this function to `app.ts`.

```ts
export function readHost(platform: string): string {
  return platform === "web" ? "web" : "native";
}
```

The host kind alone cannot tell you whether on-device speech recognition is available. Check that separately with your speech recognizer.
