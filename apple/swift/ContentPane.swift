import UIKit

@inline(__always) func applyControllerMinimum(
  _: some UIView, _: UInt32, _: UIViewController
) -> Bool { false }

@MainActor
class ContentPane: UIViewController {
  weak var host: SessionView?
  var root: UInt32
  var generation: UInt32
  private let mounted: @MainActor (SessionView, UInt32) -> UIView?
  private let makePaneView: @MainActor () -> UIView
  private var pending = false

  init(
    _ host: SessionView, _ root: UInt32, _ generation: UInt32,
    makePaneView: @escaping @MainActor () -> UIView = { UIView() },
    mounted: @escaping @MainActor (SessionView, UInt32) -> UIView?
  ) {
    self.makePaneView = makePaneView
    self.mounted = mounted
    self.host = host
    self.root = root
    self.generation = generation
    super.init(nibName: nil, bundle: nil)
  }

  required init?(coder: NSCoder) { nil }

  // Search mounts its view on demand and reports from its own layout.
  var isSearchResult: Bool { false }

  override func loadView() {
    view = makePaneView()
    view.backgroundColor = .systemBackground
    view.clipsToBounds = true
    if isSearchResult { view.isHidden = true }
    watchOwnerEdge(view) { [weak self] in self?.report() }
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    if !isSearchResult { report() }
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    report()
  }

  override func viewSafeAreaInsetsDidChange() {
    super.viewSafeAreaInsetsDidChange()
    report()
  }

  override func viewLayoutMarginsDidChange() {
    super.viewLayoutMarginsDidChange()
    report()
  }

  // UIKit can change bounds and insets in the same layout pass.
  func report() {
    guard !pending, !isSearchResult || root != 0, viewIfLoaded?.window != nil else { return }
    pending = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.pending = false
      guard let host = self.host, let session = host.session,
        self.view.window != nil, host.snapshot?.node(self.root)?.generation == self.generation,
        self.mounted(host, self.root) === self.view
      else { return }
      host.reportContentOwner(
        self.view, rect: self.view.safeAreaLayoutGuide.layoutFrame,
        node: self.root, generation: self.generation, session: session)
    }
  }

  func releaseOwner() {
    let id = ExactContentOwnerId(node: root, generation: generation)
    DispatchQueue.main.async { [weak host, mounted] in
      guard let host, let session = host.session,
        host.snapshot?.node(id.node)?.generation == id.generation,
        mounted(host, id.node) == nil
      else { return }
      if exact_session_update_owner(session, id, nil) > 0 { host.take() }
    }
  }
}
