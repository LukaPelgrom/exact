extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let bar = NSApp.mainMenu,
      let windows = windowRegistryStorage as? MacWindowRegistry
    else { fatalError("missing app") }
    func titles(_ menu: NSMenu) -> [String] { menu.items.map(\.title) }
    func until(_ label: String, _ ready: () -> Bool) {
      let limit = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > limit {
          fatalError("waiting for \(label): \(bar.items.compactMap(\.submenu).map(titles))")
        }
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    func find(_ name: String, in view: SessionView) -> UInt32? {
      view.testIds.first { $0.value == name }?.key
    }
    func marked(_ view: SessionView) -> String? {
      find("marked", in: view).flatMap { view.snapshot?.text($0) }
    }
    let standard = bar.items
    let app = standard[0].submenu!
    let edit = standard[1].submenu!
    let native = [app, edit].map(\.items)
    // AppKit chooses the language of its own panels and menu additions from the same bundle.
    precondition(Bundle.main.preferredLocalizations == ["ja"])
    let name = "Local Menus"
    guard edit.title == "編集", NSApp.windowsMenu?.title == "ウインドウ",
      titles(app) == ["サービス", "", name + "を非表示", "ほかを非表示", "すべてを表示", "", name + "を終了"],
      titles(edit).starts(with: [
        "取り消す", "やり直す", "", "カット", "コピー", "ペースト", "ペーストしてスタイルを合わせる", "すべてを選択",
      ]), titles(NSApp.windowsMenu!).starts(with: ["閉じる", "しまう"])
    else { fatalError("wrong standard titles \(bar.items.compactMap(\.submenu).map(titles))") }

    // Two windows of one app share the localized menus. Each one owns its command while it is key.
    until("first window") { find("open", in: host) != nil }
    precondition(host.performAccessiblePress(find("open", in: host)!))
    until("second window") {
      windows.findWindow(sessionId: 2, targetId: nil)?.sessionView.flatMap { marked($0) } != nil
    }
    let second = windows.findWindow(sessionId: 2, targetId: nil)!
    let other = second.sessionView!
    let copy = edit.items.first { $0.action == #selector(NSText.copy(_:)) }!
    func check(_ key: NSWindow, _ view: SessionView, presses: String) {
      let menus = bar.items.compactMap(\.submenu)
      // An authored menu with the translated title of a standard one keeps its own commands.
      guard menus.map(\.title) == ["", "ファイル", "編集", "編集", "ウインドウ"], menus[2] === edit,
        titles(menus[3]) == ["記録"], titles(app).contains("設定…")
      else { fatalError("wrong menus \(menus.map(titles))") }
      let authored = edit.items.filter { $0.title == "既読にする" }
      guard authored.count == 1, let item = authored.first else {
        fatalError("\(authored.count) copies of the command in \(titles(edit))")
      }
      precondition(
        key.makeFirstResponder(view) && item.keyEquivalent == "c" && copy.keyEquivalent.isEmpty)
      precondition(NSApp.sendAction(item.action!, to: item.target, from: item))
      until("command in the key window") { marked(view) == presses }
      let area = (view.views[find("draft", in: view)!] as! SceneTextAreaScroll).textArea
      precondition(key.makeFirstResponder(area))
      guard item.keyEquivalent.isEmpty, copy.keyEquivalent == "c", copy.target == nil else {
        fatalError("the focused editor lost ⌘C")
      }
      key.resignKey()
    }
    window.becomeKey()
    check(window, host, presses: "1")
    second.becomeKey()
    check(second, other, presses: "1")
    window.becomeKey()
    check(window, host, presses: "2")
    precondition(marked(other) == "1" && bar.items.elementsEqual(standard, by: ===))
    precondition(zip([app, edit], native).allSatisfy { $0.items.elementsEqual($1, by: ===) })
  }
}
