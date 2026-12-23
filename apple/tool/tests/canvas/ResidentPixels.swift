import UIKit

final class ResidentCanvasPixels {
  private weak var host: SessionView?
  private let url: URL?
  private let tiles: Int?
  private let layout: Bool
  private let callColour: Bool
  private let imageCanvas: Bool
  private let fieldFocus: Bool
  private let fieldInput: Bool
  private let fieldChange: Bool
  private let unfocusedChange: Bool
  private let undrawn: Bool
  private let traitScale: Double?
  private let measure: Int?
  private let failed: String?
  private let checkLimit: Bool
  private let recoverWhole: Bool
  private let allocation: CanvasView.AllocationSeed?
  private let scan: Bool
  private var baseline: [String: Double] = [:]
  private var retained: [NSDictionary] = []
  private var phase = "mount"
  private var rows: [String: [String: Any]] = [:]
  private var scheduled = false
  private var seeded = false
  #if CLOCK
    private var savedWake: (() -> Void)?
    private var wakeDeadline: Double?
    private var firstTimer: DispatchSourceTimer?

    func captureWake(_ handler: @escaping () -> Void) {
      if phase == "arm-wake" { savedWake = handler }
    }
  #endif
  #if CANVAS_FIELD_EVENTS
    private var fieldOrigin: NativeTarget?
    private var fieldBefore: (turns: Int, revision: UInt64)?
    private var inputTurns: Int?

    private func fieldTurns(_ session: UnsafeMutableRawPointer) -> Int? {
      let bytes = Array(#"{"inspect":true}"#.utf8)
      let read = bytes.withUnsafeBufferPointer { bytes in
        stringBytes { exact_session_drive(session, bytes.baseAddress, bytes.count, $0) }
      }
      let record = (try? JSONSerialization.jsonObject(with: Data(read.utf8))) as? [String: Any]
      return (record?["turns"] as? [[String: Any]])?.count
    }
  #endif
  #if IMAGES
    private var firstImageRevision: UInt64 = 0
    private var firstImagePaintedPixels = 0
    #if RESIDENT
      private var exercisedDeferredOpen = false

      func exerciseDeferredOpen() {
        guard imageCanvas, !exercisedDeferredOpen, let host else { return }
        exercisedDeferredOpen = true
        DispatchQueue.main.async { [weak host] in host?.runPosted() }
      }
    #endif

    func acknowledgedImageMount() {
      guard imageCanvas, firstImageRevision == 0, let host, let snapshot = host.snapshot,
        host.views.values.contains(where: { $0 is SceneImageView })
      else { return }
      firstImageRevision = snapshot.header.revision
      if let layer = canvas("drawing", host)?.drawing {
        firstImagePaintedPixels = pixels(layer)["paintedPixels"] as? Int ?? 0
      }
    }
  #endif

  init(_ host: SessionView) {
    self.host = host
    let marker = Bundle.main.url(
      forResource: "canvas-witness", withExtension: "json", subdirectory: "assets")
    url = marker.map { _ in
      FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("canvas-resident.json")
    }
    let options = marker.flatMap { try? Data(contentsOf: $0) }
      .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    tiles = options?["tiles"] as? Int
    layout = options?["layout"] as? Bool ?? false
    callColour = options?["callColour"] as? Bool ?? false
    imageCanvas = options?["imageCanvas"] as? Bool ?? false
    fieldFocus = options?["fieldFocus"] as? Bool ?? false
    fieldInput = options?["fieldInput"] as? Bool ?? false
    fieldChange = options?["fieldChange"] as? Bool ?? false
    unfocusedChange = options?["unfocusedChange"] as? Bool ?? false
    undrawn = options?["undrawn"] as? Bool ?? false
    traitScale = options?["traitScale"] as? Double
    measure = options?["measure"] as? Int
    failed = options?["failed"] as? String
    checkLimit = options?["limit"] as? Bool ?? false
    recoverWhole = options?["recoverWhole"] as? Bool ?? false
    switch options?["allocation"] as? String {
    case "fail": allocation = .fail
    case "drop-previous": allocation = .dropPrevious
    default: allocation = nil
    }
    scan = options?["scan"] as? Bool ?? false
  }

  func prepareTraitsOnMount() {
    if #available(iOS 17.0, *), let traitScale, let host {
      host.traitOverrides.displayScale = CGFloat(traitScale)
    }
  }

  func refuseNextDrawing(_ revision: Revision) -> Bool {
    if allocation != nil { return false }
    guard url != nil, measure == nil, phase == "press", !seeded, revision.header.whole == 0,
      revision.header.tables == 0
    else { return false }
    seeded = true
    return true
  }

  func refused(_ error: Error) {
    if recoverWhole, let host {
      guard rows["refusal"] == nil else {
        return finish("a refused whole frame was published again without a new input")
      }
      rows["refusal"] = ["reason": String(describing: error)]
      #if !RESIDENT
        DispatchQueue.main.async { [weak host] in host?.open("/good") }
      #endif
      return
    }
    guard seeded, rows["refused"] == nil, let host, let view = canvas("drawing", host) else {
      return
    }
    rows["refused"] = pixels(view.drawing).merging(["reason": String(describing: error)]) {
      _, new in new
    }
  }

  func published() {
    guard url != nil, phase != "done", !scheduled else { return }
    scheduled = true
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
      guard let self else { return }
      self.scheduled = false
      self.sample()
    }
  }

  private func sample() {
    guard let host, let window = host.window else { return }
    #if CLOCK
      if CommandLine.arguments.contains("--check-retired-canvas-wake")
        || CommandLine.arguments.contains("--check-same-deadline-canvas-wake")
      {
        sampleWake(host, window)
        return
      }
    #endif
    if recoverWhole {
      guard rows["refusal"] != nil, host.failure == nil,
        host.views.values.contains(where: {
          ($0 as? UILabel)?.text == "Recovered" && $0.window != nil
        })
      else { return }
      rows["recovered"] = ["text": "Recovered"]
      finish(nil)
      return
    }
    #if IMAGES
      if imageCanvas {
        guard host.acknowledgement == nil, let snapshot = host.snapshot, let session = host.session,
          let image = find("picture", session),
          let view = host.views[image] as? SceneImageView, let node = snapshot.node(image),
          let drawingID = find("drawing", session),
          let rectangle = canvas("drawing", host)?.drawing,
          let paint: ExactScenePaint = snapshot.row(drawingID, .paint),
          let ground = host.layers[drawingID]?.backgroundColor
        else { return }
        var witness = pixels(rectangle)
        var red: CGFloat = 0
        var green: CGFloat = 0
        var blue: CGFloat = 0
        var alpha: CGFloat = 0
        guard UIColor(cgColor: ground).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        else { return }
        witness["mapGround"] = (red * 255).rounded()
        witness["mapPaint"] = [paint.background_light, paint.background_dark]
        witness["dark"] = host.traitCollection.userInterfaceStyle == .dark
        guard witness["paintedPixels"] as? Int ?? 0 > 0, view.image != nil, node.height > 0 else {
          return
        }
        witness["revision"] = snapshot.header.revision
        witness["imageRevision"] =
          host.currentImageSource(snapshot, image) == "assets/picture.png"
          ? snapshot.header.revision : 0
        witness["imageHeight"] = node.height
        witness["imageLoaded"] = view.image != nil
        #if DEVELOPMENT
          witness["imageDecodedOnMain"] = view.readback()["decodeMain"]
        #endif
        #if RESIDENT
          witness["exercisedDeferredOpen"] = exercisedDeferredOpen
        #endif
        witness["firstImageRevision"] = firstImageRevision
        witness["firstImagePaintedPixels"] = firstImagePaintedPixels
        phase = "done"
        write(witness)
        return
      }
    #endif
    #if CANVAS_FIELD_EVENTS && FIELD
      if fieldChange || unfocusedChange {
        sampleFieldChange(host)
        return
      }
      if fieldInput {
        guard let session = host.session,
          let id = find("field", session), let field = host.views[id] as? UITextField,
          let status = find("status", session), let label = host.views[status] as? UILabel,
          let drawing = canvas("drawing", host), !drawing.drawing.bounds.isEmpty
        else { return }
        guard host.postedRuns == 0, host.acknowledgement == nil else {
          published()
          return
        }
        guard let turns = fieldTurns(session) else { return finish("missing Canvas turn record") }
        switch phase {
        case "mount":
          inputTurns = turns
          guard field.becomeFirstResponder() else { return finish("UIKit refused first responder") }
          let end = field.endOfDocument
          field.selectedTextRange = field.textRange(from: end, to: end)
          phase = "field-edit"
          field.insertText("B")
          published()
        case "field-edit":
          guard label.text == "AB:0", turns == inputTurns.map({ $0 + 1 }) else {
            return finish("Canvas edit did not settle: \(label.text ?? "")")
          }
          rows["edit"] = ["text": label.text ?? "", "turns": 1]
          phase = "field-press"
          press("tap", host, window)
          published()
        case "field-press":
          guard label.text == "AB:1", turns == inputTurns.map({ $0 + 2 }) else {
            return finish("Canvas press did not settle: \(label.text ?? "")")
          }
          rows["press"] = ["text": label.text ?? "", "turns": 1]
          finish(nil)
        default: break
        }
        return
      }
    #endif
    if fieldFocus {
      guard let session = host.session,
        let id = find("field", session), let field = host.views[id] as? UITextField,
        let status = find("status", session), let label = host.views[status] as? UILabel,
        let input = find("input-status", session), let inputLabel = host.views[input] as? UILabel,
        let drawing = canvas("drawing", host), !drawing.drawing.bounds.isEmpty
      else { return }
      switch phase {
      case "mount":
        #if CANVAS_FIELD_EVENTS
          fieldOrigin = host.snapshot?.nativeTarget(id)
        #endif
        guard field.becomeFirstResponder() else { return finish("UIKit refused first responder") }
        phase = "focus"
        published()
      case "focus":
        rows["focus"] = ["text": label.text ?? "", "firstResponder": field.isFirstResponder]
        guard field.resignFirstResponder() else { return finish("UIKit retained first responder") }
        phase = "blur"
        published()
      case "blur":
        rows["blur"] = ["text": label.text ?? "", "firstResponder": field.isFirstResponder]
        #if CANVAS_FIELD_EVENTS
          guard let origin = fieldOrigin, let revision = host.snapshot?.header.revision,
            origin.target.revision < revision, let turns = fieldTurns(session)
          else {
            return finish("field witness needs a replaced publication and its held callback")
          }
          fieldBefore = (turns, revision)
          host.nativeInput(origin, .focus)
          phase = "stale-field"
          published()
        #endif
      case "stale-field":
        #if CANVAS_FIELD_EVENTS
          guard let before = fieldBefore, let revision = host.snapshot?.header.revision,
            let turns = fieldTurns(session)
          else { return finish("field witness lost the turn record") }
          rows["stale"] = [
            "text": label.text ?? "", "firstResponder": field.isFirstResponder,
            "turns": turns - before.turns, "publications": revision - before.revision,
          ]
        #endif
        guard let id = find("field-press", session), let button = host.views[id] as? UIButton else {
          return finish("field witness needs a mounted button")
        }
        button.sendActions(for: .touchUpInside)
        phase = "field-press"
        published()
      case "field-press":
        rows["press"] = ["text": inputLabel.text ?? ""]
        field.text = "Palo"
        field.sendActions(for: .editingChanged)
        phase = "field-edit"
        published()
      case "field-edit":
        rows["edit"] = ["text": inputLabel.text ?? ""]
        #if DEVELOPMENT
          host.seedOverride = "field-drops-authored-focus"
          guard field.becomeFirstResponder() else {
            return finish("UIKit refused seeded first responder")
          }
          phase = "seed"
          published()
        #else
          phase = "field-deadline"
        #endif
      case "field-deadline":
        guard inputLabel.text == "settled" else { return }
        rows["deadline"] = ["text": "settled"]
        finish(nil)
      case "seed":
        #if DEVELOPMENT
          rows["seed"] = ["text": label.text ?? "", "firstResponder": field.isFirstResponder]
          host.seedOverride = nil
        #endif
        finish(nil)
      default: break
      }
      return
    }
    if callColour || undrawn {
      guard let drawing = canvas("drawing", host)?.drawing else { return }
      let row = pixels(drawing)
      guard row["paintedPixels"] as? Int ?? 0 > 0 else { return }
      if undrawn {
        guard let surface = canvas("undrawn", host), let session = host.session,
          let id = find("surface-child", session), let child = host.views[id]
        else { return }
        var witness = row
        witness["surface"] = container(surface, child)
        let originalColour = surface.backgroundColor
        surface.backgroundColor = .magenta
        witness["paintSeed"] = container(surface, child)
        surface.backgroundColor = originalColour
        let originalFrame = child.frame
        child.frame.origin.x += 16
        witness["layoutSeed"] = container(surface, child)
        child.frame = originalFrame
        phase = "done"
        write(witness)
      } else {
        write(row)
      }
      return
    }
    if let tiles {
      let views = (0..<tiles).compactMap { canvas("tile-\($0)", host)?.drawing }
      guard views.count == tiles, views.allSatisfy({ !$0.bounds.isEmpty }) else { return }
      if layout {
        sampleLayout(host, window, views)
        return
      }
      phase = "done"
      write(["tiles": views.map(pixels)])
      return
    }
    if checkLimit {
      guard let view = canvas("oversized", host),
        view.drawerFailure != nil || !view.drawing.bounds.isEmpty
      else { return }
      rows["limit"] = pixels(view.drawing).merging(["failure": view.drawerFailure ?? ""]) {
        _, new in new
      }
      finish(nil)
      return
    }
    if let failed {
      guard let view = canvas(failed, host), let error = view.drawerFailure else { return }
      rows["failed"] = pixels(view.drawing).merging(["failure": error]) { _, new in new }
      finish(nil)
      return
    }
    if let measure {
      sampleWork(host, window, measure)
      return
    }
    guard let first = canvas("drawing", host), let broken = canvas("broken", host),
      !first.drawing.bounds.isEmpty
    else { return }
    let actual = pixels(first.drawing)
    let width = actual["width"] as? Int
    let color = actual["fill"] as? [Int]
    if let allocation {
      switch phase {
      case "mount":
        guard width == 36, broken.drawerFailure != nil else { return }
        rows["mount"] = actual
        first.drawing.allocationSeed = allocation
        phase = "press"
        press("change", host, window)
      case "press":
        guard let failure = first.drawerFailure else { return }
        rows["allocation"] = actual.merging(["failure": failure]) { _, new in new }
        finish(nil)
      default: break
      }
      return
    }
    switch phase {
    case "mount":
      guard width == 36, broken.drawerFailure != nil else { return }
      rows["mount"] = actual
      rows["broken"] = pixels(broken.drawing).merging(["failure": broken.drawerFailure!]) {
        _, new in new
      }
      phase = "press"
      press("change", host, window)
    case "press":
      guard width == 62, color == [32, 80, 208] else { return }
      rows["press"] = actual
      phase = "rotation"
      guard let scene = window.windowScene else { return finish("canvas has no window scene") }
      scene.requestGeometryUpdate(
        .iOS(
          interfaceOrientations: scene.interfaceOrientation.isLandscape
            ? .portrait : .landscapeRight)
      ) { [weak self] error in
        self?.finish(error.localizedDescription)
      }
    case "rotation":
      guard width == 62, (actual["boxWidth"] as? Int) != rows["press"]?["boxWidth"] as? Int else {
        return
      }
      rows["rotation"] = actual
      phase = "dark"
      window.overrideUserInterfaceStyle = .dark
    case "dark":
      guard width == 62, color == [32, 176, 96] else { return }
      rows["dark"] = actual
      finish(nil)
    default: break
    }
  }

  #if CLOCK
    private func sampleWake(_ host: SessionView, _ window: UIWindow) {
      func turns(_ session: UnsafeMutableRawPointer) -> [[String: Any]]? {
        let command = Array(#"{"inspect":true}"#.utf8)
        let text = command.withUnsafeBufferPointer { bytes in
          stringBytes { exact_session_drive(session, bytes.baseAddress, bytes.count, $0) }
        }
        let record = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any]
        return record?["turns"] as? [[String: Any]]
      }
      func reading(_ turns: [[String: Any]]) -> (clockTurns: Int, fired: Bool) {
        let clockTurns = turns.filter {
          let cause = $0["cause"] as? [String: Any]
          return cause?["ClockFired"] != nil || (cause?["Event"] as? [String: Any])?["Clock"] != nil
        }.count
        let fired = turns.contains {
          ($0["writes"] as? [[String: Any]])?.contains {
            $0["slot"] as? String == "fired" && $0["value"] as? String == "true"
          } == true
        }
        return (clockTurns, fired)
      }
      guard phase == "replacement-wake" || host.acknowledgement == nil else {
        published()
        return
      }
      switch phase {
      case "mount":
        if CommandLine.arguments.contains("--check-same-deadline-canvas-wake") {
          guard let session = host.session, exact_session_live_clock(session, { 1_000_000_000_000 })
          else {
            return finish("the Canvas fixture could not lend its fixed clock")
          }
        }
        phase = "arm-wake"
        press("arm-timer", host, window)
        published()
      case "arm-wake":
        guard let savedWake, let due = host.wake.armedAt, due > hostNow(), host.wake.wakes == 0,
          let parent = host.superview
        else { return finish("the first Canvas session did not arm a future wake") }
        if CommandLine.arguments.contains("--check-same-deadline-canvas-wake") {
          firstTimer = host.wake.timer
          wakeDeadline = due
          phase = "same-deadline-wake"
          press("replace-arm", host, window)
          published()
          return
        }
        phase = "replacement-wake"
        host.dispose()
        guard !host.wake.live else {
          return finish("disposing Canvas kept the previous session's clock")
        }
        host.removeFromSuperview()
        parent.addSubview(host)
        host.open("/replacement")
        guard host.wake.live, let session = host.session, let next = host.wake.armedAt,
          let before = turns(session), reading(before) == (0, false)
        else {
          return finish(
            "the replacement Canvas session did not arm an unfired timer on the host clock")
        }
        let delay = next - hostNow()
        guard delay <= 100 else {
          return finish("the replacement Canvas timer was not due within its fixture interval")
        }
        // Keep the main queue here until the one-millisecond timer is due.
        if delay > 0 { Thread.sleep(forTimeInterval: delay / 1_000) }
        guard next <= hostNow() else {
          return finish("the replacement Canvas timer is still in the future")
        }
        savedWake()
        guard let after = turns(session) else {
          return finish("the replacement lost its turn record")
        }
        let stale = reading(after)
        rows["staleWake"] = [
          "intervals": host.wake.wakes, "clockTurns": stale.clockTurns, "fired": stale.fired,
        ]
        guard host.wake.wakes == 0, stale == (0, false), after.count == before.count else {
          return finish("the retired Canvas wake posted a clock interval to the replacement")
        }
        wakeDeadline = hostNow() + 3_000
        published()
      case "same-deadline-wake":
        guard let session = host.session, let savedWake, let due = wakeDeadline,
          host.wake.armedAt == due, let before = turns(session), reading(before) == (0, false),
          host.views.values.contains(where: { ($0 as? UILabel)?.text == "Replaced" })
        else {
          return finish("the Canvas replacement did not publish at the same deadline")
        }
        savedWake()
        guard let after = turns(session) else {
          return finish("the Canvas session lost its turn record")
        }
        let stale = reading(after)
        rows["staleWake"] = [
          "intervals": host.wake.wakes, "clockTurns": stale.clockTurns, "fired": stale.fired,
        ]
        guard host.wake.wakes == 0, stale == (0, false), after.count == before.count else {
          return finish("the retired Canvas wake posted a clock interval at the same deadline")
        }
        guard let firstTimer, let next = host.wake.timer, next !== firstTimer else {
          return finish("the replacement kept the retired Canvas timer")
        }
        #if CAPTURED_CLOCK
          guard let token = host.wake.arm else {
            return finish("the replacement Canvas timer has no arm")
          }
          host.wake.fire(host, token, now: due)
          phase = "replacement-wake"
          wakeDeadline = hostNow() + 3_000
          published()
        #else
          finish("the replacement Canvas timer has no arm")
        #endif
      case "replacement-wake":
        guard let session = host.session, let record = turns(session) else {
          return finish("the replacement lost its turn record")
        }
        let current = reading(record)
        if !current.fired, let wakeDeadline, hostNow() > wakeDeadline {
          return finish(
            "the installed replacement timer did not fire: \(host.wake.wakes) posts, \(current.clockTurns) turns"
          )
        }
        guard current.fired else {
          published()
          return
        }
        if firstTimer != nil,
          !host.views.values.contains(where: { ($0 as? UILabel)?.text == "Fired" })
        {
          guard let wakeDeadline, hostNow() <= wakeDeadline else {
            return finish("the Canvas timer did not present Fired")
          }
          published()
          return
        }
        rows["currentWake"] = [
          "intervals": host.wake.wakes, "clockTurns": current.clockTurns, "fired": current.fired,
        ]
        finish(nil)
      default: break
      }
    }
  #endif

  #if CANVAS_FIELD_EVENTS && FIELD
    private func sampleFieldChange(_ host: SessionView) {
      guard let session = host.session,
        let id = find("field", session), let field = host.views[id] as? UITextField,
        let status = find("status", session), let label = host.views[status] as? UILabel,
        let drawing = canvas("drawing", host), !drawing.drawing.bounds.isEmpty
      else { return }
      guard host.postedRuns == 0, host.acknowledgement == nil else {
        published()
        return
      }
      let observation = ["editor": field.text ?? "", "result": label.text ?? ""]
      func replace(_ value: String) {
        field.selectedTextRange = field.textRange(
          from: field.beginningOfDocument, to: field.endOfDocument)
        field.insertText(value)
      }
      switch phase {
      case "mount", "seed-change":
        if phase == "mount" { rows["initial"] = observation }
        if unfocusedChange {
          guard !field.isEditing, !field.isFirstResponder else {
            return finish("the fill needs an unfocused field")
          }
          phase = "unfocused-change"
          field.text = seeded ? "C" : "B"
          field.sendActions(for: .editingChanged)
          published()
          return
        }
        guard field.becomeFirstResponder() else { return finish("UIKit refused the change field") }
        phase = "typed-change"
        replace("B")
      case "typed-change":
        if !seeded { rows["typed"] = observation }
        phase = "undone-change"
        replace("A")
      case "undone-change":
        if !seeded { rows["undone"] = observation }
        phase = "blurred-change"
        guard field.resignFirstResponder() else { return finish("UIKit retained the change field") }
      case "unfocused-change", "blurred-change":
        let result = unfocusedChange ? "unfocused" : "blurred"
        rows[seeded ? "seed" : result] = observation
        #if DEVELOPMENT
          if !seeded {
            seeded = true
            host.seedOverride =
              unfocusedChange ? "field-awaits-inactive-blur" : "field-reports-reverted-change"
            phase = "seed-change"
            published()
            return
          }
          host.seedOverride = nil
        #endif
        finish(nil)
        return
      default: return
      }
      published()
    }
  #endif

  #if CANVAS_DEVELOPMENT
    func excessViews() -> Int {
      guard scan, phase == "press", let host else { return 0 }
      return host.snapshot?.all.reduce(0) { seen, id in
        seen + (host.views[id] is SceneCanvas ? 1 : 0)
      } ?? 0
    }
  #endif

  private func sampleLayout(_ host: SessionView, _ window: UIWindow, _ views: [CanvasView]) {
    guard let session = host.session, let snapshot = host.snapshot,
      let detail = find("detail", session), let label = host.views[detail] as? UILabel,
      let control = find("control", session), let button = host.views[control],
      let row = find("row", session), let header = find("header", session),
      let map = canvas("line-map", host)?.drawing
    else { return }
    let ink = map.mapInk()
    guard (ink["line"] ?? 0) > 0, (ink["train"] ?? 0) > 0 else {
      published()
      return
    }
    let dark = host.traitCollection.userInterfaceStyle == .dark
    if phase == "mount" && dark { window.overrideUserInterfaceStyle = .light }
    guard (phase == "dark") == dark else {
      published()
      return
    }
    let frame = { (view: UIView) in view.convert(view.bounds, to: host) }
    let box = { (id: UInt32) in host.placement(id).map { $0.0.convert($0.1, to: host) } ?? .null }
    let clipped = sequence(first: label as UIView, next: { $0.superview }).reduce(host.bounds) {
      visible, view in
      view.clipsToBounds ? visible.intersection(frame(view)) : visible
    }
    let measured = label.sizeThatFits(
      CGSize(width: label.bounds.width, height: .greatestFiniteMagnitude))
    let backdrop = host.layers[row] ?? host.views[row]?.layer
    let path = (backdrop?.mask as? CAShapeLayer)?.path
    let corners: [Bool]
    if let path {
      let box = path.boundingBoxOfPath.insetBy(dx: 0.5, dy: 0.5)
      corners = [
        CGPoint(x: box.minX, y: box.minY), CGPoint(x: box.maxX, y: box.minY),
        CGPoint(x: box.maxX, y: box.maxY), CGPoint(x: box.minX, y: box.maxY),
      ].map { !path.contains($0) }
    } else if let backdrop {
      let masks: [CACornerMask] = [
        .layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner,
      ]
      let cutsCorner =
        backdrop.cornerCurve == .circular && backdrop.cornerRadius * (1 - sqrt(0.5)) > 0.5
      corners = masks.map { cutsCorner && backdrop.maskedCorners.contains($0) }
    } else {
      corners = []
    }
    let rgbs = views.map { view -> [Int] in
      var red: CGFloat = 0
      var green: CGFloat = 0
      var blue: CGFloat = 0
      var alpha: CGFloat = 0
      guard
        view.tintColor.resolvedColor(with: view.traitCollection).getRed(
          &red, green: &green, blue: &blue, alpha: &alpha)
      else { return [] }
      return [red, green, blue].map { Int(($0 * 255).rounded()) }
    }
    rows[dark ? "dark" : "light"] = [
      "tiles": views.map(pixels), "tints": rgbs,
      "buttonFits": box(header).insetBy(dx: -0.5, dy: -0.5).contains(frame(button)),
      "departureFits": box(row).insetBy(dx: -0.5, dy: -0.5).contains(frame(label)),
      "lines": Int((measured.height / label.font.lineHeight).rounded()),
      "clip": rect(clipped), "viewport": rect(host.bounds),
      "children": snapshot.children(row).count, "corners": corners,
      "map": ink, "mapWidth": map.bounds.width,
      "breakMode": label.lineBreakMode.rawValue, "limit": label.numberOfLines,
    ]
    if dark {
      finish(nil)
      return
    }
    phase = "dark"
    window.overrideUserInterfaceStyle = .dark
    published()
  }

  private func sampleWork(_ host: SessionView, _ window: UIWindow, _ count: Int) {
    guard let session = host.session else { return }
    let views = (0..<count).compactMap { canvas("tile-\($0)", host)?.drawing }
    guard views.count == count, views.allSatisfy({ !$0.bounds.isEmpty }), let first = views.first
    else { return }
    let actual = pixels(first)
    let work = counters(host, session)
    let difference = work.reduce(into: [String: Double]()) { out, pair in
      out[pair.key] = pair.value - (baseline[pair.key] ?? 0)
    }
    switch phase {
    case "mount":
      retained = views.dropFirst().map { pixels($0) as NSDictionary }
      baseline = work
      rows["mount"] = actual
      phase = "press"
      #if RESIDENT
        write(rows)
      #else
        press("change", host, window)
      #endif
    case "press":
      guard actual["width"] as? Int == 8 else { return }
      rows["press"] = actual.merging(difference) { old, _ in old }
      baseline = work
      phase = "quiet"
      #if RESIDENT
        write(rows)
      #else
        press("quiet", host, window)
      #endif
    case "quiet":
      guard let sentinel = find("sentinel", session), host.snapshot?.text(sentinel) == "Settled"
      else { return }
      rows["quiet"] = actual.merging(difference) { old, _ in old }
      let changed = zip(views.dropFirst(), retained).filter {
        (pixels($0.0) as NSDictionary) != $0.1
      }.count
      rows["retained"] = ["changed": changed]
      finish(nil)
    default: break
    }
  }

  private func counters(_ host: SessionView, _ session: UnsafeMutableRawPointer) -> [String: Double]
  {
    #if CANVAS_DEVELOPMENT
      var link = [Int](repeating: 0, count: 5)
      exact_canvas_work(session, &link)
      return [
        "requests": Double(link[0]), "replies": Double(link[1]),
        "rows": Double(link[2]), "commandReads": Double(link[3]),
        "visits": Double(host.canvasVisits),
        "draws": Double(host.canvasWork.draws), "marks": Double(host.canvasWork.marks),
        "commands": Double(host.canvasWork.commands),
        "replayMilliseconds": host.canvasWork.milliseconds,
        "sideCopies": Double(link[4]),
        "rootVisits": Double(host.canvasRootVisits),
      ]
    #else
      return [:]
    #endif
  }

  private func press(_ id: String, _ host: SessionView, _ window: UIWindow) {
    guard let session = host.session, let button = find(id, session),
      let control = host.views[button] as? UIControl
    else { return finish("missing control \(id)") }
    let center = control.convert(
      CGPoint(x: control.bounds.midX, y: control.bounds.midY), to: window)
    guard window.hitTest(center, with: nil) === control else {
      return finish("control \(id) is not hit at its center")
    }
    control.sendActions(
      for: control.allControlEvents.contains(.touchUpInside)
        ? .touchUpInside : .primaryActionTriggered)
  }

  private func finish(_ error: String?) {
    phase = "done"
    if let error { rows["error"] = ["message": error] }
    write(rows)
  }

  private func write(_ witness: [String: Any]) {
    guard let url else { return }
    do {
      try JSONSerialization.data(withJSONObject: witness, options: [.sortedKeys]).write(
        to: url, options: .atomic)
    } catch { NSLog("Exact canvas witness: %@", error.localizedDescription) }
  }

  private func container(_ surface: SceneCanvas, _ child: UIView) -> [String: Any] {
    let box = child.convert(child.bounds, to: surface)
    return [
      "alpha": surface.backgroundColor?.cgColor.alpha ?? 0,
      "drawingLeaves": surface.subviews.filter { $0 is CanvasView }.count,
      "box": [surface.bounds.width, surface.bounds.height],
      "child": [box.minX, box.minY, box.width, box.height],
    ]
  }

  private func canvas(_ test: String, _ host: SessionView) -> SceneCanvas? {
    guard let session = host.session, let node = find(test, session) else { return nil }
    return host.views[node] as? SceneCanvas
  }
}

private func find(_ id: String, _ session: UnsafeMutableRawPointer) -> UInt32? {
  // Test ids are resolved by the engine and the resulting pixels are read from UIKit.
  let bytes = Array(id.utf8)
  let result = bytes.withUnsafeBufferPointer {
    exact_canvas_test_node(session, $0.baseAddress, $0.count)
  }
  return result == 0 ? nil : result
}

private func pixels(_ view: CanvasView) -> [String: Any] {
  view.layer.displayIfNeeded()
  let scale = view.contentScaleFactor
  let size = view.bounds.size
  let width = Int((size.width * scale).rounded())
  let height = Int((size.height * scale).rounded())
  guard width > 0, height > 0 else { return ["paintedPixels": 0] }
  let space = CGColorSpace(name: CGColorSpace.sRGB)!
  let layout = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
  var bitmap = [UInt8](repeating: 0, count: width * height * 4)
  bitmap.withUnsafeMutableBytes { bytes in
    let context = CGContext(
      data: bytes.baseAddress, width: width, height: height, bitsPerComponent: 8,
      bytesPerRow: width * 4, space: space, bitmapInfo: layout)!
    context.translateBy(x: 0, y: CGFloat(height))
    context.scaleBy(x: scale, y: -scale)
    view.layer.render(in: context)
  }
  let row = min(height - 1, Int(8 * scale))
  let first = (0..<width).first { bitmap[(row * width + $0) * 4 + 3] != 0 }
  let fill = first.map { x in (0..<3).map { Int(bitmap[(row * width + x) * 4 + $0]) } } ?? []
  let covered = (0..<width).filter { bitmap[(row * width + $0) * 4 + 3] != 0 }.count
  let top = Int((4 * scale).rounded())
  let bottom = Int((16 * scale).rounded())
  var outside = 0
  for y in 0..<height {
    let uncovered = y < top || y >= bottom ? width : width - covered
    for x in 0..<uncovered { outside = max(outside, Int(bitmap[(y * width + x) * 4 + 3])) }
  }
  return [
    "boxWidth": Int(size.width.rounded()), "width": Int((CGFloat(covered) / scale).rounded()),
    "scale": Double(scale),
    "fill": fill, "outsideAlpha": outside,
    "paintedPixels": stride(from: 3, to: bitmap.count, by: 4).filter { bitmap[$0] != 0 }.count,
  ]
}
