import UIKit

@MainActor func renewNearbyImagesHook(_ view: SessionView) {
  view.imageLoader.landing = nil
  view.renewNearbyImages()
}

@MainActor func startNearbyImagesHook(_ view: SessionView, _ scroll: UIScrollView, _ delta: Double)
{
  let port = scroll.bounds
  let separate = abs(delta) >= port.height + 2 * ImagePriority.overscan
  view.imageLoader.landing = separate && !view.imageLoader.flights.isEmpty ? scroll : nil
  view.imageLoader.landingBounds = port
  view.startNearbyImages(scroll, delta)
}

extension SessionView {
  // A publication can retire a list or replace its data without another scroll callback.
  func renewNearbyImages() {
    guard !imageLoader.nearby.isEmpty else { return }
    guard let last = imageLoader.lastLookahead, let scroll = views[last.list] as? UIScrollView
    else {
      return imageLoader.clearNearbyImages()
    }
    startNearbyImages(scroll, last.forward ? 1 : -1, retainOnly: true)
  }

  func startNearbyImages(_ scroll: UIScrollView, _ delta: Double, retainOnly: Bool = false) {
    guard !imageLoader.nearby.exhausted, let slow = imageLoader.slowSite else { return }
    guard let session, let snapshot else { return imageLoader.clearNearbyImages() }
    let list = UInt32(clamping: scroll.tag)
    let revision = snapshot.header.revision
    imageLoader.scanNearby(
      list: list, revision: revision, delta: delta, height: scroll.bounds.height,
      retainOnly: retainOnly, slow: slow
    ) { host, forward in
      for (id, item) in views {
        guard let photo = item as? SceneImageView, !photo.isHidden,
          photo.bounds.width >= scroll.bounds.width / 2,
          photo.bounds.height >= scroll.bounds.height / 6,
          photo.isDescendant(of: scroll),
          photo.convert(photo.bounds, to: scroll).intersects(scroll.bounds),
          let spec = photo.nearbySpec, spec.url.host == host, let node = snapshot.node(id)
        else { continue }
        var target = ExactSceneTarget(revision: revision, node: id, generation: node.generation)
        var sources = [String]()
        withUnsafeMutablePointer(to: &sources) { context in
          exact_images_ahead(session, list, &target, forward, context) { opaque, bytes, count in
            guard let bytes, let opaque else { return }
            opaque.assumingMemoryBound(to: [String].self).pointee.append(
              String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self))
          }
        }
        if !sources.isEmpty { return (spec, sources) }
      }
      return nil
    }
  }
}
