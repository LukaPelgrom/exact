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
```

- **`app.json`.** Each line names a field by its JSON pointer and says what Exact 3 expects there.
- **Contract files.** The scan includes nested `.contract` files and labels each one ready, unchanged or in need of repair. It skips symbolic links, `.git`, `node_modules` and `target`. A line that gives a line and column needs a manual edit.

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

Then check the file. It reports what the migration left, such as an import from a package that Exact 3 does not have. Pass a host (such as `check web` or `check ios`) to also check target support.

```sh
cargo run --locked -p exact-cli --bin exact -- check ../my-app/app.contract
```

Exact 3 has 13 `@exact/*` packages: `auth-session`, `background`, `clipboard`, `device`, `keyboard`, `local-auth`, `local-server`, `media`, `notifications`, `oauth`, `photos`, `sign-in` and `webview`.

Check [which operations run on each host](../../@main/modules/PACKAGES.md#where-packages-run) before porting a package call. The web runs selected operations. iOS, Android, macOS and Linux support `writeText` from `@exact/clipboard` as a statement. Standalone iOS builds also support audio recording through `@exact/media`. Standalone iOS and macOS apps without collections support `scheduleLocal`. Adding a grant cannot enable a missing operation.

## Move test steps

| Exact 2 step | How to exercise the behavior |
| --- | --- |
| `answer source` | For a declared URL, use [`answer fetch`](testing.md#answer-requests). For a named app source, use [`answer source "load" with "Ready"`](testing.md#answer-a-source-or-module) or run the export in `app.ts`. Use `fail call "load" as unavailable times 1` to exercise a failure. |
| `scroll` | Trigger the app's `scrollIntoView` action with `tap` and assert `expect layout "row" top == 80`. A wheel or touch gesture needs a host. |
| `hold fetch` | To leave a read pending, omit its reply and check `expect request`. To test completion separately, supply `answer fetch` before the request. The hostless driver cannot release a held response later. |
| `request POST` | Drive the action that sends the write and check its method, URL and body with `expect request POST`. For a direct setup write, [set the loopback server](testing.md#set-up-a-test-server) and keep the `request POST` step. |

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

## Move app logic and data

On the web, iOS, Android, macOS and Linux, replace the `answer` dispatcher with [one named export per app source](typescript.md#export-a-function) in `app.ts`. Declare HTTP reads and writes in Contract `source` blocks. A standalone iOS account app can run TypeScript and display images. Keep private records in its account collection. The macOS collection host still refuses `app.ts`.

| Exact 2 feature | What to use in Exact 3 |
| --- | --- |
| Authenticated requests | Web pages use a cookie session. A static site can set [`auth.web.origin`](sign-in.md#sign-in-on-the-web) to a separate account server. The iOS and single-window macOS account builds can fill a `{secret:name}` header from the data protection Keychain. macOS sign-in is unverified for distribution. Linux account requests are limited to the issuer's `GET /api/me`. Android refuses account reads. See [Sign-in and secrets](sign-in.md). |
| A live feed | The web supports [declared server-sent events](../../@main/web/DATA.md#follow-a-declared-stream). The four native targets refuse `event_streams`. The old `fetch` option `exactStream` cannot open a WebSocket in an Exact 3 app source. WebSocket support for data actors is planned for web, iOS and Android. |
| Files for a named source | On iOS, macOS and Android, [install the storage module](../../@main/modules/AUTHORING.md#keep-files-between-launches). On the web, enable `app-sources` and use `import.meta.storage.fs`. |
| A setting or draft | Declare [root state with `persist`](data.md#save-a-small-value). Web, iOS, Android and macOS can save it. Linux starts from the declared value on each launch. On the web, `web_settings.slots` can [import an older key](../../@main/web/DATA.md#offline-data-on-the-web) on the same origin. |
| Durable rows | macOS and Linux support local collections. iOS, Linux and single-window macOS apps support account collections. [macOS sign-in](sign-in.md#try-sign-in-on-macos) is unverified for distribution. Local iOS collections are limited to a qualification build. Web and Android refuse both forms. See [offline web storage](../../@main/web/DATA.md#offline-data-on-the-web) for alternatives. |

## Plan the installed app upgrade

No host performs an in-place Exact 2 upgrade for you. Test with a copy of the app's data before replacing any installation. The following steps are planned.

| Store | Planned migration |
| --- | --- |
| `persist` | Carry over explicitly declared settings. Declaring a new slot alone does not import an Exact 2 value. |
| `secret.keep` | Preserve credentials in the platform store under the same app ID. Allow for sign-in again until that handoff is available. |
| `storage.fs` | Copy files by key before switching to the new store. Keep the old files until you verify the copy. |
| `storage.sqlite` | Provide a native reader called `@exact/migrate-v2` and browser export scripts. Neither ships today. The app must define how its tables map to the new records. |
| Over-the-air updates | Transfer trust through a store binary and retire the old update directory after a successful launch. Keep the two update streams separate today. |

Ship a new mobile binary for Exact 3. For [signed Exact 3 updates](../../@main/toolchain/guides/app.md#opt-a-build-into-signed-updates), source builds on iOS and macOS can bundle `delivery.json`. The prebuilt iOS development host refuses it and the Android hybrid builder omits it. Linux requires `host.linux.updates`. A full web page can stage updates but still runs the embedded build.

## Read the host kind in TypeScript

Exact 3 has no `exactHost()` global in `app.ts`. In `app.contract`, declare `type Page = { platform: string }` above your component. Inside it, use `exactPage()` to pass the platform to a [TypeScript source](typescript.md#export-a-function).

```contract
  resource page = exactPage() as shape Page
  resource host = readHost(page.platform) as shape string
```

`page.platform` is `"web"` in a browser. Native hosts report names such as `"ios"`, `"android"` and `"macos"`. To keep the two values that `exactHost()` returned, add this function to `app.ts`.

```ts
export function readHost(platform: string): string {
  return platform === "web" ? "web" : "native";
}
```

The host kind alone cannot tell you whether on-device speech recognition is available. Check that separately with your speech recognizer.
