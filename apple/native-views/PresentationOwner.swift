import UIKit

extension SessionView {
  func presentationOrigin(_ node: UInt32, _ generation: UInt32) -> (Bool) -> UIViewController? {
    typealias Mount = (node: UInt32, generation: UInt32)
    var path: [Mount] = []
    let owner = presentationOwner(node, starting: false) { path.append(($0, $1)) }
    guard path.first?.generation == generation else { return { _ in nil } }

    // The pending state can replace the button and its row. Once the picker
    // starts, losing the selected mount must retire it, even on the same page.
    var bound: Mount?
    return { [weak self, weak owner] starting in
      guard let self, let owner, let scene = self.snapshot else { return nil }
      func live(_ mount: Mount) -> Bool {
        scene.node(mount.node)?.generation == mount.generation
      }
      if starting && bound == nil { bound = path.first(where: live) }
      guard let bound, live(bound), !starting || !scene.inert(bound.node),
        self.presentationOwner(bound.node, starting: starting) === owner
      else { return nil }
      return owner
    }
  }

  private func presentationOwner(
    _ node: UInt32, starting: Bool, capture: ((UInt32, UInt32) -> Void)? = nil
  ) -> UIViewController? {
    guard let snapshot else { return nil }
    var at = Int64(node)
    while let id = UInt32(exactly: at) {
      if let capture {
        guard let row = snapshot.node(id) else { return nil }
        capture(id, row.generation)
      }
      if let resolve = dialogPresentationOwner(self, id) { return resolve() }
      if let entry = entryByNode[id] { return routePresentationOwner(self, entry, starting) }
      at = snapshot.parent(id)
    }
    return sequence(first: self as UIResponder, next: \.next).first { $0 is UIViewController }
      as? UIViewController
  }
}

@MainActor private func dialogPresentationOwner(_: some UIView, _: UInt32)
  -> (() -> UIViewController?)?
{ nil }
@MainActor private func routePresentationOwner(_: some UIView, _: ExactSceneEntry, _: Bool)
  -> UIViewController?
{ nil }
