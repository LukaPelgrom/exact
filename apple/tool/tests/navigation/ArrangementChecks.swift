import UIKit

@main
struct ArrangementChecks {
  @MainActor static func main() {
    let prefix = "navigation-bar\0"
    let options = ArrangementSettings.decode(
      prefix + #"{"vertical-bar":"disabled","vertical-bar-compression":"prefers-tab-bar"}"#,
      prefix: prefix)
    precondition(options?.vertical == "disabled" && options?.compression == "prefers-tab-bar")
    precondition(ArrangementSettings.decode("arranged-panes\0{}", prefix: prefix) == nil)
    guard #available(iOS 27.1, *) else {
      print("Requires iOS 27.1")
      return
    }
    for properties in ["{}", #"{"pane-layout":"automatic"}"#] {
      let settings = try! JSONDecoder().decode(
        ArrangementSettings.self, from: Data(properties.utf8))
      precondition(settings.resolvedLayout == "automatic")
    }
    let page = UIViewController()
    let nav = UINavigationController(rootViewController: page)
    let item = page.navigationItem
    let primary = UIScrollView()
    let secondary = UIScrollView()
    page.view.addSubview(primary)
    page.view.addSubview(secondary)
    let bar = ArrangementBar()
    item.largeTitleDisplayMode = .never
    let initial = item.navigationBarMinimization
    func change(_ title: String, _ minimize: String, _ area: String, _ scroll: String) {
      let settings = ArrangementSettings(
        layout: "split", title: title, minimization: minimize, adjustment: area, scroll: scroll)
      bar.apply(settings, to: page, primary: primary, secondary: secondary)
    }
    change("automatic", "automatic", "automatic", "automatic")
    precondition(!nav.navigationBar.prefersLargeTitles && item.largeTitleDisplayMode == .automatic)
    change("large", "on-scroll-down", "disabled", "secondary")
    precondition(
      nav.navigationBar.prefersLargeTitles && item.largeTitleDisplayMode == .always, "large title")
    precondition(
      item.navigationBarMinimization.minimizationBehavior == .onScrollDown, "minimization")
    precondition(item.navigationBarMinimization.safeAreaAdjustment == .disabled, "safe area")
    precondition(page.contentScrollView(for: .top) === secondary, "secondary scroll")
    change("inline", "on-scroll-up", "enabled", "primary")
    precondition(item.largeTitleDisplayMode == .never)
    precondition(item.navigationBarMinimization.minimizationBehavior == .onScrollUp)
    precondition(item.navigationBarMinimization.safeAreaAdjustment == .enabled)
    precondition(page.contentScrollView(for: .top) === primary)
    change("automatic", "never", "automatic", "automatic")
    precondition(item.navigationBarMinimization.minimizationBehavior == .never)
    precondition(item.navigationBarMinimization.safeAreaAdjustment == .automatic)
    precondition(item.largeTitleDisplayMode == .automatic)
    change("large", "on-scroll-down", "disabled", "secondary")
    bar.release(page)
    precondition(item.largeTitleDisplayMode == .never && item.navigationBarMinimization == initial)
    precondition(page.contentScrollView(for: .top) !== secondary)
    change("large", "on-scroll-down", "disabled", "secondary")
    precondition(item.largeTitleDisplayMode == .always)
    precondition(item.navigationBarMinimization.safeAreaAdjustment == .disabled)
    bar.release(page)

    var custom = initial
    custom.restorationBehavior = .atScrollEdge
    item.navigationBarMinimization = custom
    page.setContentScrollView(primary, for: .top)
    for (mode, adjusts) in [("disabled", false), ("enabled", true)] {
      let data = Data(
        #"{"bar-minimization":"on-scroll-down","safe-area-adjustment":"\#(mode)"}"#.utf8)
      let options = try! JSONDecoder().decode(ArrangementSettings.self, from: data)
      options.apply(to: item)
      let native = item.navigationBarMinimization
      precondition(native.minimizationBehavior == .onScrollDown)
      precondition(native.safeAreaAdjustment == (adjusts ? .enabled : .disabled))
      precondition(native.restorationBehavior == .atScrollEdge)
      precondition(page.contentScrollView(for: .top) === primary)
      precondition(item.largeTitleDisplayMode == .never)
    }
    print("Arrangement settings passed")
  }
}
