import ObjectiveC
import UIKit

private enum RowRecycleChecksKey {
  static let token = NSObject()
}

extension SessionView {
  var rowRecycleChecks: RowRecycleChecks? {
    objc_getAssociatedObject(self, Unmanaged.passUnretained(RowRecycleChecksKey.token).toOpaque())
      as? RowRecycleChecks
  }
}

func attachRowRecycleChecks(_ host: SessionView) {
  guard host.rowRecycleChecks == nil,
    let kind = rowRecycleArgument("--recycle-check"), !kind.isEmpty
  else { return }
  let checks = RowRecycleChecks(host, kind: kind)
  objc_setAssociatedObject(
    host,
    Unmanaged.passUnretained(RowRecycleChecksKey.token).toOpaque(),
    checks,
    .OBJC_ASSOCIATION_RETAIN_NONATOMIC
  )
}

/// The unchecked-index seed reached the insertion that traps on a second record of a node.
/// Any host writes it, the holding host the malformed check mounts included.
func rowRecycleReachedUncheckedIndex(_ revision: Revision) {
  let marker: [String: Any] = [
    "records": revision.nodes.count, "distinct": Set(revision.nodes.map { $0.node }).count,
  ]
  let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
  FileManager.default.createFile(
    atPath: documents.appendingPathComponent("unchecked-index.json").path,
    contents: try? JSONSerialization.data(withJSONObject: marker))
}

func findRowRecycleChecks(from view: UIView) -> RowRecycleChecks? {
  var current: UIView? = view
  while let node = current {
    if let host = node as? SessionView { return host.rowRecycleChecks }
    current = node.superview
  }
  return nil
}

func rowRecycleBoundaryPairs(
  _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, _ removed: [UInt32]
) -> [ExactSceneReplace] {
  if !revision.replaces.isEmpty { return Array(revision.replaces) }
  let gone = Set(removed)
  let rows = Dictionary(uniqueKeysWithValues: revision.nodes.map { ($0.node, $0) })
  guard let scroll = outerListScroll(host),
    let scrollID = UInt32(exactly: scroll.tag),
    let nextScroll = rows[scrollID]
  else { return [] }
  let oldChildren = snapshot.children(scrollID)
  let start = Int(nextScroll.children_offset)
  let newChildren = Array(revision.children[start..<start + Int(nextScroll.children_count)])
  let leaving = oldChildren.filter { gone.contains($0) }
  let entering = newChildren.filter { child in
    guard let existing = snapshot.node(child) else { return true }
    return gone.contains(child) && rows[child].map { $0.generation != existing.generation } == true
  }
  return zip(entering, leaving).map { ExactSceneReplace(node: $0, from: $1) }
}

private func rowRecycleArgument(_ flag: String) -> String? {
  let args = CommandLine.arguments
  guard let index = args.firstIndex(of: flag), index + 1 < args.count else { return nil }
  return args[index + 1]
}

private func outerListScroll(_ host: SessionView) -> UIScrollView? {
  if let byId = host.views.values.first(where: { $0.accessibilityIdentifier == "rows" })
    as? UIScrollView
  {
    return byId
  }
  return host.views.values.compactMap { $0 as? UIScrollView }.max {
    $0.contentSize.height < $1.contentSize.height
  }
}

private struct HostViewSummary: Equatable {
  let object: ObjectIdentifier
  let tag: Int
  let identifier: String?
  let label: String?
  // Where it hangs and what it draws.
  let superview: ObjectIdentifier?
  let index: Int?
  let subviews: [ObjectIdentifier]
  let frame: CGRect
  let hidden: Bool
  let alpha: CGFloat
  let image: ObjectIdentifier?
  let text: String?
  let highlighted: Bool?
  let offset: CGPoint?

  init(_ view: UIView) {
    object = ObjectIdentifier(view)
    tag = view.tag
    identifier = view.accessibilityIdentifier
    label = view.accessibilityLabel
    superview = view.superview.map(ObjectIdentifier.init)
    index = view.superview?.subviews.firstIndex { $0 === view }
    subviews = view.subviews.map(ObjectIdentifier.init)
    frame = view.frame
    hidden = view.isHidden
    alpha = view.alpha
    image = (view as? UIImageView)?.image.map(ObjectIdentifier.init)
    text = (view as? UILabel)?.text
    highlighted = (view as? UIControl)?.isHighlighted
    offset = (view as? UIScrollView)?.contentOffset
  }
}

private struct HostLayerSummary: Equatable {
  let object: ObjectIdentifier
  let superlayer: ObjectIdentifier?
  let frame: CGRect
  let hidden: Bool
  let background: CGColor?
}

private struct HostStateSnapshot: Equatable {
  let revision: UInt64
  let all: [UInt32]
  let views: [UInt32: HostViewSummary]
  let layers: [UInt32: HostLayerSummary]

  static func capture(_ host: SessionView) -> HostStateSnapshot? {
    guard let snapshot = host.snapshot else { return nil }
    var viewMap: [UInt32: HostViewSummary] = [:]
    for (id, view) in host.views {
      viewMap[id] = HostViewSummary(view)
    }
    var layerMap: [UInt32: HostLayerSummary] = [:]
    #if APPEARANCE
      for (id, layer) in host.layers {
        layerMap[id] = HostLayerSummary(
          object: ObjectIdentifier(layer),
          superlayer: layer.superlayer.map(ObjectIdentifier.init),
          frame: layer.frame,
          hidden: layer.isHidden,
          background: layer.backgroundColor
        )
      }
    #endif
    return HostStateSnapshot(
      revision: snapshot.header.revision,
      all: snapshot.all,
      views: viewMap,
      layers: layerMap
    )
  }
}

final class RowRecycleChecks: NSObject {
  weak var host: SessionView?
  let check: String
  private let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
  private var timer: Timer?
  private var stage = 0
  private var ticks = 0
  private var settleTicks = 0
  private var done = false

  private var failures: [String] = []
  private var evidence: [String: Any] = [:]

  // Adoption tracking: the view each id took at the generation it was adopted for, held
  // weakly so a freed view's address never matches a view made after it.
  private final class Adopted {
    let generation: UInt32
    weak var view: UIView?
    init(_ generation: UInt32, _ view: UIView) {
      self.generation = generation
      self.view = view
    }
  }
  private var totalAdopted = 0
  private var adoptedViews: [UInt32: Adopted] = [:]
  private var adoptedFields = 0
  private weak var watched: UIView?
  private var watchedNewID: UInt32?
  private var fieldsBefore = Set<ObjectIdentifier>()

  // Tree walk state.
  private var walkSchedule: [(direction: String, row: Int)] = []
  private var walkIndex = 0
  private var beforeCards = Set<Int>()
  private var trees: [String: [[String: Any]]] = [:]
  private var forwardTrees: [String: [[String: Any]]] = [:]
  private var reverseTrees: [String: [[String: Any]]] = [:]
  private var recycledForward = 0
  private var recycledReverse = 0
  private var recycledTrees = 0
  private var unrecycledForward: [Int] = []
  private var unrecycledReverse: [Int] = []
  private var requestSizes: [String: [String]] = [:]

  // Refusal state.
  private var refusalArmed = false
  private var awaitingRecovery = false
  private var adoptedAtRefusal = 0

  // Image state.
  #if IMAGES
    private var imageRelease: (() -> Void)?
    private var heldImage: UIImage?
    private var releasedAtAdoption = false
    private var staleAtAdoption = false
  #endif
  private var replayingImage = false
  private var imageReports: [UInt32] = []

  // Hover state.
  #if HOVER
    private weak var watchedHover: SceneHover?
  #endif

  // Press state.
  private var touchDowns = 0
  private var cancels = 0
  private var touchUps = 0
  private var touchDownAt: CFTimeInterval = 0
  private var pressTrackingAtDown = false
  private var pressRecycledAt: CFTimeInterval = 0

  // Scroll deceleration state.
  private var afterPairDeceleration: Bool?
  private var offsetsFromOldMotion: [Double] = []
  private var scrollRecycledAt: CFTimeInterval = 0

  init(_ host: SessionView, kind: String) {
    self.host = host
    self.check = kind
    super.init()
    let period = kind == "tree" ? 0.012 : 0.025
    let timer = Timer(timeInterval: period, repeats: true) { [weak self] _ in
      self?.tick()
    }
    self.timer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  func adopted(_ view: UIView, as id: UInt32) {
    totalAdopted += 1
    if let generation = host?.snapshot?.node(id)?.generation {
      adoptedViews[id] = Adopted(generation, view)
    }
    if view is UITextField { adoptedFields += 1 }
    if view === watched { watchedNewID = id }
    #if IMAGES
      if let image = view as? SceneImageView {
        image.recycleProbeRequests = []
        if check == "image", stage == 3, image === watched { releaseHeldImage(image) }
      }
    #endif
  }

  func recordAfterScrollReset(_ scroll: UIScrollView) {
    if scroll === watched {
      afterPairDeceleration = scroll.isDecelerating
    }
  }

  func recordScrollOffset(_ scroll: UIScrollView, _ id: UInt32, _ offset: CGFloat) {
    if scroll === watched, let newID = watchedNewID, id == newID {
      offsetsFromOldMotion.append(Double(offset))
    }
  }

  func recordImageSize(_ id: UInt32) {
    if replayingImage { imageReports.append(id) }
  }

  #if IMAGES
    func holdImageCompletion(
      _ view: SceneImageView,
      _ result: Result<LoadedImage, Error>,
      finish: @escaping (Result<LoadedImage, Error>) -> Void
    ) -> Bool {
      guard check == "image", stage == 2, view === watched, imageRelease == nil else {
        return false
      }
      switch result {
      case .success(let loaded):
        evidence["delayedCompletionWasSuccess"] = true
        heldImage = loaded.image
        imageRelease = { finish(result) }
        return true
      case .failure(let error):
        failures.append("old image decode failed: \(error)")
        return false
      }
    }
  #endif

  #if IMAGES
    /// The view has been reset and adopted for the entering item, which has not configured it:
    /// release the leaving item's held completion here, where only the reset stands between it
    /// and the entering item.
    private func releaseHeldImage(_ view: SceneImageView) {
      guard let release = imageRelease else { return }
      imageRelease = nil
      releasedAtAdoption = true
      replayingImage = true
      imageReports = []
      release()
      replayingImage = false
      staleAtAdoption = heldImage != nil && view.image === heldImage
    }
  #endif

  func interceptRevision(_ host: SessionView, _ revision: Revision) -> Bool {
    guard check == "refusal" else { return false }
    if awaitingRecovery {
      awaitingRecovery = false
      evidence["recoveryRevision"] = revision.header.revision
      evidence["recoveryWhole"] = revision.header.whole != 0
      return false
    }
    guard refusalArmed else { return false }
    refusalArmed = false
    guard revision.header.whole == 0 else {
      failures.append("expected delta revision during refusal check, got whole revision")
      return false
    }
    let replaceCount = revision.replaces.count
    evidence["replacesCount"] = replaceCount
    if replaceCount == 0 {
      failures.append("expected non-empty revision.replaces during refusal check")
    }
    guard let before = HostStateSnapshot.capture(host), let session = host.session else {
      failures.append("missing snapshot or session before refusal")
      return false
    }
    adoptedAtRefusal = totalAdopted

    // 1. Wrong-base refusal must throw and leave snapshot, view map, IDs, and UIKit objects unchanged.
    guard let wrongRaw = exact_revision_wrong_base(revision.raw) else {
      failures.append("exact_revision_wrong_base returned nil")
      return false
    }
    let wrong = Revision(wrongRaw)
    var wrongBaseThrew = false
    do {
      try host.apply(wrong)
    } catch {
      wrongBaseThrew = true
    }
    evidence["wrongBaseRefused"] = wrongBaseThrew
    if !wrongBaseThrew {
      failures.append("wrong-base revision with replaces did not throw")
    }
    let afterWrong = HostStateSnapshot.capture(host)
    let wrongUnchanged = afterWrong == before && totalAdopted == adoptedAtRefusal
    evidence["wrongBaseStateUnchanged"] = wrongUnchanged
    if !wrongUnchanged {
      failures.append("wrong-base refusal mutated host snapshot, view map, IDs, or UIKit objects")
    }

    // 2. Abort / refuse the offered delta without applying it; host state must remain as it
    //    was immediately before the refusal.
    let beforeAbort = HostStateSnapshot.capture(host)
    let adoptedBeforeAbort = totalAdopted
    var ack = ExactSceneAcknowledgement(
      session: revision.header.session,
      revision: revision.header.revision,
      generation: revision.header.generation
    )
    let abortAccepted = exact_session_refuse(session, &ack)
    evidence["abortAccepted"] = abortAccepted
    if !abortAccepted {
      failures.append("exact_session_refuse rejected delta revision: \(host.sessionError())")
    }
    let afterAbort = HostStateSnapshot.capture(host)
    let abortUnchanged =
      beforeAbort != nil && afterAbort == beforeAbort && totalAdopted == adoptedBeforeAbort
    evidence["abortStateUnchanged"] = abortUnchanged
    if !abortUnchanged {
      failures.append("aborted revision mutated host snapshot, view map, IDs, or UIKit objects")
    }
    awaitingRecovery = abortAccepted
    return abortAccepted
  }

  private func tick() {
    guard !done else { return }
    ticks += 1
    if ticks > 4000 {
      failures.append("timed out in check \(check) at stage \(stage)")
      finish()
      return
    }
    guard let host else {
      failures.append("SessionView disappeared")
      finish()
      return
    }
    if let failure = host.failure {
      failures.append("host refused: \(failure.text ?? "unknown")")
      finish()
      return
    }
    guard let snapshot = host.snapshot, let scroll = outerListScroll(host),
      scroll.window != nil, scroll.contentSize.height >= 3199
    else { return }
    switch check {
    case "tree": tickTree(host, snapshot, scroll)
    case "refusal": tickRefusal(host, snapshot, scroll)
    case "highlight": tickHighlight(host, snapshot, scroll)
    case "image": tickImage(host, snapshot, scroll)
    case "access": tickAccess(host, snapshot, scroll)
    case "blur": tickBlur(host, snapshot, scroll)
    case "hover": tickHover(host, snapshot, scroll)
    case "press": tickPress(host, snapshot, scroll)
    case "scroll": tickScroll(host, snapshot, scroll)
    case "field": tickField(host, snapshot, scroll)
    case "malformed":
      let url = documents.appendingPathComponent("malformed.json")
      checkRevisions(host, try? Data(contentsOf: url))
    default:
      failures.append("unknown recycle check \(check)")
      finish()
    }
  }

  private func settled(_ host: SessionView, needImages: Bool) -> Bool {
    guard host.acknowledgement == nil, host.reports.pending.isEmpty else {
      settleTicks = 0
      return false
    }
    #if IMAGES
      if needImages {
        if !host.pendingImageSizes.isEmpty {
          settleTicks = 0
          return false
        }
        for view in host.views.values {
          if let image = view as? SceneImageView, image.image == nil {
            settleTicks = 0
            return false
          }
        }
      }
    #endif
    settleTicks += 1
    return settleTicks >= 2
  }

  private func mountedCards(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView)
    -> [Int: UInt32]
  {
    let scrollID = UInt32(clamping: scroll.tag)
    var cards: [Int: UInt32] = [:]
    for node in snapshot.subtree(snapshot.children(scrollID)) {
      let name = snapshot.name(node)
      guard name.hasPrefix("Card "), let number = Int(name.dropFirst(5)) else { continue }
      cards[number] = node
    }
    return cards
  }

  private func setReadyText(_ host: SessionView, _ text: String) {
    if let label = host.views.values.first(where: { $0.accessibilityIdentifier == "ready" })
      as? UILabel
    {
      label.text = text
      label.accessibilityLabel = text
    }
  }

  // MARK: - Tree comparison (forward + reverse over all 200 items)

  private func tickTree(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    guard settled(host, needImages: true) else { return }
    if stage == 0 {
      beforeCards = Set(mountedCards(host, snapshot, scroll).keys)
      walkSchedule = (1...97).map { ("forward", $0) } + (0...96).reversed().map { ("reverse", $0) }
      walkIndex = 0
      stage = 1
      advanceTreeWalk(scroll)
      return
    }
    let current = mountedCards(host, snapshot, scroll)
    let entered = Set(current.keys).subtracting(beforeCards).sorted()
    let direction = walkSchedule[walkIndex - 1].direction
    for number in entered {
      guard let cardID = current[number] else { continue }
      let (nodes, allRecycled) = captureCard(host, snapshot, cardID)
      if direction == "forward" {
        if forwardTrees[String(number)] == nil {
          forwardTrees[String(number)] = nodes
          if allRecycled { recycledForward += 1 } else { unrecycledForward.append(number) }
        }
        if number >= 19, trees[String(number)] == nil {
          trees[String(number)] = nodes
          requestSizes[String(number)] = cardRequests(host, snapshot, cardID)
          if allRecycled { recycledTrees += 1 }
        }
      } else {
        if reverseTrees[String(number)] == nil {
          reverseTrees[String(number)] = nodes
          if allRecycled { recycledReverse += 1 } else { unrecycledReverse.append(number) }
        }
        if number <= 18, trees[String(number)] == nil {
          trees[String(number)] = nodes
          requestSizes[String(number)] = cardRequests(host, snapshot, cardID)
          if allRecycled { recycledTrees += 1 }
        }
      }
    }
    beforeCards = Set(current.keys)
    if walkIndex >= walkSchedule.count {
      evidence["totalAdopted"] = totalAdopted
      evidence["treeCount"] = trees.count
      evidence["recycledTrees"] = recycledTrees
      evidence["forwardCount"] = forwardTrees.count
      evidence["reverseCount"] = reverseTrees.count
      evidence["recycledForward"] = recycledForward
      evidence["recycledReverse"] = recycledReverse
      evidence["unrecycledForward"] = unrecycledForward
      evidence["unrecycledReverse"] = unrecycledReverse
      finish(extra: ["trees": trees, "reverseTrees": reverseTrees, "requests": requestSizes])
      return
    }
    advanceTreeWalk(scroll)
  }

  private func advanceTreeWalk(_ scroll: UIScrollView) {
    let step = walkSchedule[walkIndex]
    walkIndex += 1
    settleTicks = 0
    scroll.setContentOffset(CGPoint(x: 0, y: CGFloat(step.row * 32)), animated: false)
  }

  /// The pixel sizes each picture of a card asked for, in order, since its view was made or
  /// adopted for this item.
  private func cardRequests(_ host: SessionView, _ snapshot: Snapshot, _ cardID: UInt32)
    -> [String]
  {
    #if IMAGES
      return snapshot.subtree([cardID]).flatMap {
        (host.views[$0] as? SceneImageView)?.recycleProbeRequests ?? []
      }
    #else
      return []
    #endif
  }

  private func captureCard(_ host: SessionView, _ snapshot: Snapshot, _ cardID: UInt32)
    -> ([[String: Any]], Bool)
  {
    let subtree = snapshot.subtree([cardID])
    var allRecycled = !subtree.isEmpty
    var result: [[String: Any]] = []
    for id in subtree {
      guard let view = host.views[id] else {
        failures.append("missing view for scene node \(id)")
        allRecycled = false
        continue
      }
      // Recycled only if the view mounted after the full apply is the object adopted for
      // this id at this generation.
      let adopted = adoptedViews[id]
      if adopted?.generation != snapshot.node(id)?.generation || adopted?.view !== view {
        allRecycled = false
      }
      if view.tag != Int(id) {
        failures.append("tag mismatch for node \(id): tag=\(view.tag)")
      }
      result.append(serializeNode(host, id, view))
    }
    return (result, allRecycled)
  }

  private func rgba(_ color: UIColor?, _ traits: UITraitCollection) -> [Int] {
    guard let color else { return [] }
    let resolved = color.resolvedColor(with: traits)
    var r: CGFloat = 0
    var g: CGFloat = 0
    var b: CGFloat = 0
    var a: CGFloat = 0
    guard resolved.getRed(&r, green: &g, blue: &b, alpha: &a) else { return [] }
    return [
      Int((r * 255).rounded()), Int((g * 255).rounded()),
      Int((b * 255).rounded()), Int((a * 255).rounded()),
    ]
  }

  private func rectValues(_ rect: CGRect) -> [Double] {
    [Double(rect.minX), Double(rect.minY), Double(rect.width), Double(rect.height)]
  }

  private func serializeNode(_ host: SessionView, _ id: UInt32, _ view: UIView) -> [String: Any] {
    let traits = view.traitCollection
    var entry: [String: Any] = [
      "class": String(describing: type(of: view)),
      "subviewCount": view.subviews.count,
      "subviewClasses": view.subviews.map { String(describing: type(of: $0)) },
      "frame": rectValues(view.frame),
      "bounds": rectValues(view.bounds),
      "isHidden": view.isHidden,
      "alpha": Double(view.alpha),
      "isUserInteractionEnabled": view.isUserInteractionEnabled,
      "clipsToBounds": view.clipsToBounds,
      "backgroundColor": rgba(view.backgroundColor, traits),
      "tintColor": rgba(view.tintColor, traits),
      "isAccessibilityElement": view.isAccessibilityElement,
      "accessibilityLabel": view.accessibilityLabel ?? "",
      "accessibilityValue": view.accessibilityValue ?? "",
      "accessibilityHint": view.accessibilityHint ?? "",
      "accessibilityIdentifier": view.accessibilityIdentifier ?? "",
      "accessibilityTraits": view.accessibilityTraits.rawValue,
      "accessibilityElementsHidden": view.accessibilityElementsHidden,
      "hasAccessibilityElements": view.accessibilityElements != nil,
      "gestureRecognizers": (view.gestureRecognizers ?? []).map {
        String(describing: type(of: $0))
      },
    ]
    if #available(iOS 17.0, *) {
      entry["hasAutomationElements"] = view.automationElements != nil
    }
    if let label = view as? UILabel {
      entry["text"] = label.text ?? ""
      entry["fontName"] = label.font.fontName
      entry["fontSize"] = Double(label.font.pointSize)
      entry["textColor"] = rgba(label.textColor, traits)
      entry["textAlignment"] = label.textAlignment.rawValue
      entry["numberOfLines"] = label.numberOfLines
      entry["lineBreakMode"] = label.lineBreakMode.rawValue
    }
    if let control = view as? UIControl {
      entry["isEnabled"] = control.isEnabled
      entry["isHighlighted"] = control.isHighlighted
      entry["isSelected"] = control.isSelected
      entry["isTracking"] = control.isTracking
      entry["allControlEvents"] = control.allControlEvents.rawValue
    }
    #if IMAGES
      if let image = view as? SceneImageView {
        entry["contentMode"] = image.contentMode.rawValue
        entry["imageFace"] = image.recycleProbeImageFace()
      }
    #endif
    if let scroll = view as? UIScrollView {
      entry["contentOffset"] = [Double(scroll.contentOffset.x), Double(scroll.contentOffset.y)]
      entry["contentSize"] = [Double(scroll.contentSize.width), Double(scroll.contentSize.height)]
      entry["isScrollEnabled"] = scroll.isScrollEnabled
      entry["isDecelerating"] = scroll.isDecelerating
    }
    #if APPEARANCE
      if let layer = host.layers[id] {
        entry["hasLayer"] = true
        entry["layerFrame"] = rectValues(layer.frame)
        entry["layerBackground"] = rgba(layer.backgroundColor.map { UIColor(cgColor: $0) }, traits)
        entry["layerCornerRadius"] = Double(layer.cornerRadius)
        entry["layerBorderWidth"] = Double(layer.borderWidth)
        entry["layerBorderColor"] = rgba(layer.borderColor.map { UIColor(cgColor: $0) }, traits)
        entry["layerOpacity"] = Double(layer.opacity)
        entry["layerHidden"] = layer.isHidden
      } else {
        entry["hasLayer"] = false
      }
    #endif
    return entry
  }

  // MARK: - Refusal and abort invariance

  private func tickRefusal(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    guard settled(host, needImages: true) else { return }
    switch stage {
    case 0:
      stage = 1
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 30 * 32), animated: false)
    case 1:
      stage = 2
      refusalArmed = true
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 31 * 32), animated: false)
    case 2:
      if refusalArmed || awaitingRecovery { return }
      evidence["recovered"] = true
      stage = 3
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 32 * 32), animated: false)
    default:
      let recycledAfterRecovery = totalAdopted > adoptedAtRefusal
      evidence["recycledAfterRecovery"] = recycledAfterRecovery
      evidence["totalAdopted"] = totalAdopted
      if !recycledAfterRecovery {
        failures.append("recycling did not resume after refusal recovery")
      }
      finish()
    }
  }

  // MARK: - Surface 2: Highlight and selection

  private func tickHighlight(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    guard settled(host, needImages: true) else { return }
    switch stage {
    case 0:
      stage = 1
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 30 * 32), animated: false)
    case 1:
      let cards = mountedCards(host, snapshot, scroll)
      guard let minCard = cards.keys.min(), let id = cards[minCard],
        let control = host.views[id] as? UIControl
      else {
        failures.append("missing topmost card control")
        finish()
        return
      }
      watched = control
      watchedNewID = nil
      control.isHighlighted = true
      control.isSelected = true
      evidence["plantedHighlighted"] = control.isHighlighted
      evidence["plantedSelected"] = control.isSelected
      evidence["retiringCard"] = minCard
      stage = 2
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 31 * 32), animated: false)
    default:
      guard let control = watched as? UIControl else {
        failures.append("watched control disappeared")
        finish()
        return
      }
      let reused = watchedNewID.map { host.views[$0] === control } == true
      evidence["reused"] = reused
      evidence["highlightedAfter"] = control.isHighlighted
      evidence["selectedAfter"] = control.isSelected
      if !reused { failures.append("control was not recycled") }
      if control.isHighlighted { failures.append("recycled control kept isHighlighted") }
      if control.isSelected { failures.append("recycled control kept isSelected") }
      finish()
    }
  }

  // MARK: - Surface 3: Pending image completion and natural-size callback

  private func tickImage(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    #if !IMAGES
      failures.append("image check requires IMAGES")
      finish()
    #else
      switch stage {
      case 0:
        guard settled(host, needImages: true) else { return }
        stage = 1
        settleTicks = 0
        scroll.setContentOffset(CGPoint(x: 0, y: 30 * 32), animated: false)
      case 1:
        guard settled(host, needImages: true) else { return }
        let cards = mountedCards(host, snapshot, scroll)
        guard let minCard = cards.keys.min(), let cardID = cards[minCard],
          let imageView = snapshot.subtree([cardID]).compactMap({
            host.views[$0] as? SceneImageView
          })
          .first
        else {
          failures.append("missing SceneImageView in topmost card")
          finish()
          return
        }
        watched = imageView
        watchedNewID = nil
        evidence["oldSource"] = imageView.recycleProbeImageFace()["source"] ?? ""
        evidence["oldPixels"] = imageView.recycleProbeImageFace()["pixels"] ?? ""
        stage = 2
        imageView.requestRecycleProbeImage()
      case 2:
        guard imageRelease != nil else { return }
        stage = 3
        settleTicks = 0
        scroll.setContentOffset(CGPoint(x: 0, y: 31 * 32), animated: false)
      default:
        guard settled(host, needImages: true) else { return }
        guard let imageView = watched as? SceneImageView else {
          failures.append("watched SceneImageView disappeared")
          finish()
          return
        }
        let reused = watchedNewID.map { host.views[$0] === imageView } == true
        evidence["reused"] = reused
        if !reused { failures.append("SceneImageView was not recycled") }
        // Only a same-source handoff leaves the pending completion to the adoption reset:
        // configuring another source invalidates it by itself.
        let newSource = imageView.recycleProbeImageFace()["source"] as? String ?? ""
        evidence["newSource"] = newSource
        if newSource != evidence["oldSource"] as? String {
          failures.append("the handoff changed source; the check needs the same source")
        }
        evidence["releasedAtAdoption"] = releasedAtAdoption
        evidence["staleSizeReports"] = imageReports
        if !releasedAtAdoption {
          failures.append("the held completion was not released when the view was adopted")
        }
        let stale = staleAtAdoption || (heldImage != nil && imageView.image === heldImage)
        evidence["staleImageShown"] = stale
        if stale { failures.append("stale image completion overwrote recycled image view") }
        if !imageReports.isEmpty {
          failures.append("stale image completion emitted natural-size callbacks \(imageReports)")
        }
        finish()
      }
    #endif
  }

  private var recycledLabel: (id: UInt32, view: UIView)?

  private func tickBlur(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    guard settled(host, needImages: false) else { return }
    if stage == 0 {
      stage = 1
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 60 * 32), animated: false)
      return
    }
    let nodes = snapshot.subtree(snapshot.children(UInt32(clamping: scroll.tag)))
    guard let id = nodes.first(where: { snapshot.name($0).hasPrefix("Row ") }),
      let label = host.views[id], let (parent, frame) = host.placement(id),
      let adopted = adoptedViews[id], adopted.generation == snapshot.node(id)?.generation
    else {
      failures.append("the entering row did not adopt a label")
      finish()
      return
    }
    if parent.subviews.firstIndex(of: label) != 1 || frame.isEmpty || label.frame != frame {
      failures.append("the replacement label lost its position")
    }
    if label.accessibilityLabel != snapshot.name(id) {
      failures.append("the replacement label lost its accessible name")
    }
    if let previous = recycledLabel {
      if previous.id != id || type(of: previous.view) == type(of: label) {
        failures.append("the recycled row did not switch label class in place")
      }
    } else if let button = host.views.values.compactMap({ $0 as? UIButton }).first {
      if adopted.view === label { failures.append("the incoming row kept its blurred label") }
      recycledLabel = (id, label)
      settleTicks = 0
      button.sendActions(for: .touchUpInside)
      return
    } else {
      failures.append("missing blur button")
    }
    checkRevisions(host, rowRecycleArgument("--paired-row")?.data(using: .utf8))
  }

  // MARK: - Surface 6: Accessibility children and identifiers

  private func tickAccess(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    guard settled(host, needImages: true) else { return }
    switch stage {
    case 0:
      stage = 1
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 30 * 32), animated: false)
    case 1:
      let cards = mountedCards(host, snapshot, scroll)
      guard let minCard = cards.keys.min(), let id = cards[minCard], let view = host.views[id]
      else {
        failures.append("missing topmost card view")
        finish()
        return
      }
      watched = view
      watchedNewID = nil
      let fake = UIAccessibilityElement(accessibilityContainer: view)
      fake.accessibilityLabel = "Stale child"
      view.accessibilityElements = [fake]
      if #available(iOS 17.0, *) { view.automationElements = [fake] }
      evidence["retiringCard"] = minCard
      evidence["plantedAccessElements"] = view.accessibilityElements != nil
      if #available(iOS 17.0, *) {
        evidence["plantedAutomationElements"] = view.automationElements != nil
      }
      stage = 2
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 31 * 32), animated: false)
    default:
      guard let view = watched else {
        failures.append("watched view disappeared")
        finish()
        return
      }
      let reused = watchedNewID.map { host.views[$0] === view } == true
      evidence["reused"] = reused
      evidence["accessibilityElementsNil"] = view.accessibilityElements == nil
      evidence["newIdentifier"] = view.accessibilityIdentifier ?? ""
      evidence["newLabel"] = view.accessibilityLabel ?? ""
      if !reused { failures.append("view was not recycled") }
      if view.accessibilityElements != nil {
        failures.append("recycled view retained accessibilityElements")
      }
      if #available(iOS 17.0, *) {
        let autoNil = view.automationElements == nil
        evidence["automationElementsNil"] = autoNil
        if !autoNil { failures.append("recycled view retained automationElements") }
      }
      if let id = watchedNewID {
        let expectedLabel = snapshot.name(id)
        if view.accessibilityLabel != expectedLabel {
          failures.append(
            "recycled accessibilityLabel \(view.accessibilityLabel ?? "nil") != \(expectedLabel)")
        }
      }
      finish()
    }
  }

  // MARK: - Surface 4: Hover

  private func tickHover(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    #if !HOVER
      failures.append("hover check requires HOVER")
      finish()
    #else
      guard settled(host, needImages: true) else { return }
      switch stage {
      case 0:
        stage = 1
        settleTicks = 0
        scroll.setContentOffset(CGPoint(x: 0, y: 30 * 32), animated: false)
      case 1:
        let cards = mountedCards(host, snapshot, scroll)
        guard let minCard = cards.keys.min(), let cardID = cards[minCard] else {
          failures.append("missing topmost card for hover")
          finish()
          return
        }
        var found: (UIView, SceneHover)?
        for id in snapshot.subtree([cardID]) {
          guard let view = host.views[id],
            let hover = view.gestureRecognizers?.compactMap({ $0 as? SceneHover }).first
          else { continue }
          found = (view, hover)
          break
        }
        guard let (view, hover) = found else {
          failures.append("missing SceneHover in topmost card \(minCard)")
          finish()
          return
        }
        watched = view
        watchedHover = hover
        watchedNewID = nil
        hover.entered = true
        evidence["plantedEntered"] = hover.entered
        stage = 2
        settleTicks = 0
        scroll.setContentOffset(CGPoint(x: 0, y: 31 * 32), animated: false)
      default:
        guard let view = watched, let hover = watchedHover else {
          failures.append("watched hover view disappeared")
          finish()
          return
        }
        let reused = watchedNewID.map { host.views[$0] === view } == true
        let sameRecognizer = view.gestureRecognizers?.contains { $0 === hover } == true
        evidence["reused"] = reused
        evidence["sameRecognizer"] = sameRecognizer
        evidence["enteredAfter"] = hover.entered
        if !reused { failures.append("hover view was not recycled") }
        if !sameRecognizer { failures.append("SceneHover recognizer was not preserved on view") }
        if hover.entered { failures.append("recycled SceneHover retained entered = true") }
        finish()
      }
    #endif
  }

  // MARK: - Surface 1: Press tracking and touch-up target (real XCTest touch)

  @objc private func observeTouchDown(_ control: UIControl) {
    touchDowns += 1
    pressTrackingAtDown = control.isTracking
    touchDownAt = CACurrentMediaTime()
    guard stage == 2, let host, let scroll = outerListScroll(host) else { return }
    stage = 3
    settleTicks = 0
    scroll.setContentOffset(CGPoint(x: 0, y: 53 * 32), animated: false)
  }

  @objc private func observeTouchCancel(_ control: UIControl) {
    cancels += 1
  }

  @objc private func observeTouchUp(_ control: UIControl) {
    touchUps += 1
  }

  private func tickPress(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    switch stage {
    case 0:
      guard settled(host, needImages: true) else { return }
      stage = 1
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 33 * 32), animated: false)
    case 1:
      guard settled(host, needImages: true) else { return }
      guard
        let control = host.views.values.first(where: { $0.accessibilityIdentifier == "card-67" })
          as? UIControl
      else {
        failures.append("card-67 missing at offset 33*32")
        finish()
        return
      }
      watched = control
      watchedNewID = nil
      control.addTarget(self, action: #selector(observeTouchDown(_:)), for: .touchDown)
      control.addTarget(self, action: #selector(observeTouchCancel(_:)), for: .touchCancel)
      control.addTarget(self, action: #selector(observeTouchUp(_:)), for: .touchUpInside)
      stage = 2
      setReadyText(host, "Ready for press")
    case 2:
      return
    case 3:
      guard settled(host, needImages: true) else { return }
      pressRecycledAt = CACurrentMediaTime()
      stage = 4
    default:
      guard let control = watched as? UIControl else {
        failures.append("watched press control disappeared")
        finish()
        return
      }
      // Wait for XCTest's 1.4s hold to lift and any follow-up press turn to settle.
      if CACurrentMediaTime() - touchDownAt < 1.8 { return }
      guard settled(host, needImages: false) else { return }
      let reused = watchedNewID.map { host.views[$0] === control } == true
      let picked =
        (host.views.values.first { $0.accessibilityIdentifier == "picked" } as? UILabel)?.text ?? ""
      evidence["reused"] = reused
      evidence["wasTrackingAtDown"] = pressTrackingAtDown
      evidence["touchDowns"] = touchDowns
      evidence["cancels"] = cancels
      evidence["touchUps"] = touchUps
      evidence["picked"] = picked
      evidence["newIdentifier"] = control.accessibilityIdentifier ?? ""
      evidence["recycledBeforeLift"] = pressRecycledAt - touchDownAt
      if !reused { failures.append("press control was not recycled") }
      if !pressTrackingAtDown { failures.append("control was not tracking at touchDown") }
      if cancels != 1 { failures.append("expected 1 touchCancel, saw \(cancels)") }
      if touchUps != 0 { failures.append("expected 0 touchUpInside, saw \(touchUps)") }
      if picked != "Picked -1" { failures.append("recycled touch fired action: \(picked)") }
      finish()
      setReadyText(host, "Done")
    }
  }

  // MARK: - Surface 5: Inner scroller in deceleration (real XCTest fling)

  private func tickScroll(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    switch stage {
    case 0:
      guard settled(host, needImages: true) else { return }
      stage = 1
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 33 * 32), animated: false)
    case 1:
      guard settled(host, needImages: true) else { return }
      guard
        let inner = host.views.values.first(where: { $0.accessibilityIdentifier == "inner-67" })
          as? UIScrollView
      else {
        failures.append("inner-67 missing at offset 33*32")
        finish()
        return
      }
      watched = inner
      watchedNewID = nil
      stage = 2
      setReadyText(host, "Ready for fling")
    case 2:
      guard let inner = watched as? UIScrollView else { return }
      if inner.isDecelerating && inner.contentOffset.x > 20 {
        evidence["beforeDecelerating"] = true
        evidence["beforeOffsetX"] = Double(inner.contentOffset.x)
        stage = 3
        settleTicks = 0
        scroll.setContentOffset(CGPoint(x: 0, y: 53 * 32), animated: false)
      }
    case 3:
      guard settled(host, needImages: true) else { return }
      scrollRecycledAt = CACurrentMediaTime()
      stage = 4
    default:
      guard let inner = watched as? UIScrollView else {
        failures.append("watched inner scroller disappeared")
        finish()
        return
      }
      if CACurrentMediaTime() - scrollRecycledAt < 0.5 { return }
      let reused = watchedNewID.map { host.views[$0] === inner } == true
      let nonzero = offsetsFromOldMotion.filter { $0 > 0.5 }
      evidence["reused"] = reused
      evidence["afterPairDeceleration"] = afterPairDeceleration ?? false
      evidence["finalDecelerating"] = inner.isDecelerating
      evidence["finalOffsetX"] = Double(inner.contentOffset.x)
      evidence["offsetsFromOldMotion"] = offsetsFromOldMotion
      evidence["nonzeroOffsetsFromOldMotion"] = nonzero
      evidence["newIdentifier"] = inner.accessibilityIdentifier ?? ""
      if !reused { failures.append("inner scroller was not recycled") }
      if afterPairDeceleration != false {
        failures.append(
          "inner scroller remained decelerating right after reset: \(String(describing: afterPairDeceleration))"
        )
      }
      if inner.isDecelerating { failures.append("inner scroller still decelerating after recycle") }
      if abs(inner.contentOffset.x) > 0.5 {
        failures.append("inner scroller retained offset \(inner.contentOffset.x)")
      }
      if !nonzero.isEmpty {
        failures.append("old deceleration reported nonzero offsets under new ID: \(nonzero)")
      }
      finish()
      setReadyText(host, "Done")
    }
  }

  // MARK: - A row holding a text input is rebuilt, never recycled

  private func tickField(_ host: SessionView, _ snapshot: Snapshot, _ scroll: UIScrollView) {
    guard settled(host, needImages: false) else { return }
    switch stage {
    case 0:
      stage = 1
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 30 * 32), animated: false)
    case 1:
      let fields = host.views.values.compactMap { $0 as? UITextField }
      if fields.isEmpty {
        failures.append("no mounted UITextField")
        finish()
        return
      }
      fieldsBefore = Set(fields.map(ObjectIdentifier.init))
      evidence["adoptedBefore"] = totalAdopted
      stage = 2
      settleTicks = 0
      scroll.setContentOffset(CGPoint(x: 0, y: 31 * 32), animated: false)
    default:
      let fields = host.views.values.compactMap { $0 as? UITextField }
      let made = fields.filter { !fieldsBefore.contains(ObjectIdentifier($0)) }.count
      evidence["adoptedFields"] = adoptedFields
      evidence["totalAdopted"] = totalAdopted
      evidence["fieldsMade"] = made
      if adoptedFields != 0 { failures.append("a field row was recycled: \(adoptedFields) fields") }
      if totalAdopted != 0 { failures.append("a field row's views were adopted: \(totalAdopted)") }
      if made == 0 { failures.append("the move made no field for its entering row") }
      finish()
    }
  }

  private func checkRevisions(_ host: SessionView, _ data: Data?) {
    defer { finish() }
    guard let data,
      let cases = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
      let whole = cases["whole"], let delta = cases["delta"]
    else {
      failures.append("missing paired revisions for \(check)")
      return
    }
    func revision(_ value: Any) -> Revision? {
      guard let bytes = try? JSONSerialization.data(withJSONObject: value) else { return nil }
      let raw = bytes.withUnsafeBytes {
        exact_revision_fixture($0.bindMemory(to: UInt8.self).baseAddress, $0.count)
      }
      return raw.map(Revision.init)
    }
    let mounted = SessionView(
      frame: CGRect(x: 0, y: 0, width: 200, height: 200), holding: Snapshot())
    host.addSubview(mounted)
    defer { mounted.removeFromSuperview() }
    guard let whole = revision(whole), let delta = revision(delta) else {
      failures.append("cannot decode the paired revisions for \(check)")
      return
    }
    do { try mounted.apply(whole) } catch {
      failures.append("the whole revision was refused: \(error)")
      return
    }
    if check == "blur" {
      guard let row = mounted.views[2], let before = mounted.views[4] else {
        failures.append("missing paired row or label")
        return
      }
      do { try mounted.apply(delta) } catch {
        failures.append("the paired row was refused: \(error)")
        return
      }
      guard row === mounted.views[2], let label = mounted.views[4],
        type(of: label) != type(of: before)
      else {
        failures.append("the recycled row did not replace its label")
        return
      }
      let order = row.subviews.map(\.tag)
      evidence["pairedOrder"] = order
      if order != [3, 4, 5] { failures.append("the paired row changed child order") }
      return
    }
    evidence["replacesCount"] = delta.replaces.count
    evidence["removals"] = delta.removals.count
    evidence["records"] = delta.nodes.count
    guard let before = HostStateSnapshot.capture(mounted) else {
      failures.append("no snapshot after the whole revision")
      return
    }
    var refusal = ""
    do { try mounted.apply(delta) } catch { refusal = "\(error)" }
    evidence["refusal"] = refusal
    if refusal.isEmpty { failures.append("the duplicate-record revision was accepted") }
    if HostStateSnapshot.capture(mounted) != before {
      failures.append("the refused revision moved a view")
    }
  }

  private func finish(extra: [String: Any] = [:]) {
    guard !done else { return }
    done = true
    timer?.invalidate()
    timer = nil
    var payload: [String: Any] = [
      "check": check,
      "passed": failures.isEmpty,
      "failures": failures,
      "evidence": evidence,
    ]
    for (k, v) in extra { payload[k] = v }
    do {
      try JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys, .prettyPrinted])
        .write(to: documents.appendingPathComponent("recycle.json"), options: .atomic)
    } catch {
      NSLog("row recycle report failed: %@", String(describing: error))
    }
  }
}
