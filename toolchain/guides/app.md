<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Build an app and check a mobile update

Run these commands in the app directory. Setup checks host prerequisites.
It does not check signing identities or the availability of store exporters.

```sh
exact setup --check
exact fmt --check app.contract
exact check app.contract --json
exact verify
exact build web --release --profile direct
```

The web needs no platform SDK on any computer. For a website, the last
command is the release: it writes the site to `.exact/build/web/` in the
app directory.

## Inspect mobile releases

```sh
exact build ios --release --profile app-store --plan --json
exact build android --release --profile play --plan --json
```

Exit zero means the plan completed. Read `result.state` and `result.blockers`.
Without a prepared input these plans are `blocked`. Follow the
[store guide](store.md) to prepare a module or archive, export locally
and review optional service handoffs. Development stamping still uses
the matching iOS host pack.

A game runs the same commands: `exact check` and `exact verify` cover its
Contract HUD, and `exact build web` adds the world only when `web_worlds` in
`app.json` names a built game directory.
[Package the game](../../web/AUTHORING.md#package-a-game-and-its-contract-hud)
to build the HUD and the world together. The `app-store` and `play` plans report
`permits_native_code_ota: false`: a store release takes no compiled Rust
through an update, so a change to a game's simulation ships as a new store
build. The [Play worker](store.md#prepare-on-a-trusted-checkout) packages
the Android renderer when the app declares a world.

## Opt a build into signed updates

Place the release operator's `delivery.json` in the app directory before
building. The file (at most 32 KiB) carries the signed
trust root (`root_text` and `root_version`), `domain`, `channel`, an
HTTPS `origin` URL (or literal loopback HTTP for local testing), and the
build's `target`, `runtime_abi`, `plan_format` and `schema_version`.
Omit credentials, query strings and fragments from the URL.

- On iOS, the [Mac worker](store.md#prepare-on-a-mac) validates and
  bundles the file when it builds a native app from source. The prebuilt
  development host used by `exact build ios` refuses it.
- On macOS, build from source without a host pack, collections or bundled
  HTML pages to include the validated file. The build adds the host
  features it linked to the bundled file's `linked_capabilities`, under
  `host.macos.v1` (see [Sign a Mac update](#sign-a-mac-update)). Do not
  declare these names yourself.
- Static web builds validate and bundle the file unless you build a
  fragment. The generated page stages updates and displays the embedded build.
- Linux reads `delivery.json` only when `host.linux.updates` is set in
  `app.json`. See [Linux signed updates](../../docs/site/pages/platforms/linux.md#signed-updates).
- The Android hybrid builder (`exact build android` and
  `toolchain/mobile_worker.py`) does not bundle `delivery.json` yet.
  If the file is present, `exact build android` warns that the app cannot
  receive signed updates. The warning also appears with `--plan`. Add
  `--strict` to stop before packaging.

### Create a trust root

The installed CLI signs updates offline. For a new stream, save the build inputs in
`config.json`. Replace the example domain, origin and binary values with
those of the app. Include any installed `grants` and `linked_capabilities`.

```json
{
  "domain": "com.example.notes",
  "channel": "stable",
  "origin": "https://updates.example.com/notes",
  "target": "ios-arm64",
  "runtime_abi": 1,
  "plan_format": 7,
  "schema_version": 1
}
```

On an offline machine, choose a new directory under a private parent.
The signer saves unencrypted Ed25519 PKCS#8 keys. Keep the entire
directory outside the checkout and any published files.

```sh
exact keys config.json --out ../private/notes
cp ../private/notes/delivery.json ../my-app/delivery.json
```

Only `delivery.json` goes into the app. It contains the signed public
root, valid for 90 days. Keep `root.pk8` offline. Transfer the
`release` directory privately to one signing machine and preserve its
sequence file between updates. Use one directory per target and channel.
This example creates the initial root only. Plan a root rotation or
a replacement binary before expiry.

### Sign an update

Prepare the manifest and blobs described below. Sign an initial recovery
snapshot of the embedded generation with sequence 1. For a successor,
use the digest approved by `exact push --check` and a higher sequence.
Supply the source revision that produced the manifest and the build’s
`delivery.json`. For the recovery snapshot, compute the SHA-256 of the
reviewed manifest bytes and use it as `approved_sha256`.

```sh
exact sign next/manifest.json --keys ../private/notes/release \
  --bootstrap delivery.json --sha256 "$approved_sha256" \
  --sequence 2 --commit "$revision"
```

The signer checks the exact manifest bytes, signs targets and a timestamp
valid for up to 24 hours, verifies the result against the build and
writes `next/update.json` beside the manifest. It refuses to overwrite a
file. If writing fails after reserving a sequence, use a higher one.
Keep the private keys and sequence file together on the signing machine.
Stage the update to check its blobs and compatibility before publishing.

### Sign a Mac update

A Mac executable runs only the host features its build linked. Build the
candidate from source with the same `delivery.json`, then copy
`linked_capabilities` from the candidate's bundled
`Contents/Resources/delivery.json` into the manifest unchanged. The list
names the features the candidate's plan selected and has one
`host.macos.v1.plan:<sha256>` entry, the digest of the candidate's
`Contents/Resources/plan.bin`. Ship that `plan.bin` as the manifest's
`plan.bin` asset. If the candidate bundle also has
`Contents/Resources/app.ibc`, ship it as the `app.ibc` asset: the
installed app loads the plan and its bytecode as one pair.

`exact push` does not take a Mac target. Review the manifest, use the
SHA-256 of its bytes as `approved_sha256`, and pass the installed build's
bundled `delivery.json` to `exact sign`. Publish the resulting
`update.json` at the `origin` URL and each blob at `blobs/<sha256>` in
the directory that contains it.

The signer refuses a manifest that lists the features of another
`plan.bin`. The signer, and the installed app when it fetches the
update, refuse a manifest without the list (`capability
host.macos.v1`) and one that names a feature the installed executable
did not link, for example `capability host.macos.v1.tooltips`. The app
keeps its current release. Ship a new executable instead, or remove the
feature from the update.

The list covers the host selection and the engine's native tables. The
installed app still checks other engine tables, such as expressions and
properties, when it opens the plan, and returns to the last good release
after two failed launches. The check compares feature names, not values
that the build writes into the app, such as route sheet heights. A Mac
app built before the build recorded its features refuses every update
that lists them; give it a new executable.

## Check one pair of updates

Use this workflow when a release operator has supplied all of the following.

- `delivery.json` is the exact copy from the intended iOS, Android or Linux
  build. Verify its provenance separately.
- `prior/update.json` contains signed recovery metadata. For a first update
  use a signed snapshot of the embedded generation.
- `next/manifest.json` contains the proposed bundle manifest. Each generation
  has its own `blobs/<sha256>` files. Mobile manifests include `evolution.json`.
  Linux manifests list `app.exact` alone for next launch and also include
  the build's unchanged `evolution.json` for live updates.

```sh
exact push --check --bootstrap delivery.json --recovery prior/update.json \
  --candidate next/manifest.json --json
```

Save `result.comparison` as `comparison`. Review the manifest identified
by `result.manifest_sha256` and `result.manifest_bytes`. Use that digest
as `approved_sha256` with [exact sign](#sign-an-update). Bring the resulting
`next/update.json` back to the staging machine.

```sh
exact push --stage --bootstrap delivery.json --recovery prior/update.json \
  --candidate next/update.json --expect "$comparison" --out stage --json
```

Use a fresh directory under an existing parent. Check the release identities
and the file receipts. The local result contains `stage/candidate.json` and
verified blobs. Neither command changes a live origin, verifies that a device
runs the named predecessor or tests recovery on hardware.

### Check expressions and style values for an iOS build

Keep the unsigned `.app`, its sibling `linked-expressions.json` and a
trusted copy of the release build receipt. Signing changes the executable
digest. For a Mac worker build, extract the unsigned app from its archive
or IPA and put the worker's top-level record beside the app.

Set `record_sha256` to the 64 hex digits in the build receipt's artifact
revision for `linked-expressions.json` (omit the `sha256:` prefix). For
a worker build, use `files["linked-expressions.json"].sha256` from the
verified `input.json`. Calculating the digest from the record you are
checking would let edits to the link record pass undetected.

Use the bundled bootstrap, which can differ from the source file.

```sh
exact push --check --ios-build "$record_sha256:App.app/App" \
  --bootstrap App.app/delivery.json --recovery prior/update.json \
  --candidate next/manifest.json --json
```

Run the check for each installed build. When the recorded keys match,
`result.ios_expressions.status` reads `checked` and `result.ios_styles.status`
reads `partial`. The check covers generated style cases and selected readers.
Other readers, including display scope and paint options, can still prevent
the app from opening the plan. Test the signed update on each build through
an isolated feed before rollout.

Pass the same option and bootstrap to `--stage`. For a local set, supply
the option to both `--check` and `--publish`. A missing key stops the
command before any route stages. Changing or dropping the record
invalidates approval. An unchanged publication retry acknowledges the
earlier check.

Use a version 2 record. A missing, mismatched or expression-only record
stops the command with `not checked`.
Dynamic world products and separate Canvas archives have no fixed record.
Omitting the option skips the check and leaves the receipt unchanged.

The check counts missing expression uses and style bindings that need
a value or reader key absent from the record. Changing `padding-top` from
`env(safe-area-inset-top)` to `env(safe-area-inset-bottom)` can keep the
same expression bytes and still need a new style value. Reusing a text
expression for padding can require a computed length reader. The check also
catches a first `letter-spacing` without typography support, a computed
border width on an unlinked edge and changes to linked keyframe stops.
If the check reports `evaluator.body-unlinked` or `style.value-unlinked`,
ship a new binary or revert the edit.

Coverage excludes animation playback, runtime results of open style
expressions, layout admission, native providers, imported modules,
`app.ibc` execution, origin collection writes, other builds and Android.
Full `plan_decoding` stays `pending`.

## Show the release in the app

On iOS and macOS, a build that bundles `delivery.json` checks for
updates after the first frame and applies a staged release on the next
launch without an app command.

On iOS, the installed host checks the staged plan before opening it.
If the host refuses the plan, it quarantines the release and tries the
last good release on the same launch. If that release is unavailable or
also fails the check, the app opens the embedded build.

The iOS host skips this check for apps that declare an `origin`
collection, use a Rust data crate (`data/Cargo.toml`) to draw a `canvas`
or run the engine off the main thread.

On iOS, a Check Now button can call `deliveryCheck()` with the same
configuration. Read `checkStatus`, `staged` and the running `seq`
through `exactDelivery()`.

Linux also supplies the version and build number. In live mode, a Linux
app can offer an update when `staged` is true and switch to it with
`deliveryActivate()`. That command has no effect on iOS, Android or
macOS. See [Read the app's release](../../modules/BUILTINS.md#read-the-apps-release)
for iOS and Linux examples.
