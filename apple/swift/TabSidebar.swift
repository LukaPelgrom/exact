import UIKit

@MainActor
func sampleTabSidebar(_ host: SessionView, _ controller: UIViewController) -> UInt8 {
  guard #available(iOS 27.0, *), let window = controller.viewIfLoaded?.window,
    let tabs = controller.tabBarController, tabs.viewIfLoaded?.window === window
  else { return 0 }
  let sidebar = tabs.sidebar
  if sidebar.delegate == nil { sidebar.delegate = host }
  return sidebar.isAvailable ? 2 : 1
}

@available(iOS 27.0, *)
extension SessionView: UITabBarController.Sidebar.Delegate {
  func tabBarController(
    _ tabs: UITabBarController, sidebarAvailabilityDidChange sidebar: UITabBarController.Sidebar
  ) {
    reportTabOwners(self, tabs)
  }
}

@MainActor func reportTabOwners(_ host: SessionView, _ tabs: UITabBarController) {
  reportSearchOwners(host, in: tabs)
  reportArrangedOwners(host, in: tabs)
  for controller in host.controllers.values where controller.tabBarController === tabs {
    if let content = controller.viewIfLoaded as? SceneContent, content.window != nil {
      host.scheduleOwnerReport(content)
    }
  }
}

@inline(__always) private func reportSearchOwners(_: some UIView, in _: UITabBarController?) {}
@inline(__always) private func reportArrangedOwners(_: some UIView, in _: UITabBarController?) {}
