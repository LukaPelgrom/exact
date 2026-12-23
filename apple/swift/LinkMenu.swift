import UIKit

@MainActor
final class LinkMenu: UIContextMenuInteraction {
  // Two different links can produce identical visible actions. The menu
  // opened last owns those actions even when neither aim changed a row.
  private static let token = NSObject()

  let id: UInt32
  let generation: UInt32

  init(_ host: SessionView, _ node: ExactSceneNode) {
    id = node.node
    generation = node.generation
    super.init(delegate: host)
  }

  // UIKit can defer the provider past a new opening or a recycled link.
  // Capture its identity at configuration, then use the same check before
  // lifting the link, posting the context action and using the menu.
  typealias Provider = (@escaping ([UIMenuElement]) -> Void) -> Void

  // The identifier stays with this opening when UIKit copies it.
  final class PreviewID: NSObject, NSCopying {
    let matches: @MainActor (LinkMenu, Snapshot) -> Bool

    init(_ matches: @escaping @MainActor (LinkMenu, Snapshot) -> Bool) {
      self.matches = matches
    }

    func copy(with zone: NSZone? = nil) -> Any { self }
  }

  func opening(_ host: SessionView) -> (id: PreviewID, provider: Provider)? {
    guard let scene = host.snapshot, let menu = source(host) else { return nil }
    let before = scene.header
    let destination = scene.hrefValue(id)
    let opening = NSObject()
    let key = Unmanaged.passUnretained(Self.token).toOpaque()
    objc_setAssociatedObject(host, key, opening, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    let valid: @MainActor (Snapshot) -> Bool = { [weak host, weak self, weak opening] live in
      guard opening != nil, let host, let self, let root = self.source(host) else { return false }
      return before.session == live.header.session && before.generation == live.header.generation
        && live.hrefValue(self.id) == destination && root.node == menu.node
        && root.generation == menu.generation
    }
    let provider: Provider = { [weak host, weak self] complete in
      guard let host, let self, let current = host.snapshot, host.acknowledgement == nil,
        valid(current), let target = current.nativeTarget(self.id),
        host.postNativeInput(target, .contextmenu)
      else { return complete([]) }
      // A repeated aim may succeed without changing any row.
      host.runPosted(shown: true, immediately: host.canResolveMenuNow) { [weak host] delivered in
        guard delivered, let host, let applied = host.snapshot, valid(applied) else {
          return complete([])
        }
        complete(menuElements(host, applied, menu, valid: valid))
      }
    }
    let preview = PreviewID { [weak self] link, scene in link === self && valid(scene) }
    return (preview, provider)
  }

  // A deferred placeholder changes the size of the menu during the lift.
  // Only use one while a previous input is still in flight.
  static func menu(_ host: SessionView, _ provider: @escaping Provider) -> UIMenu? {
    guard host.canResolveMenuNow else {
      return UIMenu(children: [UIDeferredMenuElement(provider)])
    }
    var items: [UIMenuElement] = []
    provider { items = $0 }
    return items.isEmpty ? nil : UIMenu(children: items)
  }

  private func source(_ host: SessionView) -> ExactSceneNode? {
    guard let control = view as? UIControl, control.window != nil, control.isEnabled,
      host.views[id] === control, let snapshot = host.snapshot,
      snapshot.acceptsTarget(id, generation: generation),
      let binding: ExactSceneContextMenu = snapshot.row(id, .contextmenu)
    else { return nil }
    return snapshot.node(binding.target)
  }
}

@MainActor
func bindLinkMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {
  guard view is UIControl else { return }
  let current = view.interactions.first { $0 is LinkMenu } as? LinkMenu
  let binding: ExactSceneContextMenu? = node.flatMap { host.snapshot?.row($0.node, .contextmenu) }
  let sameLink = current?.id == node?.node && current?.generation == node?.generation
  if binding != nil && sameLink && current?.delegate === host { return }
  if let current { view.removeInteraction(current) }
  if let node, binding != nil { view.addInteraction(LinkMenu(host, node)) }
}

extension SessionView: UIContextMenuInteractionDelegate {
  fileprivate var canResolveMenuNow: Bool {
    #if FIELD
      postedRuns == 0
    #else
      true
    #endif
  }

  func contextMenuInteraction(
    _ interaction: UIContextMenuInteraction, configuration: UIContextMenuConfiguration,
    highlightPreviewForItemWithIdentifier identifier: NSCopying
  ) -> UITargetedPreview? {
    guard let link = interaction as? LinkMenu, let scene = snapshot,
      let preview = configuration.identifier as? LinkMenu.PreviewID, preview.matches(link, scene),
      let view = link.view, let target = linkPreviewTarget(view)
    else { return nil }
    let parameters: UIPreviewParameters
    if let lift = linkLiftParameters(scene, link.id, view) {
      parameters = lift
    } else {
      parameters = UIPreviewParameters()
      parameters.backgroundColor = .clear
    }
    return UITargetedPreview(view: view, parameters: parameters, target: target)
  }

  func contextMenuInteraction(
    _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
  ) -> UIContextMenuConfiguration? {
    guard let opening = (interaction as? LinkMenu)?.opening(self) else { return nil }
    return UIContextMenuConfiguration(identifier: opening.id, previewProvider: nil) {
      [weak self] _ in
      guard let self else { return nil }
      return LinkMenu.menu(self, opening.provider)
    }
  }
}
