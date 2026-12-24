import ExactAppModules
import UIKit
import WebKit

final class GuideListModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      GuideList.tag: GuideList.factory { _, events in GuideList(events: events) },
      GuideSegments.tag: GuideSegments.factory { _, events in GuideSegments(events: events) },
      GuideSearch.tag: GuideSearch.factory { _, events in GuideSearch(events: events) },
    ]
  }
}

private final class GuideList: LocalGuideList_GuideList {
  private let rows = GuideRows()
  override var view: UIView { rows.list }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    rows.picked = { [weak self] value in try? self?.emitPicked(value) }
  }

  override func update(_ props: Props) {
    rows.show(props.reference, page: props.page)
  }

  override func destroy() {
    rows.web.stopLoading()
    rows.list.delegate = nil
    rows.list.dataSource = nil
  }
}

@MainActor
private final class GuideRows: NSObject, UICollectionViewDataSource, UICollectionViewDelegate {
  private let choices: [(key: String, label: String, region: UIContentInsetsReference)] = [
    ("automatic", "Automatic", .automatic),
    ("none", "None", .none),
    ("safe-area", "Safe area", .safeArea),
    ("layout-margins", "Layout margins", .layoutMargins),
    ("readable-content", "Readable content", .readableContent),
  ]
  private let layout = UICollectionViewCompositionalLayout { section, environment in
    if section == 0 {
      return .list(using: .init(appearance: .insetGrouped), layoutEnvironment: environment)
    }
    // Grouped controls keep their native margins. The page follows the chosen reference.
    let size = NSCollectionLayoutSize(
      widthDimension: .fractionalWidth(1), heightDimension: .absolute(160))
    let item = NSCollectionLayoutItem(layoutSize: size)
    return NSCollectionLayoutSection(group: .horizontal(layoutSize: size, subitems: [item]))
  }
  private var selected: Int?
  private var document: String?
  var picked: ((String) -> Void)?
  let list: UICollectionView
  let web = WKWebView()

  override init() {
    list = UICollectionView(frame: .zero, collectionViewLayout: layout)
    super.init()
    list.register(UICollectionViewListCell.self, forCellWithReuseIdentifier: "choice")
    list.register(UICollectionViewCell.self, forCellWithReuseIdentifier: "guest")
    list.accessibilityIdentifier = "sa-native-collection"
    list.delegate = self
    list.dataSource = self
    web.accessibilityIdentifier = "sa-native-web"
    web.translatesAutoresizingMaskIntoConstraints = false
  }

  func show(_ reference: String, page: String) {
    if document != page {
      document = page
      web.loadHTMLString(page, baseURL: nil)
    }
    guard let next = choices.firstIndex(where: { $0.key == reference }), next != selected else {
      return
    }
    let old = selected
    selected = next
    let configuration = layout.configuration
    configuration.contentInsetsReference = choices[next].region
    layout.configuration = configuration
    if let old {
      list.reconfigureItems(at: [old, next].map { IndexPath(item: $0, section: 0) })
    }
  }

  func numberOfSections(in collectionView: UICollectionView) -> Int { 2 }

  func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int)
    -> Int
  {
    section == 0 ? choices.count : 1
  }

  func collectionView(_ collectionView: UICollectionView, cellForItemAt path: IndexPath)
    -> UICollectionViewCell
  {
    if path.section == 1 {
      let cell = list.dequeueReusableCell(withReuseIdentifier: "guest", for: path)
      let box = cell.contentView
      if web.superview !== box {
        box.addSubview(web)
        NSLayoutConstraint.activate([
          web.topAnchor.constraint(equalTo: box.topAnchor),
          web.leadingAnchor.constraint(equalTo: box.leadingAnchor),
          web.trailingAnchor.constraint(equalTo: box.trailingAnchor),
          web.bottomAnchor.constraint(equalTo: box.bottomAnchor),
        ])
      }
      return cell
    }
    let cell =
      list.dequeueReusableCell(withReuseIdentifier: "choice", for: path)
      as! UICollectionViewListCell
    let choice = choices[path.item]
    var title = cell.defaultContentConfiguration()
    title.text = choice.label
    cell.contentConfiguration = title
    cell.accessibilityIdentifier = "sa-native-reference-" + choice.key
    cell.accessories = path.item == selected ? [.checkmark()] : []
    cell.accessibilityTraits = path.item == selected ? [.button, .selected] : .button
    return cell
  }

  func collectionView(_ collectionView: UICollectionView, shouldSelectItemAt path: IndexPath)
    -> Bool
  {
    path.section == 0
  }

  func collectionView(_ collectionView: UICollectionView, didSelectItemAt path: IndexPath) {
    collectionView.deselectItem(at: path, animated: true)
    picked?(choices[path.item].key)
  }
}

private final class GuideSegments: LocalGuideList_GuideSegments {
  private let hint = SearchHint()
  override var view: UIView { hint }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    hint.textAlignment = .center
    hint.segments.addAction(
      UIAction { [weak self] _ in
        guard let self else { return }
        try? emitPicked(hint.segments.selectedSegmentIndex == 1)
      }, for: .valueChanged)
  }

  override func update(_ props: Props) {
    hint.segments.selectedSegmentIndex = props.summary ? 1 : 0
    hint.text = props.summary ? "Tap Count, then List." : "Type in Search, then tap Summary."
  }
}

private final class SearchHint: UILabel {
  let segments = UISegmentedControl(items: ["List", "Summary"])
  private weak var item: UINavigationItem?

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if item?.titleView === segments { item?.titleView = nil }
    guard window != nil else { return }
    let chain = sequence(first: self as UIResponder, next: \.next)
    let page = chain.first { $0 is UIViewController } as? UIViewController
    item = page?.navigationItem
    item?.titleView = segments
  }
}

private final class GuideSearch: LocalGuideList_GuideSearch {
  private let table = UITableView()
  private let search = UISearchBar()
  override var view: UIView { table }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    search.sizeToFit()
    table.keyboardDismissMode = .onDrag
    table.tableHeaderView = search
  }

  override func update(_ props: Props) { search.placeholder = props.prompt }
}
