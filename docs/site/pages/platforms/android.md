# Develop and build for Android

Exact builds an Android app as an APK for 64-bit Arm phones and emulators. There is no `exact dev android` yet: develop the views with `exact dev` on the web or iOS, check them with `exact check android`, then rebuild and reinstall the APK to try them on Android.

## Install the tools

On a Mac or Linux computer, follow [Install Exact](../start.md#install-exact), then install:

- JDK 17 or later. Set `JAVA_HOME` if the build cannot find it.
- The `zip` command on your `PATH`.
- The Android SDK with platform 36 or later, platform-tools for `adb`, build-tools 37.0.0 and NDK 27.1.12297006. Set `ANDROID_HOME` to the SDK directory. Without it, the build looks in `$HOME/Library/Android/sdk` on macOS and `$HOME/Android/Sdk` on Linux.
- A Kotlin compiler. On macOS the build uses the one in Android Studio. Otherwise put `kotlinc` on your `PATH` or set `KOTLINC` to it.
- The Rust target for Android, added from the clone so that it matches the pinned Rust version.

```sh
sdkmanager 'platform-tools' 'platforms;android-36' 'build-tools;37.0.0' 'ndk;27.1.12297006'
rustup target add aarch64-linux-android
```

Run `exact setup --check` to check the SDK platform, build tools, NDK, JDK and `zip`. For a build from the clone, it also checks Cargo and the Android target for the pinned Rust version. If a tool is missing, setup tells you how to install or select it. The build checks Kotlin separately.

An app with an `app.ts` also needs the [TypeScript tools](../start.md#typescript-tools), including `exact-ts-build`.

## Build and install the app

Start an emulator or connect a phone with USB debugging enabled. Run the following commands in the app directory.

```sh
exact check android
exact build android --profile app-drop
adb install -r .exact/build/android/app.apk
```

The APK is in `.exact/build/android/` in the app's directory. Pass `--out` to write it elsewhere. A local test key signs it, so it installs on your own phones and emulators but is not for distribution. An emulator needs a 64-bit Arm system image. Open the app from the launcher, or start it with `adb`, replacing `com.example.myapp` with the [package name](#app-settings) from your build.

```sh
adb shell am start -n com.example.myapp/exact.android.ExactActivity
```

The first build compiles the Android host, which takes a few minutes. After an edit, build and install again: a rebuild reuses the host and takes seconds.

## Diagnose a style refusal

For `animation` and `-exact-exit-animation`, check and build require a complete literal or a [choice between complete strings](../motion.md#play-a-sequence-with-keyframes). For a fixed delay, write `animation="wiggle 5000ms ease-in-out 1200ms infinite"`.

Run `adb logcat -s Exact:W` with a development build. Each refusal below logs one warning naming `launch` or the action, the property and the fix.

- For `background-image`, write a complete gradient such as `background-image="linear-gradient(red, blue)"`. To switch gradients, put a complete literal in each arm of a choice. Interpolating the angle or computing the whole string can leave Android without a gradient to draw.
- For `border-width`, write a number such as `border-width=0.5` or include the unit in the string, as in `border-width="0.5px"`. A nonzero width like `"0.5"` lacks a unit.
- For `z-index`, write an integer such as `z-index=2` or use `z-index="auto"`. A fractional level such as `"0.5"` is invalid.

Check and build flag invalid width and stacking literals, including those in a choice. A computed string can pass both steps and still cause a crash at launch. Android can refuse a binding even on a hidden view, or refuse a value when the view first appears. If a later press produces an unreadable value, Android refuses the press and keeps the previous screen.

## App settings

- Set `host.android.applicationId` to use an existing package name. The default is `app.id` with each hyphen replaced by an underscore. `app.name` is the label under the icon.
- The minimum defaults to Android 10 (API 29). To require Android 11, set `host.android.minSdkVersion` to `30` in `app.json`. Choose an integer from 29 through 36 supported by your NDK. Apps with a game world require API 33. The target stays at API 36.
- Every app can use the network. Other permissions come from the packages the app uses, and `android.permissions` in `app.json` approves them, as [Ask for access](../../../@main/modules/AUTHORING.md#ask-for-access) describes.
- A local build has no app icon or version name. [Export a mobile package](../../../@main/toolchain/guides/store.md) adds both, from `--icon`, `--version` and `--build-number`.

## What Android shows

Exact draws most of an Android app itself, on one canvas: boxes, text, buttons, lists, images and vector graphics. These use Android's own views and services:

- Text fields
- Alerts and action sheets, and the window that holds a sheet or popover
- Pickers that a package opens, such as the photo picker
- Web views and video
- Haptic feedback for gestures and the `haptic` command, predictive back, dynamic color and scroll physics

The canvas draws progress bars and spinners in the accent colour. Checkboxes, switches, radio buttons, selects and date and time inputs do not appear on Android yet, and `exact check android` does not report them. It refuses a slider (`input type="range"`, `input.range`): use buttons that set the value or change it by one step. Which controls Android draws next is decided by measurement on phones.

### Popovers and menus

Android centers a popover in its own window and leaves the page undimmed. A tap outside reaches the control under your finger. For `popover="auto"` and `popover="hint"`, that tap or Back also requests dismissal. Android receives the outside touch as soon as your finger goes down. A button that targets the open popover runs its own command on release.

A `manual` popover stays open on an outside tap or Back. Give it a button with `popovertarget` and `popovertargetaction="hide"`. An explicit `closedby` overrides these defaults. Use `any` for both ways to dismiss, `closerequest` for Back alone or `none` for neither.

Opening an `auto` or `hint` popover does not by itself close an unrelated popover on Android. Accessibility services cannot reach the page behind an open popover.

If a `dialog` has a `popover` attribute, `showModal()` and `command="show-modal"` still open it as a modal dialog. The page dims and receives no touches until the dialog closes.

Give a `role="menu"` popover an `aria-label`. Android exposes the menu as a list with that name, as it does for a native popup menu. A `role="alertdialog"` popover uses a modal native alert. Its default allows Back only.

## Known limits

`exact check android` refuses these, which other platforms accept:

- `input type="file"`: Android has no document picker for it yet.
- A `transition` that animates `rotate`, or that animates `opacity` or `translate` on a box with a `gesture` or beside an entry Android cannot play. Remove `transform-origin` from a box that slides. See [Motion](../motion.md).
- A `rotate` that turns outside the display plane or moves an element with children. On a painted leaf (`view`, `text`, `image` or `button` with no children), use a number of degrees such as `rotate=(distance * 5)` or choose between literal angles with `rotate=(picked ? "90deg" : "0deg")`.
- `-exact-layout-transition` on a container or native control. Android animates layout changes only on painted leaves.
- `copyText` unless clipboard write access is granted in `app.json`.
- An SVG `path` whose `d` changes with state. Bind its fill, stroke or color instead.

An `image` decodes raster files only: name a PNG, or draw the picture with an inline `svg`.

To release on Google Play, follow [Export a mobile package](../../../@main/toolchain/guides/store.md#export-for-play).
