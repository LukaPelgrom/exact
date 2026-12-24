import UIKit

func linksLiveOptions() -> Bool { CommandLine.arguments.contains("--live") }

final class Snapshot {
  var select = ExactSceneNode()
  var style = ExactSceneTextStyle()
  var insets: ExactSceneFieldInsets?
  var ink: ExactSceneTextColour?
  var size: Float?
  var bound = true
  var value = "p"
  var options: [UInt32] = [2, 3]
  var disabled: Set<UInt32> = [2]
  var values: [UInt32: String] = [2: "l", 3: "p"]
  var portraitTitle = "Portrait"
  func children(_ id: UInt32) -> [UInt32] { options }
  func text(_ id: UInt32) -> String { id == 1 ? value : id == 2 ? "Landscape" : portraitTitle }
  func name(_ id: UInt32) -> String { values[id] ?? "" }
  func font(_ id: UInt32) -> Float? { size }
  func node(_ id: UInt32) -> ExactSceneNode? {
    if id == 1 { return select }
    var option = ExactSceneNode()
    if disabled.contains(id) { option.flags = SceneFlag.disabled }
    return option
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    if table == .text && bound { return ExactSceneText() as? T }
    if table == .label && values[id] != nil { return ExactSceneLabel() as? T }
    if table == .fieldinsets { return insets as? T }
    if table == .textstyle { return style as? T }
    return table == .textcolour ? ink as? T : nil
  }
}

final class SessionView: UIView {
  var views: [UInt32: UIView] = [:]
  var snapshot: Snapshot?
  var choices: [String] = []
  func deliverSelectValue(_ id: UInt32, _ value: String) {
    precondition(id == 1)
    choices.append(value)
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor { .purple }
}

@main @MainActor
struct Probe {
  static func main() {
    let host = SessionView()
    let scene = Snapshot()
    let button = SceneSelect(type: .system)
    host.snapshot = scene
    host.views[1] = button
    host.addSubview(button)
    button.frame = CGRect(x: 0, y: 0, width: 200, height: 50)
    func sync() {
      host.syncSelectFace(1)
      button.layoutIfNeeded()
    }
    scene.style.alignment = SceneKernelTextAlign.right.rawValue + 1
    sync()
    precondition(button.currentTitle == "Portrait")
    precondition(button.configuration?.indicator == .popup, "use UIKit's pop-up indicator")
    precondition(button.configuration?.baseForegroundColor == nil)
    precondition(button.showsMenuAsPrimaryAction && button.changesSelectionAsPrimaryAction)
    let items = button.menu!.children.compactMap { $0 as? UIAction }
    precondition(items.count == 2 && items[0].attributes.contains(.disabled))
    precondition(items[1].state == .on && host.choices.isEmpty)
    button.sendAction(items[0])
    precondition(host.choices.isEmpty, "a disabled option cannot deliver a value")
    button.sendAction(items[1])
    precondition(host.choices == ["p"])
    precondition(button.titleLabel!.frame.minX > button.bounds.midX)
    precondition(button.titleLabel!.textAlignment == .right)
    let initialX = button.titleLabel!.frame.maxX
    var handlerCalls = 0
    var observedDirection: UIUserInterfaceLayoutDirection?
    var observedInsets: NSDirectionalEdgeInsets?
    button.configurationUpdateHandler = { current in
      let face = current.configuration
      precondition(face != nil)
      observedDirection = current.effectiveUserInterfaceLayoutDirection
      observedInsets = face?.contentInsets
      handlerCalls += 1
    }
    button.setNeedsUpdateConfiguration()
    button.layoutIfNeeded()
    handlerCalls = 0
    scene.insets = ExactSceneFieldInsets(node: 1, top: 3, right: 7, bottom: 5, left: 19)
    sync()
    precondition(
      handlerCalls > 0
        && observedInsets == NSDirectionalEdgeInsets(top: 3, leading: 19, bottom: 5, trailing: 7),
      "inset reset must preserve and rerun configurationUpdateHandler")
    precondition(abs(initialX - button.titleLabel!.frame.maxX - 7) <= 1)
    precondition(
      button.configuration?.contentInsets
        == NSDirectionalEdgeInsets(top: 3, leading: 19, bottom: 5, trailing: 7))
    // Accessibility can apply the direction before the face is updated.
    button.semanticContentAttribute = .forceRightToLeft
    scene.select.flags = SceneFlag.layoutRtl
    scene.style.alignment = SceneKernelTextAlign.left.rawValue + 1
    handlerCalls = 0
    sync()
    precondition(
      handlerCalls > 0 && observedDirection == .rightToLeft
        && observedInsets == NSDirectionalEdgeInsets(top: 3, leading: 7, bottom: 5, trailing: 19),
      "direction reset must preserve and rerun configurationUpdateHandler")
    precondition(button.effectiveUserInterfaceLayoutDirection == .rightToLeft)
    precondition(button.titleLabel!.frame.maxX < button.bounds.midX)
    precondition(button.titleLabel!.textAlignment == .left)
    precondition(
      button.configuration?.contentInsets
        == NSDirectionalEdgeInsets(top: 3, leading: 7, bottom: 5, trailing: 19))
    // Flip direction with equal horizontal insets so only faceDirection triggers the reset.
    let symmetric = NSDirectionalEdgeInsets(top: 3, leading: 11, bottom: 5, trailing: 11)
    scene.insets = ExactSceneFieldInsets(node: 1, top: 3, right: 11, bottom: 5, left: 11)
    scene.style.alignment = 0
    sync()
    precondition(button.configuration?.contentInsets == symmetric)
    precondition(button.titleLabel!.frame.minX > button.bounds.midX)
    scene.select.flags = 0
    handlerCalls = 0
    observedDirection = nil
    observedInsets = nil
    sync()
    precondition(
      handlerCalls > 0 && observedDirection == .leftToRight && observedInsets == symmetric,
      "direction-only reset must preserve and rerun configurationUpdateHandler")
    precondition(button.effectiveUserInterfaceLayoutDirection == .leftToRight)
    precondition(button.titleLabel!.frame.maxX < button.bounds.midX)
    precondition(button.configuration?.contentInsets == symmetric)
    scene.insets = nil
    scene.select.flags = SceneFlag.disabled
    scene.style.alignment = SceneKernelTextAlign.center.rawValue + 1
    scene.size = 23
    scene.ink = ExactSceneTextColour()
    sync()
    precondition(button.configuration?.contentInsets == .zero)
    precondition(!button.isEnabled && button.contentHorizontalAlignment == .center)
    precondition(button.titleLabel!.textAlignment == .center)
    precondition(button.configuration?.baseForegroundColor == .purple)
    precondition(button.titleLabel!.font.pointSize == 23)
    scene.value = "other"
    sync()
    precondition(button.currentTitle?.isEmpty != false && !button.changesSelectionAsPrimaryAction)
    scene.options = [2]
    scene.value = "l"
    sync()
    precondition(button.currentTitle == "Landscape")
    precondition((button.menu?.children.first as? UIAction)?.attributes.contains(.disabled) == true)
    scene.options = []
    sync()
    precondition(button.currentTitle?.isEmpty != false, "hide the unmatched value")
    scene.value = ""
    sync()
    precondition(button.menu == nil && !button.showsMenuAsPrimaryAction)
    precondition(!button.changesSelectionAsPrimaryAction)
    scene.select.flags = 0
    scene.style.alignment = 0
    scene.select.generation += 1
    scene.value = "p"
    scene.options = [3]
    scene.size = nil
    scene.ink = nil
    sync()
    precondition(button.isEnabled && button.currentTitle == "Portrait")
    precondition(button.contentHorizontalAlignment == .leading)
    precondition(button.configuration?.baseForegroundColor == nil)
    button.traitOverrides.preferredContentSizeCategory = .accessibilityExtraLarge
    button.bounds.size.width = 65
    sync()
    let expected = UIFont.preferredFont(forTextStyle: .body, compatibleWith: button.traitCollection)
    precondition(button.titleLabel!.font.pointSize == expected.pointSize)
    scene.size = 42
    sync()
    precondition(button.titleLabel!.font.pointSize == 42)
    precondition(button.titleLabel!.frame.maxX <= button.bounds.maxX)
    precondition(button.configuration?.titleLineBreakMode == .byTruncatingTail)
    button.sendAction(items[1])
    precondition(host.choices == ["p"], "ignore callbacks from the replaced menu")
    let retained = button.menu!.children.first as! UIAction
    precondition(button.configurationUpdateHandler != nil)
    host.resetRecycledSelect(button)
    button.sendAction(retained)
    precondition(button.menu == nil && !button.changesSelectionAsPrimaryAction)
    precondition(
      button.configuration == nil && button.configurationUpdateHandler == nil
        && button.currentTitle == nil)
    precondition(host.choices == ["p"])

    scene.value = ""
    scene.options = [2, 3]
    scene.disabled = []
    scene.values[3] = ""
    sync()
    let empty = button.menu!.children[1] as! UIAction
    precondition(button.currentTitle == "Portrait" && empty.state == .on)
    button.sendAction(empty)
    precondition(host.choices == ["p", ""])
    scene.values[3] = nil
    sync()
    precondition(button.currentTitle?.isEmpty != false, "no match for the empty value")
    scene.bound = false
    sync()
    precondition(button.currentTitle == "Landscape")
    scene.disabled = [2]
    sync()
    precondition(button.currentTitle == "Portrait", "skip the disabled first option")
    button.sendAction(button.menu!.children[1] as! UIAction)
    precondition(host.choices == ["p", "", "Portrait"])
    scene.disabled = [2, 3]
    sync()
    precondition(button.currentTitle?.isEmpty != false, "all options are disabled")
    scene.bound = true
    scene.disabled = []
    scene.values[3] = ""
    scene.portraitTitle = ""
    sync()
    precondition(button.menu?.children.count == 2)
    button.sendAction(button.menu!.children[1] as! UIAction)
    precondition(host.choices == ["p", "", "Portrait", ""])

    scene.value = "p"
    scene.options = [2]
    sync()
    precondition(button.currentTitle?.isEmpty != false)
    scene.portraitTitle = "Portrait"
    scene.values[3] = "p"
    scene.options = [2, 3, 4]
    scene.values[4] = "square"
    sync()
    precondition(button.currentTitle == "Portrait")
    let open = button.menu!.children.compactMap { $0 as? UIAction }
    scene.options = [4, 2]
    sync()
    precondition(button.currentTitle?.isEmpty != false)
    let count = host.choices.count
    button.sendAction(open[1])
    precondition(host.choices.count == count, "the option was removed")
    scene.disabled.insert(4)
    sync()
    button.sendAction(open[2])
    precondition(host.choices.count == count, "the option is now disabled")
    scene.disabled.remove(4)
    sync()
    button.sendAction(open[2])
    if linksLiveOptions() {
      precondition(host.choices.last == "square", "the option moved to the first position")
    } else {
      precondition(host.choices.count == count, "a fixed menu ignores replaced actions")
    }
    button.sendAction(button.menu!.children[1] as! UIAction)
    precondition(host.choices.last == "l")
    scene.options = [2, 3]

    let decomposed = "\u{304b}\u{3099}"
    scene.portraitTitle = "Portrait"
    scene.values = [2: "\u{304c}", 3: decomposed]
    scene.value = decomposed
    sync()
    let selected = button.menu!.children[1] as! UIAction
    precondition(button.currentTitle == "Portrait" && selected.state == .on)
    button.sendAction(selected)
    precondition(host.choices.last!.utf8.elementsEqual(decomposed.utf8))
  }
}
