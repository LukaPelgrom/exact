# Recipe: phone release builds

Run `exact build` in the app directory (`exact help build` lists every flag).
Pass `--json` for the structured result envelope (target, flavor, profile,
`build_mode`, artifact paths, and diagnostics). Progress events print on stderr.

**Check readiness first:**

```sh
exact setup --check
```

`exact setup --check` checks the host triple and readiness for Web, iOS, macOS,
and Android builds.

**Inspect iOS stampability and release requirements without building or downloading hosts:**

```sh
exact build ios --plan --json
exact build ios --release --plan --json
```

**iOS Simulator development build** (stamps onto a prebuilt `ios-sim-host`):

```sh
exact build ios --sdk simulator --json
```

Add `--out <dir>` to choose the output directory, or `--host-pack <dir>` to
supply a local unpacked host pack.

**iOS device development build**

```sh
exact build ios --sdk device --unsigned --json
```

The default SDK is `device`. Use `--unsigned` for an external signer.
On macOS, replace it with `--sign-identity <fingerprint>` and
`--provisioning-profile <path>` to
[sign a copy with your development profile](../../../../modules/AUTHORING.md#sign-a-development-build-for-your-iphone).
The output includes the app, `entitlements.plist` and the full entitlement
template and nested code list in `product.json`.

Override bundle metadata without mutating `app.json` via `--bundle-id`,
`--version`, and `--build-number`.

On Windows, `EXACT_REMOTE_IOS_HOST` affects planning only. Run iOS builds on a Mac with Xcode.

**iOS release builds** cannot stamp prebuilt development hosts: `--release`
requires per-app dead-stripped catalogue linking on macOS with Xcode and produces the privacy manifest and
sidecar symbol archive (`exact symbolicate <fault.json> --symbols <archive.json>`).

**Android builds**

```sh
exact build android --plan --json
exact build android --profile play --release --plan --json
```

Omit `--plan` on the first command to build a local APK with a test key.
Use `--profile` to select the distribution profile (`app-store`, `play`,
`enterprise`, `app-drop`, or `direct`). For a Play release, follow the
[export instructions](../../../../toolchain/guides/store.md#export-for-play).

With [Play App Signing](https://support.google.com/googleplay/android-developer/answer/9842756),
you supply the upload key and Google holds the app signing key for APKs
delivered to users. `exact build` produces local build outputs and uploads
nothing to Play.

**Signed updates**

The Android hybrid builder omits `delivery.json`, so the app cannot receive
signed updates. If the file is present, `exact build android` warns both
with and without `--plan`. Add `--strict` to stop before packaging.

On [supported targets](../../../../toolchain/guides/app.md#opt-a-build-into-signed-updates),
[check and stage the update](../../../../toolchain/guides/app.md#check-one-pair-of-updates)
locally before publishing.
