import AppKit

@MainActor
enum MacAccountStartup {
  static func begin(in view: SessionView) {
    guard let window = view.window as? ExactWindow else { return }
    guard let id = Bundle.main.bundleIdentifier, MacAccountSigning.allows(id) else {
      let label = NSTextField(wrappingLabelWithString: macAccountSigningRemedy)
      label.frame = view.bounds.insetBy(dx: 20, dy: 20)
      label.autoresizingMask = [.width, .height]
      view.originStartupStorage = label
      view.addSubview(label)
      view.presentRefusal(macAccountSigningRemedy)
      return
    }
    let size = view.bounds.size
    let support = NSHomeDirectory() + "/Library/Application Support/" + id
    let entries = AccountOriginEntries.linked(
      record: accountOriginRecord(), support: support, appId: id,
      viewport: (Float(size.width), Float(size.height), Float(NSFont.systemFontSize)),
      measure: measurePlainTextMac)
    let host = AccountOriginHost(
      entries: entries, planPath: { Bundle.main.path(forResource: "origin", ofType: "plan") ?? "" },
      isActive: { NSApp.isActive },
      protectedData: NSApplication.didBecomeActiveNotification,
      becameActive: NSApplication.didBecomeActiveNotification)
    view.originStartupStorage = host
    host.onMount = { [weak window, weak host] raw in
      guard let window, let old = window.sessionView, !old.retired,
        let app = NSApp.delegate as? ExactMacAppDelegate, let host
      else {
        if let raw { exact_session_free(raw) }
        return
      }
      // A retired view may still own a field editor, a draft and a pending sheet.
      old.teardownForTermination()
      let next = SessionView(planData: Data(), startURL: "/", frame: old.frame)
      next.originStartupStorage = host
      next.autoresizingMask = [.width, .height]
      next.appearance = old.appearance
      window.contentView = next
      window.sessionView = next
      window.initialFirstResponder = next
      app.replacePrimarySession(next)
      next.isWindowKey = window.isKeyWindow
      if let raw { next.mountPreparedOriginSession(raw) }
    }
    host.onRefusal = { [weak window] in window?.sessionView?.presentRefusal($0) }
    host.onUpdate = { [weak window] in window?.sessionView?.take() }
    host.onAuthorize = { [weak window] url, callback, done in
      guard let current = window?.sessionView, !current.retired else { return done(1, nil) }
      accountOriginAuthorize(current, url, callback, done)
    }
    host.begin()
  }
}
