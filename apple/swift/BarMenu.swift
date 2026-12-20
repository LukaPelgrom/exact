import UIKit

// Read the current checkmarks when UIKit opens the menu. A change to a
// collection does not replace the bar button or interrupt its presentation.
@MainActor
func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? {
  guard menuTarget(host.snapshot, id) != nil else { return nil }
  let deferred = UIDeferredMenuElement.uncached { [weak host, weak item] complete in
    complete(barMenuElements(host, id, item))
  }
  return UIMenu(children: [deferred])
}

@MainActor
func barMenuElements(_ host: SessionView?, _ id: UInt32, _ item: UIBarButtonItem?)
  -> [UIMenuElement]
{
  guard let host, let item, let window = host.window,
    let (controller, button) = host.sharingBarItem(id, in: window), button === item,
    let snapshot = host.snapshot, let parent = snapshot.node(id),
    let target = menuTarget(snapshot, id), let menu = snapshot.node(target)
  else { return [] }
  let pop = snapshot.inert(menu.node) ? BarPop(host, controller) : nil
  let opening = snapshot.header
  return menuElements(host, snapshot, menu, pop: pop?.select) { [weak host, weak item] live in
    guard let host, let item, item.isEnabled, let window = host.window,
      live.header.session == opening.session, live.header.generation == opening.generation,
      host.sharingBarItem(id, in: window)?.1 === item
    else { return false }
    return live.acceptsTarget(id, generation: parent.generation) && menuTarget(live, id) == target
  }
}
