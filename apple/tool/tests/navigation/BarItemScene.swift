import Foundation
import UIKit

enum SceneTable: UInt32 {
  case chrome = 1
  case chromeitem = 2
  case node = 6
  case covered = 3
  case paint = 4
  case textcolour = 5
  case shortcut = 7
}

struct ExactSceneTextColour {
  var light: UInt32
  var dark: UInt32
}

struct ExactSceneTextStyle { var weight: UInt32 }

func sceneButtonFace(_ scene: Snapshot, _ id: UInt32) -> ButtonFaceOverride? {
  scene.faceReads += 1
  return scene.faces[id]
}

struct ExactScenePaint {
  var background_light: UInt32 = 0x0000_ffff
  var background_dark: UInt32 = 0xff00_00ff
  var top_left_x: Float = 18
  var top_left_y: Float = 18
  var top_right_x: Float = 18
  var top_right_y: Float = 18
  var bottom_right_x: Float = 18
  var bottom_right_y: Float = 18
  var bottom_left_x: Float = 18
  var bottom_left_y: Float = 18
}

struct ExactSceneEntry {
  var visit: UInt64
  var node: UInt32
  var outlet: UInt32
  var column: UInt32
}

struct ExactSceneChrome {
  var node: UInt32
  var bar: UInt32
  var mode: UInt32
  var title_mode: UInt32
  var scroll: UInt32
  var header: UInt32
  var back: UInt32 = 0
  var title_weight: UInt32 = 0
  var subtitle: UInt32 = 0
}

struct ExactSceneRemoval { let table: UInt32, key: UInt64 }

struct ExactSceneChromeItem {
  var node: UInt32
  var route: UInt32
  var header: UInt32
  var ordinal: UInt32
  var flags: UInt32
}

struct ExactSceneCovered {
  var node: UInt32
  var whole: UInt32
}

enum SceneRole { case none, group }
enum SceneKind: UInt32 { case button, field, box, image, text }

enum SceneFlag {
  static let authoredInert: UInt32 = 1 << 9
  static let pressable: UInt32 = 1
}

struct ExactSceneNode {
  var kind = SceneKind.button.rawValue
  var node: UInt32
  var generation: UInt32
  var flags: UInt32 = 0
  var width: Float = 0
  var height: Float = 0
}

@MainActor func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? {
  nil
}

final class FakeSideStore {
  var texts: [UInt64: String] = [:]
  var lastData: NSData?
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = read(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer?,
  _ table: UInt32,
  _ key: UInt64,
  _ len: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  guard let raw else {
    len.pointee = 0
    return nil
  }
  let store = Unmanaged<FakeSideStore>.fromOpaque(raw).takeUnretainedValue()
  let composite = (UInt64(table) << 32) | key
  let s = store.texts[composite] ?? ""
  let bytes = Array(s.utf8)
  len.pointee = bytes.count
  guard !bytes.isEmpty else { return nil }
  let data = NSData(bytes: bytes, length: bytes.count)
  store.lastData = data
  return data.bytes.assumingMemoryBound(to: UInt8.self)
}

final class Snapshot {
  func name(_ id: UInt32) -> String { id == 23 ? "Restore" : id == 22 ? "Edit" : "" }
  var subtitles: [UInt32: String] = [:]
  func text(_ id: UInt32) -> String { subtitles[id] ?? "" }
  let store = FakeSideStore()
  var raw: UnsafeMutableRawPointer? { Unmanaged.passUnretained(store).toOpaque() }
  var groups: Set<UInt32> = []
  func role(_ id: UInt32) -> SceneRole { groups.contains(id) ? .group : .none }
  var kids: [UInt32: [UInt32]] = [:]
  var chromes: [UInt32: ExactSceneChrome] = [:]
  var chromeItems: [UInt32: ExactSceneChromeItem] = [:]
  var kinds: [UInt32: SceneKind] = [:]
  var colours: [UInt32: ExactSceneTextColour] = [:]
  var faceReads = 0
  var faces: [UInt32: ButtonFaceOverride] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  var covered: [UInt32: ExactSceneCovered] = [:]
  var entries: [ExactSceneEntry] = []
  var mounting: [UInt32] = []
  var all: [UInt32] {
    mounting + Array(chromes.keys) + Array(covered.keys)
      + chromeItems.keys.filter { !mounting.contains($0) }
  }
  var blockedTargets: Set<UInt32> = []
  var inertNodes: Set<UInt32> = []
  var authoredInertNodes: Set<UInt32> = []
  var generations: [UInt32: UInt32] = [:]

  func place(_ id: UInt32) -> Int? { all.firstIndex(of: id) }
  func children(_ id: UInt32) -> [UInt32] { kids[id] ?? [] }
  func inert(_ id: UInt32) -> Bool { inertNodes.contains(id) }
  func node(_ id: UInt32) -> ExactSceneNode? {
    ExactSceneNode(
      kind: (kinds[id] ?? .button).rawValue, node: id, generation: generations[id] ?? 7,
      flags: authoredInertNodes.contains(id) ? SceneFlag.authoredInert : SceneFlag.pressable)
  }
  func parent(_ id: UInt32) -> Int64 {
    kids.first { $0.value.contains(id) }.map { Int64($0.key) } ?? -1
  }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    node(id)?.generation == generation && !blockedTargets.contains(id)
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .chrome: return chromes[id] as? T
    case .chromeitem: return chromeItems[id] as? T
    case .node: return node(id) as? T
    case .covered: return covered[id] as? T
    case .textcolour: return colours[id] as? T
    case .paint: return paints[id] as? T
    case .shortcut: return nil
    }
  }
}

func shortcutBarItem(_ scene: Snapshot, _ id: UInt32) -> Bool {
  scene.row(id, .chromeitem) as ExactSceneChromeItem? != nil
}

@MainActor func shortcutEditor(_ host: SessionView) -> UITextInput? { host.editor }

final class AppDelegate: UIResponder, UIApplicationDelegate {}

class ScreenController: UIViewController {
  var soleSession: SessionView?
}

final class FakeModals {
  var navigation: [UInt32: UINavigationController] = [:]
}

@MainActor
func arrangementOwnsBar(_ host: SessionView, _ controller: UIViewController) -> Bool {
  host.arrangementOwner === controller
}

final class SessionView: UIView {
  weak var arrangementOwner: UIViewController?
  let editor = UITextField()
  var snapshot: Snapshot?
  var mountedRoots: [UInt32] = []
  func mount(
    _ id: UInt32, ordering: Bool, tail: Bool, framing: Bool,
    lastView: inout [ObjectIdentifier: UIView], lastLayer: inout [ObjectIdentifier: CALayer]
  ) -> Bool { false }
  var viewportOutlet: UInt32? = 1
  var navigation: [UInt32: UINavigationController] = [:]
  var controllers: [UInt64: UIViewController] = [:]
  var views: [UInt32: UIView] = [:]
  let modals = FakeModals()
  var entriesByOutlet: [UInt32: [ExactSceneEntry]] = [:]
  var entryByNode: [UInt32: ExactSceneEntry] = [:]
  var pressed: [(UInt32, UInt32)] = []
  var glassItems = Set<UInt32>()
  var projectedSubtitles: [String?] = []
  var projectedButton: String?
  var projectedTint: UIColor?
  var projectedBadge = false
  var modal: ExactSceneEntry?
  weak var projectedModal: UIViewController?

  func packedColour(_ light: UInt32, _ dark: UInt32) -> UIColor {
    light == 0x0000_ffff ? .blue : .red
  }
  func symbolImage(_ key: String, points: CGFloat) -> UIImage? {
    key.isEmpty ? nil : UIImage(systemName: key)
  }
  func entryGroups() -> [UInt32: [ExactSceneEntry]] { entriesByOutlet }
  func modalEntryGroups() -> [(
    group: UInt32, outlet: UInt32, presentation: Int, entries: [ExactSceneEntry]
  )] { modal.map { [(9, 1, 0, [$0])] } ?? [] }
  func splitColumnNav(_ outlet: UInt32, _ col: UInt32) -> UINavigationController? { nil }
  func allowZeroScrollSeed() -> Bool { false }
  func worked(_ name: String, _ id: UInt32) {}
  func dispatchPress(_ node: UInt32, generation: UInt32, snapshot: Snapshot) {
    pressed.append((node, generation))
  }
}

@MainActor func barHasGlass(_ host: SessionView, _ id: UInt32) -> Bool {
  host.glassItems.contains(id)
}

@MainActor func layoutSearchPanes(_ host: SessionView) {}
@MainActor func searchSidebar(_ host: SessionView, _ outlet: UInt32, _ frame: CGRect) -> CGRect {
  frame
}
@MainActor func tabBarOwnsOutletHook(_ host: SessionView, _ outlet: UInt32) -> Bool { false }
@MainActor func layoutTabBarHostHook(_ host: SessionView) {}
@MainActor func restoreExitOrderHook(_ host: SessionView) {}
@MainActor func columnContainer(_ nav: UINavigationController) -> UIViewController { nav }

extension SessionView {
  func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
  func mountOrder(_ ids: [UInt32]) -> [UInt32] { ids }
  func layoutSplitColumns(_ outlet: UInt32) {}
  func splitColumnCount(_ outlet: UInt32) -> Int { 1 }
  func splitColumnNavs() -> [UINavigationController] { [] }
  func splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? { nil }
}

@main
@MainActor
struct ChromeBarItemsMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let session = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let snap = Snapshot()
    session.snapshot = snap

    let rootVC = UIViewController()
    let detailVC = UIViewController()
    let nav = UINavigationController(rootViewController: rootVC)
    nav.setViewControllers([rootVC, detailVC], animated: false)
    session.navigation[1] = nav
    session.controllers[1] = rootVC
    session.controllers[2] = detailVC
    session.entriesByOutlet[1] = [
      ExactSceneEntry(visit: 1, node: 10, outlet: 1, column: 0),
      ExactSceneEntry(visit: 2, node: 20, outlet: 1, column: 0),
    ]

    snap.entries = session.entriesByOutlet[1]!

    // Detail route (node 20) has header (node 21) -> [leading 22, trailing 23 ("Restore"), trailing 24 (gear)]
    let headerView = UIView()
    session.views[21] = headerView
    let child = UIView()
    session.setContainerElements(headerView, [child], forAutomation: false)
    func automationChildren() -> [Any] {
      fatalError("a build without test identifiers traversed automation children")
    }
    session.setAutomationElements(headerView, automationChildren())
    check(
      (headerView.accessibilityElements?.first as? UIView) === child,
      "VoiceOver must keep its child")
    check(
      session.identifiedContainer(21, forAutomation: true, children: automationChildren) == nil,
      "a build without test identifiers must omit automation markers")
    snap.kids[21] = [22, 23, 24]
    snap.chromes[20] = ExactSceneChrome(
      node: 20, bar: 0, mode: 0, title_mode: 0, scroll: 0, header: 21)
    snap.covered[21] = ExactSceneCovered(node: 21, whole: 1)
    snap.store.texts[(UInt64(SceneTable.chrome.rawValue) << 32) | 20] = "Detail"
    snap.chromeItems[22] = ExactSceneChromeItem(
      node: 22, route: 20, header: 21, ordinal: 0, flags: 0)
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 22] = "4:Edit0:4:Edit"
    snap.chromeItems[23] = ExactSceneChromeItem(
      node: 23, route: 20, header: 21, ordinal: 0, flags: 1)
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 23] = "7:Restore0:0:"
    snap.chromeItems[24] = ExactSceneChromeItem(
      node: 24, route: 20, header: 21, ordinal: 1, flags: 1)
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 24] =
      "0:9:gearshape8:Settings"

    snap.colours[24] = ExactSceneTextColour(light: 0xff00_00ff, dark: 0x0000_ffff)
    snap.faces[24] = ButtonFaceOverride(style: borderedProminentStyle)
    session.applyNavigationChrome(changed: true, coverage: [21])
    check(headerView.isHidden, "authored header view must be hidden when covered by native bar")
    check(detailVC.title == "Detail", "native title must match header heading")

    // Leading item supplements Back button.
    check(
      detailVC.navigationItem.leftItemsSupplementBackButton,
      "leading items must supplement Back button")
    let leftItems = detailVC.navigationItem.leftBarButtonItems ?? []
    check(
      leftItems.count == 1 && leftItems[0].title == "Edit",
      "expected 1 leading item 'Edit', got \(leftItems.count)")

    checkTitles(session, nav.navigationBar, detailVC.navigationItem)

    let screen = ScreenController()
    screen.soleSession = session
    let shortcut = (UInt64(SceneTable.shortcut.rawValue) << 32) | 23
    snap.store.texts[shortcut] = "Meta+Shift+S Control+Enter Cmd+Shift+s Meta++ Bad+S"
    let edit = (UInt64(SceneTable.shortcut.rawValue) << 32) | 22
    snap.store.texts[edit] = "Meta+Shift+S"
    snap.mounting = [23, 22]
    let commands = screen.keyCommands ?? []
    let matches = commands.filter { $0.input == "s" }
    guard let restore = matches.first else {
      check(false, "missing header key command")
      return
    }
    check(matches.count == 1, "duplicate shortcut")
    check(
      restore.modifierFlags == [.command, .shift] && restore.title == "Restore", "header chord")
    check(commands.contains { $0.input == "+" && $0.modifierFlags == .command }, "plus shortcut")
    check(commands.contains { $0.input == "\r" && $0.modifierFlags == .control }, "second chord")
    session.editor.setMarkedText("draft", selectedRange: NSRange(location: 5, length: 0))
    check(session.editor.markedTextRange != nil, "missing composition")
    _ = screen.perform(restore.action, with: restore)
    check(
      session.editor.markedTextRange == nil && session.editor.text == "draft", "marked shortcut")
    check(session.pressed.count == 1 && session.pressed.first?.0 == 23, "shortcut press")
    session.pressed.removeAll()
    snap.mounting.reverse()
    screen.validate(restore)
    check(restore.title == "Edit", "shortcut kept its old title after a reorder")
    _ = screen.perform(restore.action, with: restore)
    check(session.pressed.map { $0.0 } == [22], "shortcut ignored the new button order")
    session.pressed.removeAll()
    snap.mounting = []
    snap.store.texts[edit] = nil
    snap.blockedTargets.insert(23)
    check(screen.keyCommands?.contains { $0.input == "s" } != true, "disabled shortcut")
    _ = screen.perform(restore.action, with: restore)
    snap.blockedTargets.remove(23)
    snap.generations[23] = 8
    _ = screen.perform(restore.action, with: restore)
    snap.generations[23] = nil
    snap.store.texts[shortcut] = nil
    _ = screen.perform(restore.action, with: restore)
    check(session.pressed.isEmpty, "disabled, rebound or removed shortcut fired")

    let sheet = UIViewController()
    session.controllers[3] = sheet
    session.modals.navigation[9] = UINavigationController(rootViewController: sheet)
    session.modal = ExactSceneEntry(visit: 3, node: 30, outlet: 1, column: 0)
    snap.entries.append(session.modal!)
    session.applyModalChrome()
    check(session.projectedModal === sheet, "module missed a modal route")
    snap.entries.removeLast()
    session.modal = nil
    session.modals.navigation[9] = nil
    session.controllers[3] = nil

    // Trailing items preserve left-to-right visual order via UIKit rightBarButtonItems reversal:
    // index 0 is rightmost (Settings gear), index 1 is to its left (Restore).
    let rightItems = detailVC.navigationItem.rightBarButtonItems ?? []
    check(rightItems.count == 2, "expected 2 rightBarButtonItems, got \(rightItems.count)")
    check(
      rightItems[0].accessibilityLabel == "Settings",
      "rightmost item must be Settings, got \(String(describing: rightItems[0].accessibilityLabel))"
    )
    check(rightItems[0].image != nil, "SF Symbol trailing button must carry UIImage")
    check(rightItems[0].title == "Settings", "overflow lost the symbol button's name")
    check(
      rightItems[1].title == "Restore",
      "second-from-right item must be Restore, got \(String(describing: rightItems[1].title))")

    let light = UITraitCollection(userInterfaceStyle: .light)
    let dark = UITraitCollection(userInterfaceStyle: .dark)
    let gear = rightItems[0]
    check(
      gear.tintColor?.resolvedColor(with: light) == UIColor.red
        && gear.tintColor?.resolvedColor(with: dark) == UIColor.blue,
      "symbol item lost its authored foreground")
    check(rightItems[1].tintColor == nil, "unstyled item must inherit UIKit tint")
    if #available(iOS 26, *) {
      check(gear.style == .prominent && rightItems[1].style == .plain, "missing bar prominence")
    }

    // Re-applying with unchanged spec keeps exact UIBarButtonItem instances (P1).
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      detailVC.navigationItem.rightBarButtonItems?[1] === rightItems[1],
      "unchanged ChromeItem must reuse UIBarButtonItem instance"
    )

    snap.colours[24] = ExactSceneTextColour(light: 0x0000_ffff, dark: 0xff00_00ff)
    snap.chromes[20]?.subtitle = 31
    snap.subtitles[31] = "Tint"
    session.applyNavigationChrome(changed: true, coverage: [], touched: [24, 31])
    check(
      detailVC.navigationItem.rightBarButtonItems?[0] === gear
        && gear.tintColor?.resolvedColor(with: light) == UIColor.blue,
      "foreground change missed or replaced the symbol item")
    check(session.projectedTint == .blue, "module saw the previous tint")
    snap.colours[24] = nil
    session.applyNavigationChrome(changed: false, coverage: [], touched: [24])
    check(gear.tintColor == nil, "removed foreground must restore UIKit tint")

    // Test identifier updates propagate live onto projected UIBarButtonItems after apply.
    session.updateChromeBarItemTestIdentifier(23, "restore-btn")
    check(
      rightItems[1].accessibilityIdentifier == "restore-btn",
      "updateChromeBarItemTestIdentifier must update projected UIBarButtonItem"
    )

    // Triggering the UIAction on Restore dispatches press on node 23 (gen 7).
    rightItems[1].primaryAction?.performWithSender(nil, target: nil)
    check(
      session.pressed.count == 1 && session.pressed[0].0 == 23 && session.pressed[0].1 == 7,
      "tapping Restore UIBarButtonItem must dispatch press on node 23; got \(session.pressed)"
    )

    // Ineligible (e.g. inert) target is refused before dispatchPress.
    snap.blockedTargets.insert(23)
    rightItems[1].primaryAction?.performWithSender(nil, target: nil)
    check(
      session.pressed.count == 1,
      "ineligible target must NOT dispatch press"
    )

    let pendingSettings = gear.primaryAction
    // Scoped itemRoutes update updates only the affected route's buttons without changed=true.
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 23] = "9:Restoring0:0:"
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    check(
      detailVC.navigationItem.rightBarButtonItems?[1].title == "Restoring",
      "scoped itemRoutes update must update Restore title to Restoring"
    )

    pendingSettings?.performWithSender(nil, target: nil)
    check(
      detailVC.navigationItem.rightBarButtonItem === gear && gear.image != nil
        && session.pressed.count == 2 && session.pressed.last?.0 == 24,
      "sibling edit interrupted the Settings action")
    session.pressed.removeLast()
    if #available(iOS 26, *) {
      check(gear.style == .prominent, "sibling edit removed bar prominence")
      snap.faces[24] = nil
      session.applyNavigationChrome(changed: false, coverage: [], touched: [24])
      check(
        gear.style == .plain && gear.primaryAction === pendingSettings
          && detailVC.navigationItem.rightBarButtonItem === gear,
        "removing prominence must restore the same button to plain")
    }

    // An outstanding action cannot acquire a new target when the same face is rebound.
    snap.blockedTargets.remove(23)
    let old = detailVC.navigationItem.rightBarButtonItems![1]
    snap.generations[23] = 8
    session.applyNavigationChrome(changed: true, coverage: [])
    old.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.count == 1, "old bar action reached the replacement node")
    let fresh = detailVC.navigationItem.rightBarButtonItems![1]
    fresh.primaryAction?.performWithSender(nil, target: nil)
    check(
      session.pressed.count == 2 && session.pressed.last?.0 == 23 && session.pressed.last?.1 == 8,
      "replacement bar action did not reach its own generation")

    // A covered header has no layout frames. Its filled box still supplies the
    // face of the native item, including the time before the image arrives.
    snap.kids[22] = [25]
    snap.kids[25] = [26]
    snap.kinds = [25: .box, 26: .image]
    snap.paints[25] = ExactScenePaint()
    let picture = UIImageView()
    picture.contentMode = .scaleAspectFill
    session.views[26] = picture
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 22] = "0:0:7:Profile"
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    let profile = detailVC.navigationItem.leftBarButtonItem!
    let placeholder = profile.image
    if #available(iOS 26, *) {
      check(profile.hidesSharedBackground, "plain badge gained a glass background")
      session.glassItems.insert(22)
      refreshChromeBadges(session, [22], [])
      check(
        !profile.sharesBackground && !profile.hidesSharedBackground, "badge needs its own glass")
      check(profile.image === placeholder, "changing glass should reuse the badge image")
      let neighbour = detailVC.navigationItem.rightBarButtonItem!
      check(
        neighbour.sharesBackground && !neighbour.hidesSharedBackground,
        "the next item lost its group")
    }
    check(
      placeholder?.size == CGSize(width: 36, height: 36) && (profile.title ?? "").isEmpty,
      "a loading badge became a text button")
    check(
      profile.accessibilityLabel == "Profile" && placeholder?.renderingMode == .alwaysOriginal,
      "the projected badge lost its label or colours")
    let sibling = detailVC.navigationItem.rightBarButtonItem
    let source = UIGraphicsImageRenderer(size: CGSize(width: 72, height: 36)).image { ctx in
      UIColor.red.setFill()
      ctx.fill(CGRect(x: 0, y: 0, width: 72, height: 36))
      UIColor.green.setFill()
      ctx.fill(CGRect(x: 18, y: 0, width: 36, height: 36))
    }
    picture.image = source
    refreshChromeImage(session, 26, 6)
    check(profile.image === placeholder, "stale image generation reached a badge")
    refreshChromeImage(session, 26, 7)
    let photo = profile.image
    check(
      photo != nil && photo !== placeholder && detailVC.navigationItem.leftBarButtonItem === profile
        && detailVC.navigationItem.rightBarButtonItem === sibling,
      "a late photo missed or replaced its items")
    func pixel(_ image: UIImage?, _ x: Int, _ y: Int) -> [UInt8] {
      var bytes = [UInt8](repeating: 0, count: 4)
      guard let bitmap = image?.cgImage else { return bytes }
      bytes.withUnsafeMutableBytes { ptr in
        let c = CGContext(
          data: ptr.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        c.draw(bitmap, in: CGRect(x: -x, y: -y, width: 36, height: 36))
      }
      return bytes
    }
    check(
      pixel(photo, 0, 0)[3] == 0 && pixel(photo, 5, 18)[1] > 200,
      "photo lost its circle or cover crop")
    refreshChromeBadges(session, [26], [22, 25])
    check(profile.image === photo, "unchanged photo redrew")
    picture.image = nil
    refreshChromeBadges(session, [26], [22, 25])
    check(pixel(profile.image, 18, 18)[2] > 200, "source change kept old pixels")
    let initial = UILabel()
    initial.text = "A"
    initial.textColor = .white
    session.views[26] = initial
    snap.kinds[26] = .text
    refreshChromeBadges(session, [26], [22, 25])
    let first = profile.image?.pngData()
    initial.text = "B"
    refreshChromeBadges(session, [26], [22, 25])
    check(first != nil && first != profile.image?.pngData(), "updated badge initial did not draw")
    snap.paints.removeValue(forKey: 25)
    snap.subtitles[31] = "No badge"
    session.projectedSubtitles.removeAll()
    session.applyNavigationChrome(changed: false, coverage: [], touched: [25, 31], ancestors: [22])
    check(
      profile.image == nil && profile.title == "Profile", "removed badge retained a stale image")
    if #available(iOS 26, *) {
      check(
        session.projectedSubtitles == ["No badge"] && session.projectedButton == "Profile"
          && !session.projectedBadge, "module saw a stale badge")
    }
    if #available(iOS 26, *) {
      session.glassItems.remove(22)
      refreshChromeBadges(session, [22], [])
      check(
        profile.sharesBackground && !profile.hidesSharedBackground,
        "removed glass left a separate item")
    }
    profile.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.last?.0 == 22, "badge action lost its node")

    // Module menus between projected items must survive a header rebuild.
    let tools = UIBarButtonItem(title: "Tools", menu: UIMenu(children: []))
    let filter = UIBarButtonItem(title: "Filter", menu: UIMenu(children: []))
    let bar = detailVC.navigationItem
    bar.leftBarButtonItems = [profile, tools]
    let actions = bar.rightBarButtonItems!
    bar.rightBarButtonItems = [actions[0], filter, actions[1]]
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 23] = "4:Done0:0:"
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    let right = bar.rightBarButtonItems ?? []
    check(
      right.count == 3 && right[0].accessibilityLabel == "Settings"
        && right[1] === filter && right[2].title == "Done", "scoped update lost a trailing menu")
    check(bar.leftBarButtonItems?.last === tools, "scoped update lost a leading menu")
    snap.kids[21] = [22, 23]
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      bar.rightBarButtonItems?.count == 2 && bar.rightBarButtonItems?.last === filter,
      "removing an action displaced its neighbour")

    if #available(iOS 26, *) {
      // The nested wrapper is transparent. Only authored groups split shared glass.
      bar.rightBarButtonItems = [filter]
      snap.kids[21] = [22, 30]
      snap.kids[30] = [31, 32]
      snap.kids[31] = [23]
      snap.kids[32] = [24]
      snap.groups = [30, 31]
      func refresh() {
        session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
      }
      refresh()
      let divided = bar.rightBarButtonItems ?? []
      check(
        divided.count == 4 && divided[0] === filter && divided[1].title == "Settings"
          && divided[2].primaryAction == nil && divided[2].menu == nil
          && divided[3].title == "Done",
        "nested toolbar group lost its boundary")
      refresh()
      check(bar.rightBarButtonItems == divided, "unchanged group replaced its items")
      snap.groups = [30]
      refresh()
      let joined = bar.rightBarButtonItems ?? []
      check(
        joined.count == 3 && joined[0] === filter && joined[1].title == "Settings"
          && joined[2].title == "Done", "one group retained a spacer")
      snap.groups = [32]
      refresh()
      check(bar.rightBarButtonItems?.count == 4, "ungrouped neighbour shared the group")
      snap.chromeItems[23]?.flags = 0
      refresh()
      let left = bar.leftBarButtonItems ?? []
      check(left.contains(tools) && left.count == 3, "trailing group crossed to leading side")
      snap.groups.insert(31)
      bar.leftBarButtonItems = left.filter { $0 !== tools }
      refresh()
      let separated = bar.leftBarButtonItems ?? []
      check(
        separated.count == 3 && separated[0].title == "Profile" && separated[2].title == "Done",
        "leading group lost its boundary")
      bar.leftBarButtonItems = separated + [tools]
      snap.groups = []
      snap.chromeItems[23]?.flags = 1
      snap.chromeItems.removeValue(forKey: 24)
      snap.kids[21] = [22, 23]
      refresh()
    }

    // Passive header readout mounts its live view as a custom bar item, keeps hidesSharedBackground
    // across refreshChromeBadges, avoids bar rebuilds on live text updates, reports modal coverage,
    // releases ownership on removal or controller prune, and preserves actions and module menus.
    let spinner = UIActivityIndicatorView(style: .medium)
    spinner.startAnimating()
    let leadingStatus = UILabel()
    leadingStatus.text = "Live"
    session.views[27] = spinner
    session.views[28] = leadingStatus
    snap.kids[20] = [21]
    snap.kids[21] = [28, 22, 23, 27]
    snap.chromeItems[28] = ExactSceneChromeItem(
      node: 28, route: 20, header: 21, ordinal: 1, flags: 1 << 5)
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 28] = "4:Live0:0:"
    snap.chromeItems[27] = ExactSceneChromeItem(
      node: 27, route: 20, header: 21, ordinal: 2, flags: (1 << 0) | (1 << 5))
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 27] = "0:0:7:Loading"
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    let withReadout = bar.rightBarButtonItems ?? []
    let readout = withReadout.first { $0.customView === spinner }
    let leadingReadout = (bar.leftBarButtonItems ?? []).first { $0.customView === leadingStatus }
    check(
      readout != nil && withReadout.count == 3 && leadingReadout != nil,
      "passive status readout must mount both leading and trailing custom views")
    check(
      readout?.primaryAction == nil && readout?.accessibilityLabel == "Loading",
      "passive status must keep its name without a button action")
    check(
      chromeOwnsReadoutView(session, 27, spinner)
        && chromeOwnsReadoutView(session, 28, leadingStatus),
      "bar must claim ownership of mounted readout view")
    if #available(iOS 26, *) {
      check(readout?.hidesSharedBackground == true, "passive status must have no glass background")
    }
    // refreshChromeBadges (both targeted and full trait-change sweep) must leave customView readouts alone.
    refreshChromeBadges(session, [27], [])
    refreshChromeBadges(session, nil, nil)
    if #available(iOS 26, *) {
      check(
        readout?.hidesSharedBackground == true && readout?.image == nil,
        "refreshChromeBadges must preserve passive readout hidesSharedBackground")
    }
    // Live text changes inside a status readout must not rebuild its UIBarButtonItem.
    let reads = snap.faceReads
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 28] = "4:Sync0:0:"
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20], touched: [28])
    check(snap.faceReads == reads, "status update read a button face")
    let afterTextUpdate = (bar.leftBarButtonItems ?? []).first { $0.customView === leadingStatus }
    check(
      afterTextUpdate === leadingReadout,
      "live text update on status readout must not rebuild UIBarButtonItem")
    // chromeReadoutInert skips header coverage but honors route inertness and authored inertness.
    snap.inertNodes = []
    snap.authoredInertNodes = []
    check(
      chromeReadoutInert(session, 27, snap) == false,
      "active route readout must not be inert under header coverage")
    snap.inertNodes = [20]
    check(
      chromeReadoutInert(session, 27, snap) == true,
      "readout under inert route must report inert")
    snap.inertNodes = []
    snap.authoredInertNodes = [21]
    check(
      chromeReadoutInert(session, 27, snap) == true,
      "readout under authored-inert header must report inert")
    snap.authoredInertNodes = []
    // Replacing a live controller for the same route must keep readout ownership after prune.
    let replacement = UIViewController()
    let originalDetail = session.controllers[2]!
    session.controllers[2] = replacement
    session.applyNavigationChrome(changed: true, coverage: [], nodesRemoved: true)
    check(
      chromeOwnsReadoutView(session, 27, spinner)
        && replacement.navigationItem.rightBarButtonItems?.contains(where: {
          $0.customView === spinner
        }) == true,
      "pruning dead controller must preserve replacement controller readout ownership")
    // Restore original controller and verify dead-controller pruning evicts ownership when unreplaced.
    session.controllers[2] = originalDetail
    session.applyNavigationChrome(changed: true, coverage: [], nodesRemoved: true)
    let savedDetail = session.controllers.removeValue(forKey: 2)
    session.applyNavigationChrome(changed: false, coverage: [], nodesRemoved: true)
    check(
      !chromeOwnsReadoutView(session, 27, spinner),
      "pruning dead controller must evict readout ownership")
    session.controllers[2] = savedDetail
    // Re-project and verify removal preserves actions and module menus.
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    check(chromeOwnsReadoutView(session, 27, spinner), "re-projection must restore ownership")
    snap.chromeItems.removeValue(forKey: 27)
    snap.chromeItems.removeValue(forKey: 28)
    snap.kids[21] = [22, 23]
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    check(
      bar.rightBarButtonItems?.count == 2 && bar.rightBarButtonItems?.contains(filter) == true
        && bar.rightBarButtonItems?.contains(where: { $0.title == "Done" }) == true,
      "removing status readout must preserve actions and module menus")
    check(
      !chromeOwnsReadoutView(session, 27, spinner), "removed readout must release view ownership")

    // Hiding the bar removes its projected buttons and reveals the header.
    snap.chromes[20] = ExactSceneChrome(
      node: 20, bar: 2, mode: 1, title_mode: 0, scroll: 0, header: 0)
    snap.covered.removeValue(forKey: 21)
    session.applyNavigationChrome(changed: true, coverage: [21])
    check(!headerView.isHidden, "header view must unhide when Covered row is removed")
    check(
      bar.leftBarButtonItems == [tools] && bar.rightBarButtonItems == [filter],
      "withdrawing a header must leave module items in place")
    bar.leftBarButtonItems = nil
    bar.rightBarButtonItems = nil
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      detailVC.navigationItem.rightBarButtonItems == nil,
      "hidden bar must clear rightBarButtonItems")
    check(
      detailVC.navigationItem.leftBarButtonItems == nil, "hidden bar must clear leftBarButtonItems")

    // A toolbar can be the only bar on a page. A removed item cannot dispatch.
    snap.kids[20] = [21, 40]
    snap.kids[40] = [41, 42]
    snap.covered[40] = ExactSceneCovered(node: 40, whole: 1)
    snap.chromeItems[41] = ExactSceneChromeItem(
      node: 41, route: 20, header: 40, ordinal: 0, flags: (1 << 6) | (1 << 7))
    snap.chromeItems[42] = ExactSceneChromeItem(
      node: 42, route: 20, header: 40, ordinal: 1, flags: 1 << 6)
    snap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 42] = "5:Press0:0:"
    session.applyNavigationChrome(changed: true, coverage: [40])
    let bottomItems = detailVC.toolbarItems ?? []
    check(
      !nav.isToolbarHidden && bottomItems.count == 2 && bottomItems.last?.title == "Press"
        && detailVC.navigationItem.leftBarButtonItems == nil,
      "bottom tools must appear once below a page with a hidden title")
    let presses = session.pressed.count
    bottomItems.last?.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.last?.0 == 42, "bottom action must keep its authored target")
    snap.kids[20] = [21]
    snap.covered[40] = nil
    snap.chromeItems[41] = nil
    snap.chromeItems[42] = nil
    session.applyNavigationChrome(changed: true, coverage: [40])
    bottomItems.last?.primaryAction?.performWithSender(nil, target: nil)
    check(
      nav.isToolbarHidden && detailVC.toolbarItems == nil && session.pressed.count == presses + 1,
      "removed toolbar must leave no item or action")

    // Only the overlay and the outlet share a parent. A scroll view owns
    // the order of its document relative to the native edge and indicators.
    let overlay = UIView()
    let scroll = UIScrollView()
    let document = UIView()
    let decoration = UIView()
    session.addSubview(overlay)
    detailVC.view.addSubview(scroll)
    scroll.addSubview(document)
    scroll.addSubview(decoration)
    session.views = [43: scroll, 44: document, 45: overlay]
    snap.mounting = [1, 43, 44, 45]
    let original = scroll.subviews
    for _ in 0..<2 {
      session.layoutEntries()
      check(
        session.subviews.last === overlay && nav.view.superview === session,
        "navigation covered a later sibling")
      check(
        scroll.subviews == original, "navigation raised the document above native scroll chrome")
    }

    print("CHROME_BAR_ITEMS_PASSED")
    exit(0)
  }
}
