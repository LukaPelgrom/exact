import UIKit

/// Only selected when a grouped section can pin. Its section stays in the native
/// hierarchy, so moving the header also moves its label and accessibility frame.
class SectionScroll: SectionScrollBase {
  private struct Header: SectionHeading {
    weak var view: UIView?
    weak var paint: CALayer?
    let natural: CGFloat
    let limit: CGFloat
    let local: CGFloat

    func move(to edge: CGFloat) {
      guard let view else { return }
      let y = local + min(max(0, edge - natural), limit)
      if view.center.y != y { view.center.y = y }
      if let paint, paint.position.y != y { paint.position.y = y }
    }
  }

  private var headers: [Header] = []
  private var pinned: Range<Int>?
  fileprivate var topCredit: CGFloat = 0

  fileprivate var hasHeaders: Bool { !headers.isEmpty }

  fileprivate func bindHeaders(_ host: SessionView, _ snapshot: Snapshot) {
    let owner = UInt32(tag)
    var next: [Header] = []
    for section in snapshot.children(owner) {
      guard let id = snapshot.firstChild(section),
        let header = snapshot.node(id), header.flags & SceneFlag.stickyTopHeader != 0,
        let container = snapshot.node(section), let view = host.views[id],
        let parent = host.views[section], parent.superview === self, view.superview === parent
      else { continue }
      let slot = header.frame
      let paint = host.independentPaint(id)
      if snapshot.row(id, .paint) as ExactScenePaint? == nil {
        view.layer.backgroundColor = host.layers[owner]?.backgroundColor ?? layer.backgroundColor
      }
      let front = parent.subviews.lazy.filter { $0 !== view }.map { $0.layer.zPosition }.max() ?? 0
      view.layer.zPosition = front + 1
      paint?.zPosition = view.layer.zPosition
      next.append(
        Header(
          view: view, paint: paint, natural: container.frame.minY + slot.minY,
          limit: max(0, container.frame.height - slot.maxY), local: slot.midY))
    }
    headers = next.sorted { $0.natural < $1.natural }
    pinned = nil
    positionHeaders()
  }

  // A drag can change the content offset before the next layout pass.
  override var bounds: CGRect {
    didSet {
      if oldValue.minY != bounds.minY { positionHeaders() }
    }
  }

  override func adjustedContentInsetDidChange() {
    super.adjustedContentInsetDidChange()
    positionHeaders()
  }

  fileprivate func positionHeaders() {
    guard !headers.isEmpty else { return }
    let edge = bounds.minY + adjustedContentInset.top + topCredit
    pinned = headers.pinSections(clipTop: bounds.minY, edge: edge, previous: pinned)
  }
}

@MainActor func setHeaderCredit(_ scroll: UIScrollView, _ amount: CGFloat) {
  guard let list = scroll as? SectionScroll, list.topCredit != amount else { return }
  list.topCredit = amount
  list.positionHeaders()
}

// A colour refresh repaints layers in arbitrary order. Read the owner’s ground
// after the last paint, when the header and the list agree on the appearance.
func refreshHeaderGrounds(_ host: SessionView) {
  guard let snapshot = host.snapshot else { return }
  for case let scroll as SectionScroll in host.views.values where scroll.hasHeaders {
    scroll.bindHeaders(host, snapshot)
  }
}

func applySectionHeaders(
  _ host: SessionView, _ snapshot: Snapshot, _ owners: Set<UInt32>, _ touched: Set<UInt32>
) {
  var changed = owners
  for id in touched {
    if let scroll = host.views[id] as? SectionScroll, scroll.hasHeaders {
      changed.insert(id)
    } else if snapshot.node(id).map({ $0.flags & SceneFlag.stickyTopHeader != 0 }) == true,
      let scroll = host.views[id]?.superview?.superview as? SectionScroll
    {
      changed.insert(UInt32(scroll.tag))
    }
  }
  for id in changed {
    (host.views[id] as? SectionScroll)?.bindHeaders(host, snapshot)
  }
}
