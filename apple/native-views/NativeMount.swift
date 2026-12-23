import Foundation

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

extension ExactNativeAction {
  fileprivate var scene: SceneNativeEvent {
    switch self {
    case .activate: return .activate
    case .controlchange: return .controlchange
    case .hoverenter: return .hoverenter
    case .hoverleave: return .hoverleave
    case .focus: return .focus
    case .blur: return .blur
    case .key: return .key
    case .submit: return .submit
    case .load: return .load
    case .message: return .message
    @unknown default: return .message
    }
  }
}

struct NativeViewRefusal: Error, CustomStringConvertible {
  let description: String
}

#if DEVELOPMENT
  // Error descriptions and decoding debug messages can contain prop values.
  private func nativeViewCause(_ error: Error) -> String {
    let kind: String
    let path: [CodingKey]
    switch error {
    case DecodingError.keyNotFound(let key, let context):
      kind = "keyNotFound"
      path = context.codingPath + [key]
    case DecodingError.typeMismatch(_, let context):
      kind = "typeMismatch"
      path = context.codingPath
    case DecodingError.valueNotFound(_, let context):
      kind = "valueNotFound"
      path = context.codingPath
    case DecodingError.dataCorrupted(let context):
      kind = "dataCorrupted"
      path = context.codingPath
    default:
      return String(describing: type(of: error))
    }
    var location = ""
    for key in path {
      // An integer can be a dictionary key. Only name static CodingKeys cases.
      if key.intValue == nil, String(describing: type(of: key)) == "CodingKeys",
        !(key is CustomReflectable), case let field = Mirror(reflecting: key),
        field.displayStyle == .enum, field.children.isEmpty
      {
        if !location.isEmpty { location += "." }
        location += key.stringValue
      } else {
        location += "[]"
      }
    }
    return "DecodingError.\(kind)" + (location.isEmpty ? "" : " at \(location)")
  }
#endif

// A mount can queue a delivery which in turn queues another native input.
// Keep the first turn outstanding until its successor has been scheduled.
@MainActor
func queueNativeViewTurn(
  _ host: @autoclosure () -> AppModuleHost?, _ work: @escaping @MainActor @Sendable () -> Void
) {
  #if os(macOS)
    let owner = host()
    owner?.queuedViewTurns += 1
    DispatchQueue.main.async {
      defer { owner?.queuedViewTurns -= 1 }
      work()
    }
  #else
    DispatchQueue.main.async(execute: work)
  #endif
}

@MainActor
final class NativeMount {
  private struct Attachment {
    weak var parent: ExactNativeView?
    let child: ExactNativeView
    let instance: ExactNativeInstance?
  }

  private var attachment: Attachment?
  var instance: ExactNativeInstance? { attachment?.instance }
  private weak var host: AppModuleHost?
  private var identifier: String?
  private var node: UInt32 = 0
  private var generation: UInt32 = 0
  private var tag = ""
  private var propsJSON = ""
  private var unbind: (() -> Void)?
  private(set) var nonce: UInt64 = 0
  private var pendingEvents: [() -> Void]?
  #if DEVELOPMENT
    private var reportedFailure = false
  #endif
  #if !os(macOS)
    private weak var container: UIView?
    private var savedMask: UIView.AutoresizingMask?
    private var requestedMask: UIView.AutoresizingMask = []
    private var accessoryAdopted = false

    private func applyEffectiveMask(_ parent: UIView) {
      let effective: UIView.AutoresizingMask =
        accessoryAdopted ? [.flexibleWidth, .flexibleHeight] : requestedMask
      if !effective.isEmpty {
        if savedMask == nil { savedMask = parent.autoresizingMask }
        parent.autoresizingMask = effective
        container = parent
      } else if let prior = savedMask, container === parent {
        parent.autoresizingMask = prior
        savedMask = nil
        container = nil
      }
    }

    func setAccessoryAdopted(_ adopted: Bool, on parent: UIView) {
      accessoryAdopted = adopted
      applyEffectiveMask(parent)
    }

    private func syncContainerMask(_ parent: UIView, _ mask: UIView.AutoresizingMask) {
      if let previous = container, previous !== parent, let prior = savedMask {
        previous.autoresizingMask = prior
        savedMask = nil
        container = nil
      }
      requestedMask = mask
      applyEffectiveMask(parent)
    }
  #endif

  // Widget construction and setProps can synchronously emit events. Only an
  // acknowledged mount may release those events, outside the apply stack.
  private func stage(_ host: AppModuleHost) {
    guard pendingEvents == nil else { return }
    pendingEvents = []
    let generation = nonce
    host.awaitingViews.append { [weak self] accepted in
      guard let self, self.nonce == generation else { return }
      guard accepted else {
        self.teardown()
        return
      }
      let events = self.pendingEvents ?? []
      self.pendingEvents = nil
      if !events.isEmpty {
        queueNativeViewTurn(self.host) { [weak self] in
          for send in events {
            guard self?.nonce == generation else { return }
            send()
          }
        }
      }
    }
  }

  func configure(
    owner: AnyObject, parent: ExactNativeView, node: UInt32, generation: UInt32,
    payload: String, accepted: Bool = false, deferMount: (() -> Void)? = nil,
    measure: @escaping (CGSize) -> Void = { _ in },
    deliver: @escaping (SceneNativeEvent, String) -> Void
  ) throws {
    let sep = payload.utf8.firstIndex(of: 0)
    let name = sep.map { payload[..<$0] } ?? payload[...]
    guard !name.isEmpty else {
      teardown()
      return
    }
    let jsonSlice = sep.map { payload[payload.utf8.index(after: $0)...] } ?? "{}"
    let host = AppModuleHost.owned(by: owner)
    let unchanged =
      self.host === host && self.node == node && self.generation == generation && tag == name
    if unchanged && instance != nil && jsonSlice.utf8.elementsEqual(propsJSON.utf8) { return }
    let json = String(jsonSlice)
    var props = Self.decodeProps(json)
    let identifier = props.removeValue(forKey: "@exact:id")
    if let instance, unchanged, self.identifier == identifier {
      if !accepted { stage(host) }
      do {
        try instance.setProps(props)
        #if !os(macOS)
          syncContainerMask(parent, instance.containerAutoresizingMask)
        #endif
        propsJSON = json
        return
      } catch {
        #if DEVELOPMENT
          let detail = ": \(nativeViewCause(error))"
          reportedFailure = true
        #else
          let detail = ""
        #endif
        #if os(macOS)
          teardown()
          throw NativeViewRefusal(description: "Cannot update \(name)\(detail)")
        #else
          // UIKit acknowledges this scene. Recreate the control with its new props.
          NSLog("Exact is recreating %@ after setProps failed%@", String(name), detail)
        #endif
      }
    }
    teardown()
    guard let (type, declared) = exactAppModule(String(name)),
      let factory = type.views[declared]
    else {
      throw NativeViewRefusal(description: "Register \(name) in ExactModule.views")
    }
    if !factory.firstFrame, let deferMount {
      deferMount()
      return
    }
    guard let module = host.module(type) else { return }
    if !accepted { stage(host) }
    let mine = nonce
    let events = ExactNativeEvents(
      emit: { [weak self] kind, value in
        guard let self, self.nonce == mine else { return }
        if self.pendingEvents == nil {
          deliver(kind.scene, value)
        } else {
          self.pendingEvents?.append { deliver(kind.scene, value) }
        }
      },
      onIntrinsicSize: { [weak self] size in
        guard let self, self.nonce == mine else { return }
        measure(size)
      })
    #if DEVELOPMENT
      let result = Result { try factory.create(module: module, props: props, events: events) }
      if case .failure(let error) = result, !reportedFailure {
        // Registration qualifies local tags. Their generated factories call setProps here.
        let stage = name == declared ? "creation" : "initial update"
        NSLog("Exact %@ %@ failed with %@", String(name), stage, nativeViewCause(error))
      }
      let created = try? result.get()
      reportedFailure = created == nil
    #else
      let created = try? factory.create(module: module, props: props, events: events)
    #endif
    guard let created else {
      teardown()
      presentFailure(parent)
      return
    }
    guard mine == nonce else {
      created.destroy()
      return
    }
    let child = created.view
    child.frame = parent.bounds
    #if os(macOS)
      child.autoresizingMask = [.width, .height]
    #else
      syncContainerMask(parent, created.containerAutoresizingMask)
      child.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    #endif
    parent.addSubview(child)
    self.host = host
    self.identifier = identifier
    self.node = node
    self.generation = generation
    tag = String(name)
    propsJSON = json
    attachment = Attachment(parent: parent, child: child, instance: created)
    if let identifier { unbind = host.bind(created, tag: tag, id: identifier) }
  }

  private func presentFailure(_ parent: ExactNativeView) {
    #if os(macOS)
      let label = NSTextField(labelWithString: "Native view unavailable")
      label.autoresizingMask = [.width, .height]
    #else
      let label = UILabel()
      label.text = "Native view unavailable"
      label.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    #endif
    label.frame = parent.bounds
    parent.addSubview(label)
    attachment = Attachment(parent: parent, child: label, instance: nil)
  }

  func teardown() {
    nonce &+= 1
    pendingEvents = nil
    host = nil
    identifier = nil
    unbind?()
    unbind = nil
    #if !os(macOS)
      requestedMask = []
      if let parent = container { applyEffectiveMask(parent) }
    #endif
    guard let attachment else { return }
    self.attachment = nil
    if let parent = attachment.parent, attachment.child.superview === parent {
      attachment.child.removeFromSuperview()
    }
    attachment.instance?.destroy()
  }

  private static func decodeProps(_ json: String) -> [String: String] {
    guard !json.isEmpty,
      let data = json.data(using: .utf8),
      let raw = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    else { return [:] }
    var out: [String: String] = [:]
    out.reserveCapacity(raw.count)
    for (k, v) in raw {
      if let s = v as? String {
        out[k] = s
      } else if let n = v as? NSNumber {
        if CFGetTypeID(n) == CFBooleanGetTypeID() {
          out[k] = n.boolValue ? "true" : "false"
        } else {
          out[k] = n.stringValue
        }
      } else if let bytes = try? JSONSerialization.data(
        withJSONObject: v, options: [.sortedKeys, .fragmentsAllowed])
      {
        out[k] = String(decoding: bytes, as: UTF8.self)
      }
    }
    return out
  }
}
