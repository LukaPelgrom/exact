# Frame

Frame is a camera that picks colors. Take a picture, tap a color in it and copy
its hex value. Each platform shows the camera through a native view that the app
owns, so Frame is an example of a
[local module](../../@main/modules/AUTHORING.md) with a view, events, commands
and a permission.

The picture stays in memory. Frame does not save it to the photo library or send
it over the network.

## Where it runs

| Platform | Camera view |
| --- | --- |
| iOS | AVFoundation, in Swift |
| Android | Camera2, in Kotlin |
| Linux | GTK and PipeWire, in Rust |

`exact check web` and `exact check macos` refuse the app, because its module has
no implementation for them.

## Run the example

To read the app's first screen without a device, copy `apps/frame` out of the
checkout and open it in a session from the copy:

```sh
exact open /
exact show
exact close
```

The camera view needs a real build.

### iOS

Start an iPhone simulator. With Xcode and an Exact toolchain that includes the
iOS module SDK, run these commands from the copy:

```sh
exact build ios --sdk simulator
xcrun simctl install booted .exact/build/ios/simulator/Frame.app
xcrun simctl launch booted dev.exact.framecamera
```

For a phone, run `exact build ios --profile app-drop --unsigned` to write
`.exact/build/ios/device/Frame.ipa`.

To build the host from source instead, run these commands from the root of the
checkout:

```sh
cargo run -p exact-apple-tool --bin exact-apple-tool -- build simulator core development --app "$PWD/apps/frame/app.contract"
bundle=target/skelios/simulator-frame-core-development/Frame.app
xcrun simctl install booted "$bundle"
xcrun simctl launch booted "$(plutil -extract CFBundleIdentifier raw "$bundle/Info.plist")"
```

The simulator has no camera, so Frame opens a sample scene directly. On a phone,
**Enable camera** asks for access and shows the rear camera.

### Android

To build the host from source, start an arm64 emulator that has a rear camera
and run these commands from the root of the checkout with the Android SDK and
JDK 17 configured:

```sh
android/hybrid/build.sh apps/frame --core --profile host-dev --out target/android/frame.apk
adb -e install -r target/android/frame.apk
adb -e shell am start -n dev.exact.framecamera/exact.android.ExactActivity
```

### Linux

On Linux x86-64 with the development files for GTK 4.14 and GStreamer and the
Exact native module SDK (with the combined clipboard and camera lockfile), run
these commands from the app's directory:

```sh
exact check linux
exact build linux --release --version 0.1.0
```

Run the resulting executable beside its `app.exact` file. See
[developing for Linux](platforms/linux.md) for the tools and where the build
goes.

## Pick a color

1. On a phone, Android or Linux, choose **Try sample** to use the sample scene
   without the camera. The iOS Simulator opens the sample scene directly.
2. Turn on **Grid** and **3 sec**, then press the shutter.
3. Tap the center of the orange sun.
4. Copy the color and paste it into a text field. It is `#FF4F27`.
5. Choose **Retake** to discard the picture.

A countdown stops when you leave the app. If you refuse camera access, the app
offers **Open Settings** and keeps the sample.

## How the module works

`modules/camera/module.contract` declares everything the app and the native code
share:

```contract
module:
  requires media.camera
  present enable() -> string
  view camera-preview:
    prop feed: string
    prop grid: boolean
    event phase(value: string)
    event picked(value: string)
    command shutter(delay: boolean) once
    command retake() once
    command settings() once
```

| Declaration | Use in Frame |
| --- | --- |
| `requires media.camera` | The app must list this grant in `app.json` |
| `present enable()` | Asks for camera access over the app's own screen |
| `prop` | Chooses the camera or the sample, and draws the grid |
| `event` | Reports the camera's phase and the color you tapped |
| `command` | Takes a picture, discards it or opens the system's settings |

`app.contract` draws every button and keeps the chosen color. `app.json` lists
the module beside `@exact/clipboard`, grants `media.camera` and
`clipboard.write`, and gives the reason that iOS shows when it asks for the
camera.
