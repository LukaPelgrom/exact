import UIKit
import UniformTypeIdentifiers

@MainActor
private final class LinkDrag: UIDragInteraction {
  let id: UInt32
  let generation: UInt32
  private var held: (items: NSHashTable<UIDragItem>, session: UInt64, epoch: UInt32)?

  func hold(_ items: [UIDragItem], _ scene: Snapshot) {
    let members = NSHashTable<UIDragItem>(options: [.weakMemory, .objectPointerPersonality])
    for item in items { members.add(item) }
    held = (members, scene.header.session, scene.header.generation)
  }

  func carries(_ item: UIDragItem, _ scene: Snapshot) -> Bool {
    held?.items.contains(item) == true && held?.session == scene.header.session
      && held?.epoch == scene.header.generation
      && scene.node(id)?.generation == generation
  }

  init(_ host: SessionView, _ node: ExactSceneNode) {
    id = node.node
    generation = node.generation
    super.init(delegate: host)
    isEnabled = true
  }
}

@MainActor
func bindDragLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {
  guard view is UIControl else { return }
  let current = view.interactions.first { $0 is LinkDrag } as? LinkDrag
  let binding: ExactSceneDragOffer? = node.flatMap { host.snapshot?.row($0.node, .dragoffer) }
  let sameLink = current?.id == node?.node && current?.generation == node?.generation
  if binding != nil && sameLink && current?.delegate === host { return }
  if let current { view.removeInteraction(current) }
  if let node, binding != nil { view.addInteraction(LinkDrag(host, node)) }
}

@MainActor
func linkLiftParameters(_ scene: Snapshot, _ id: UInt32, _ view: UIView) -> UIDragPreviewParameters?
{
  guard let window = view.window, let offer: ExactSceneDragOffer = scene.row(id, .dragoffer)
  else { return nil }
  let parameters = UIDragPreviewParameters()
  let style = LinkLiftStyle(offer)
  let (rect, radius) =
    style.outline(in: view.bounds, limit: window.bounds.size)
    ?? (view.bounds, view.layer.cornerRadius)
  if radius > 0 || rect != view.bounds {
    parameters.visiblePath = UIBezierPath(roundedRect: rect, cornerRadius: radius)
  }
  switch style.ground {
  case .automatic: parameters.backgroundColor = view.backgroundColor ?? .clear
  case .transparent: parameters.backgroundColor = .clear
  case .background: parameters.backgroundColor = .systemBackground
  case .grouped: parameters.backgroundColor = .systemGroupedBackground
  case .secondaryGrouped: parameters.backgroundColor = .secondarySystemGroupedBackground
  case .tertiaryGrouped: parameters.backgroundColor = .tertiarySystemGroupedBackground
  }
  return parameters
}

extension SessionView: UIDragInteractionDelegate {
  func dragInteraction(
    _ interaction: UIDragInteraction, itemsForBeginning session: UIDragSession
  ) -> [UIDragItem] {
    guard let window = interaction.view?.window else { return [] }
    return linkDragItems(interaction, at: session.location(in: window), session: session)
  }

  func dragInteraction(_ interaction: UIDragInteraction, sessionWillBegin session: UIDragSession) {
    (session.localContext as? LinkLift)?.begin()
  }

  func dragInteraction(
    _ interaction: UIDragInteraction, session: UIDragSession, didEndWith operation: UIDropOperation
  ) {
    (session.items.first?.localObject as? LocalLinkTransfer)?.end()?.finish()
    (session.localContext as? LinkLift)?.finish()
  }

  func dragInteraction(
    _ interaction: UIDragInteraction, previewForLifting item: UIDragItem, session: UIDragSession
  ) -> UITargetedDragPreview? {
    linkPreview(interaction, item)
  }

  func dragInteraction(
    _ interaction: UIDragInteraction, previewForCancelling item: UIDragItem,
    withDefault defaultPreview: UITargetedDragPreview
  ) -> UITargetedDragPreview? {
    linkPreview(interaction, item)
  }

  func linkPreview(_ interaction: UIDragInteraction, _ item: UIDragItem) -> UITargetedDragPreview? {
    guard let drag = interaction as? LinkDrag, let scene = snapshot, drag.carries(item, scene),
      let view = drag.view, views[drag.id] === view, let target = linkPreviewTarget(view),
      let parameters = linkLiftParameters(scene, drag.id, view)
    else { return nil }
    return UITargetedDragPreview(view: view, parameters: parameters, target: target)
  }

  func postLinkDrag(_ id: UInt32, _: UInt32, _ kind: SceneNativeEvent, _ scene: Snapshot) {
    guard let target = scene.nativeTarget(id) else { return }
    _ = nativeInput(target, kind)
  }

  func linkDragItems(
    _ interaction: UIDragInteraction, at point: CGPoint, session: UIDragSession? = nil,
    resources: URL? = Bundle.main.resourceURL
  ) -> [UIDragItem] {
    guard let drag = interaction as? LinkDrag,
      linkAtPoint(drag.view, point, drag.id, drag.generation) != nil, let scene = snapshot,
      let offer = LinkOffer(scene, drag.id, resources: resources)
    else { return [] }
    let items = offer.dragItems()
    guard !items.isEmpty else { return [] }
    drag.hold(items, scene)
    if let session, let lift = LinkLift(offer, self, scene, drag.id, drag.generation) {
      session.localContext = lift
    }
    return items
  }
}

extension LinkOffer {
  @MainActor func dragItems() -> [UIDragItem] {
    if files {
      return photos.map { photo in
        let provider = NSItemProvider()
        provider.suggestedName = photo.name
        provider.registerFileRepresentation(
          forTypeIdentifier: photo.type.identifier, fileOptions: [], visibility: .all
        ) { done in
          // The system copies the immutable resource for the receiver.
          done(photo.url, false, nil)
          return nil
        }
        return UIDragItem(itemProvider: provider)
      }
    }
    let provider = NSItemProvider()
    let fallback = document == nil ? html : Data()
    for type in document?.types ?? (fallback.isEmpty ? [] : [.html]) {
      provider.registerDataRepresentation(forTypeIdentifier: type.identifier, visibility: .all) {
        [document] done in
        if let document {
          DispatchQueue.global(qos: .userInitiated).async {
            let data = document.render(type)
            done(data, data == nil ? CocoaError(.fileWriteUnknown) : nil)
          }
        } else {
          done(fallback, nil)
        }
        return nil
      }
    }
    if !plain.isEmpty { provider.registerObject(plain as NSString, visibility: .all) }
    let item = UIDragItem(itemProvider: provider)
    item.localObject = localTransfer
    return [item]
  }
}
