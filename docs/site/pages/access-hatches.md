# Set a native property on iOS

An access hatch gives your Swift code the UIKit view that Exact made for one element. Use it to set a property that Contract has no attribute for, such as turning off spell checking in one text field. Exact still creates the view, places it and fills it.

**Hatches work on iOS only,** in an app that you build from a clone of Exact. macOS and Android accept a hatch and do nothing with it, and the web and Linux draw the element without it.

To draw something of your own, or to reach a native view on a Mac or on Android, write [a module with a view](../../@main/modules/AUTHORING.md#build-a-widget) instead. It has one interface in Contract and a native file for each host.

## Mark the elements

Put `hatch` and a word of your choice on an element. This app marks a message row and a reply field:

```contract
component App:
  state unread = 3
  state reply = ""
  action markRead:
    unread = 0
  action setReply(value: string):
    reply = value
  view:
    main:
      column gap=12 padding=16:
        column hatch="message-row" data-unread=unread padding=12 testId="row":
          text "Quarterly report"
          text `${unread} unread`
        input value=reply input=setReply placeholder="Reply" aria-label="Reply" hatch="reply-field"
        button "Mark as read" press=markRead testId="mark-read"
```

Declare each word in `app.json` with the hosts that handle it. A `data-*` attribute on the same element is the hatch's input, so declare its word too:

```json
{
  "app": { "id": "com.example.mail", "name": "Mail" },
  "data": ["unread"],
  "hatches": { "message-row": ["ios"], "reply-field": ["ios"] }
}
```

This app passes `exact check` on the web, iOS, macOS, Android and Linux. Keep `["ios"]` in each entry: a plain list, such as `"hatches": ["message-row"]`, says that every host handles the word, and the web and Linux then refuse the app.

## Write the Swift

Put your Swift in `modules/apple/`, beside `app.contract`. Save this as `modules/apple/MailHatches.swift`:

```swift
#if canImport(UIKit)
  import UIKit

  final class MailHatches: ExactModule, ExactHatchProvider {
    func updateHatch(_ name: String, view: UIView, data: [String: String]) {
      switch name {
      case "message-row":
        view.layer.borderWidth = data["unread"] == "0" ? 0 : 2
        view.layer.borderColor =
          UIColor.tintColor.resolvedColor(with: view.traitCollection).cgColor
      case "reply-field":
        (view as? UITextField)?.spellCheckingType = .no
      default:
        break
      }
    }

    func endHatch(_ name: String, view: UIView) {
      switch name {
      case "message-row":
        view.layer.borderWidth = 0
        view.layer.borderColor = nil
      case "reply-field":
        (view as? UITextField)?.spellCheckingType = .default
      default:
        break
      }
    }
  }

  let exactModule: ExactModule.Type = MailHatches.self
#endif
```

Exact looks for the constant named `exactModule`. That one class receives every hatch word in the app, so switch on `name`. Each window has its own instance.

## Build it

`exact build ios` and `exact dev ios` cannot add your Swift to an app. The build stops with `build.stamp-refused` as soon as `app.json` declares `hatches` or `data`. Build from the root of the clone instead:

```sh
cargo run --locked -p exact-apple-tool -- build simulator --app ../my-app/app.contract core
```

[Run the app in the Simulator](platforms/ios.md#run-the-app-in-the-simulator) covers the clone and its tools. `exact test` still runs the app's tests, without the Swift.

## When each function runs

| Function | Runs when |
| --- | --- |
| `updateHatch(_:view:data:)` | The element appears, its word or a `data-*` value changes, or light and dark mode switch |
| `frameHatch(_:view:previous:)` | Exact has placed the view. The view already has its new size, and `previous` is `.zero` the first time. |
| `endHatch(_:view:)` | The element leaves the page, its word changes or its window closes |

- All three run on the main thread. `frameHatch` and `endHatch` are optional.
- **Make `updateHatch` safe to run again** with the same values.
- **Undo your changes in `endHatch`.** Exact can keep a search field or an alert's text field and use it again without the hatch.
- **`data` holds strings, without the `data-` prefix.** `data-unread=3` arrives as `["unread": "3"]`.
- **`updateHatch` does not run when only the text or the style changes,** and Exact can then overwrite a property that you set. Pass what you need as a `data-*` value.

Leave the view's frame, transform, delegate and children alone. Exact sets them, and nothing stops your code from fighting it.

## Which view you get

Cast the view with `as?` to the UIKit class, never to a class of Exact's own.

| Element | UIKit class |
| --- | --- |
| `column`, `row` and other boxes | `UIView` |
| `scroll` | `UIScrollView` |
| `text` | `UILabel`, or `UITextView` when the text can be selected |
| `button` | `UIButton` |
| `input` | `UITextField`, or `UISearchTextField` for `type="search"` |
| `textarea` | `UITextView` |
| `image` | `UIImageView` |
| `input type="range"` | `UISlider` |
| `input type="checkbox" switch` | `UISwitch` |
| `select` | `UIButton` |

A box usually has no view of its own on iOS. A hatch gives it one, so avoid putting one on every row of a long list.

## When it does not work

| What you see | Cause |
| --- | --- |
| `lower-hatch-value` | The word is computed. Write it out. |
| `lower-hatch-word` | The element has more than one word. Use one, and pass settings as `data-*`. |
| `bake-undeclared-hatch`, `bake-undeclared-data` | The word is missing from `app.json` |
| `web.static-required`, or `No Linux fallback for hatch` | The word is in a plain list. Name the hosts, as in `["ios"]`. |
| `requires ... to conform to ExactHatchProvider`, when the app runs | Add `ExactHatchProvider` to your class |
| `host.ios.hatches.standalone` | The app is not a standalone UIKit app |
| Nothing changes | The app has no Swift file for the word, or it runs on a host other than iOS |
