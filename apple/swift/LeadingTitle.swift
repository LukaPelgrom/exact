import UIKit

private final class LeadingTitleButton: ProjectedBarButton {}

// A custom title view suppresses the centered label while UIKit keeps
// the item's title for Back and the history menu.
private final class LeadingTitle: UIView {
  let previous: UIView?
  let button = LeadingTitleButton()
  let heading = UILabel()
  let subtitle = UILabel()

  init(replacing previous: UIView?) {
    self.previous = previous
    super.init(frame: .zero)
    let stack = UIStackView(arrangedSubviews: [heading, subtitle])
    stack.axis = .vertical
    stack.alignment = .leading
    heading.accessibilityTraits.insert(.header)
    heading.adjustsFontForContentSizeCategory = true
    subtitle.adjustsFontForContentSizeCategory = true
    subtitle.font = .preferredFont(forTextStyle: .caption1)
    subtitle.textColor = .secondaryLabel
    subtitle.isHidden = true
    button.customView = stack
    if #available(iOS 26, *) { button.hidesSharedBackground = true }
  }

  required init?(coder: NSCoder) { nil }
}

@MainActor
func prepareLeadingTitle(_ controller: UIViewController, _ row: ExactSceneChrome?) {
  let item = controller.navigationItem
  let current = item.titleView as? LeadingTitle
  guard row?.title_mode == 2 else {
    if let current { item.titleView = current.previous }
    return
  }
  let title = current ?? LeadingTitle(replacing: item.titleView)
  if current == nil {
    item.titleView = title
    updateLeadingTitleFont(item)
  }
  title.heading.text = item.title
}

@MainActor
func updateLeadingTitleFont(_ item: UINavigationItem) {
  guard let title = item.titleView as? LeadingTitle else { return }
  title.heading.font =
    item.standardAppearance?.titleTextAttributes[.font] as? UIFont
    ?? .preferredFont(forTextStyle: .headline)
}

@MainActor
func leadingTitleItem(_ item: UINavigationItem) -> (button: UIBarButtonItem?, changed: Bool) {
  let title = item.titleView as? LeadingTitle
  let mounted = item.leftBarButtonItems?.first { $0 is LeadingTitleButton }
  return (title?.button, mounted !== title?.button)
}

@MainActor
func leadingSubtitle(_ item: UINavigationItem, _ value: String?) -> Bool {
  guard let title = item.titleView as? LeadingTitle else { return false }
  title.subtitle.text = value
  title.subtitle.isHidden = value == nil
  return true
}

// The panes can take or release the bar after the route has projected its heading.
@MainActor
func syncArrangementTitle(_ host: SessionView, _ c: UIViewController, _ node: UInt32) {
  let leading = host.chrome(node)?.title_mode == 2 && !arrangementOwnsBar(host, c)
  guard leading != (c.navigationItem.titleView is LeadingTitle),
    let scene = host.snapshot, let bar = c.navigationController?.navigationBar
  else {
    syncBlankLargeTitle(host, c, node)
    return
  }
  let row = host.projectChromeTitle(c, node, in: scene, on: bar)
  host.applyChromeBarItems(c, routeNode: node, chrome: row, in: scene)
  host.notifyNavigationObservers(c)
}
