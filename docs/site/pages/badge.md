# Badge

Badge crops an illustration into a round avatar. A button opens a native editor
over the app, and the editor returns the crop to Contract. On iOS that editor is
a third-party SDK, [TOCropViewController](https://github.com/TimOliver/TOCropViewController),
so Badge is an example of wrapping an existing library in a
[local module](../../@main/modules/AUTHORING.md).

The app uses no network and no photo library. It keeps only the latest crop, in
memory.

## Where it runs

| Platform | Editor |
| --- | --- |
| iOS | TOCropViewController 3.3.0, which you build once |
| Linux | A GTK dialog in the module, with no other library |

`exact check` refuses the app for the web, macOS and Android, because its module
has no implementation for them.

## Run it on Linux

Copy `apps/badge` out of the checkout. From the copy, on Linux x86-64 with the
[Linux tools](platforms/linux.md#install-the-tools), run:

```sh
exact dev linux
```

## Run it on iOS

The checkout does not contain the crop library. On a Mac with Apple silicon and
Xcode, follow
[Badge's build steps](https://github.com/expo/exact/blob/main/apps/badge/README.md#build-the-ios-dependency)
to download, verify and build it into a temporary copy of the app. The steps end
with the app running in the simulator.

A build without the library stops with a missing `TOCropViewController` import.

## Crop the badge

1. Choose **Crop badge**, then **Cancel**. The square original stays.
2. Open the editor again, zoom in and move the image.
3. Choose **Done**. The preview is round and shows the crop's size.
4. Choose **Edit again**, then **Cancel**. The last crop stays.
5. Choose **Reset** to return to the original.

On Linux, zoom with the slider, the wheel or a pinch. Drag the image, or focus it
and use the arrow keys. **Rotate** turns it clockwise, and Escape cancels.

## How the module works

`modules/cropper/module.contract` declares one call and one view:

```contract
type Crop = {
  token: string,
  size: string,
}

module:
  present edit() -> Crop
  view badge-preview:
    prop token: string
```

`present` marks a call that shows its own screen over the app and answers when
the person is done. In `app.contract`, a mutation waits for that answer (styling
and the **Reset** action omitted for brevity):

```contract
use { badge-preview, edit, Crop } from "local/cropper"

component App:
  state token = ""
  state size = "Original"
  state cancelled = false
  mutation result as shape Crop then finish

  action crop:
    send result = edit()
  action finish:
    match result:
      some(value):
        cancelled = value.token == ""
        if value.token != "":
          token = value.token
          size = value.size
      none:
        cancelled = true

  view:
    column:
      badge-preview(token=token, width="100%", min-height=0, flex=1, aria-label="Badge preview")
      text(cancelled ? "Cancelled. Your badge is unchanged." : size)
      button(press=crop):
        text(token == "" ? "Crop badge" : "Edit again")
```

The native code keeps the image and gives Contract only a `token` that names the
crop. `badge-preview` turns the token back into a picture. A cancelled editor
returns an empty token, which leaves the last crop in place. Tokens last for one
session, so a relaunch starts with the original.
