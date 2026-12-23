//! Single changes that the bar item walk must detect.
pub(super) const SEEDS: &[(&str, &str, &str)] = &[
        (
            "updateLeadingTitleFont(item)",
            "",
            "leading title missed a change in text size",
        ),
        (
            "prepareLeadingTitle(c, arranged ? nil : row)",
            "",
            "missing leading heading",
        ),
        (
            "arranged ? nil : row",
            "row",
            "arrangement kept a second heading beside its large title",
        ),
        (
            "let hidden = page.toolbarItems?.isEmpty != false",
            "let hidden = true",
            "bottom tools must appear once below a page with a hidden title",
        ),
        (
            "nav.setNavigationBarHidden(hidden, animated: animated)",
            "nav.setNavigationBarHidden(hidden, animated: false)",
            "pop left the Back button over the root",
        ),
        (
            "if reveal { nav.setNavigationBarHidden(false, animated: true) }",
            "if reveal { nav.setNavigationBarHidden(false, animated: false) }",
            "push missed the animated bar reveal",
        ),
        (
            "orderParents.contains(ObjectIdentifier(parent))\n        {",
            "true\n        {",
            "navigation raised the document above native scroll chrome",
        ),
        (
            "barButton.applyFace(id, in: s, host: self)",
            "_ = id",
            "symbol item lost its authored foreground",
        ),
        (
            "applyBarProminence(self, scene, id)",
            "",
            "missing bar prominence",
        ),
        (
            ", item.customView == nil else { return }",
            " else { return }",
            "status update read a button face",
        ),
        (
            "guard next != foreground else { return }",
            "guard foreground == nil else { return }",
            "foreground change missed or replaced the symbol item",
        ),
        (
            "s.role(id) == .group ? id : group",
            "group",
            "nested toolbar group lost its boundary",
        ),
        (
            "item is ProjectedBarButton ? replacements.next() : item",
            "item is ProjectedBarButton ? replacements.next() : nil",
            "scoped update lost a trailing menu",
        ),
        (
            "replacingProjectedButtons(bar.leftBarButtonItems, with: leftItems)",
            "(projecting ? replacingProjectedButtons(bar.leftBarButtonItems, with: leftItems) : nil)",
            "withdrawing a header must leave module items in place",
        ),
        (
            "bar.rightBarButtonItems, with: sig.trailing.reversed()",
            "nil, with: sig.trailing.reversed()",
            "scoped update lost a trailing menu",
        ),
        (
            "bar.leftBarButtonItems, with: leftItems",
            "nil, with: leftItems",
            "scoped update lost a leading menu",
        ),
        (
            "updateAppearance(traits, on: bar)",
            "updateAppearance(traits, on: controller?.navigationController?.navigationBar ?? UINavigationBar())",
            "unattached item lost the destination bar",
        ),
        (
            "let next = row?.title_weight ?? 0",
            "let next: UInt32 = 0",
            "inline heading lost its weight",
        ),
        (
            "projectNativeNavigationItem(self, controller)",
            "_ = controller",
            "module missed a projected title",
        ),
        (
            "r.table == SceneTable.node.rawValue || ",
            "",
            "removed button lost its route",
        ),
        (
            "if let old = chromeItemRoute(row.node) { routes.insert(old) }",
            "_ = row",
            "button move missed a route",
        ),
        (
            "chromeItemRoute(id) == routeNode,",
            "",
            "old route dispatched a moved button",
        ),
        (
            "if buttons[item.id] == item { continue }",
            "",
            "sibling edit interrupted the Settings action",
        ),
        (
            "prior.leading.allSatisfy(owns)",
            "true",
            "reactivated tab lost its action",
        ),
        (
            "routes[key] == e.signature.route",
            "routes[key] != nil",
            "inactive visit swap revived the old action",
        ),
        (
            "entries[ObjectIdentifier(owner)]?.signature.route == row.route",
            "row.route != 0 && entries[ObjectIdentifier(owner)] != nil",
            "inactive move revived the old action",
        ),
        (
            "if changed || nodesRemoved || !itemRoutes.isEmpty {",
            "if changed || nodesRemoved {",
            "inactive removal revived the old action",
        ),
        (
            "prior.trailing where owns(item)",
            "prior.trailing where owns(item) || (next != nil && prior.route != next?.route)",
            "swapping routes evicted a live action",
        ),
        (
            "let barButton, projectedBarItems[id] === barButton,",
            "",
            "returning to a route revived a stale action",
        ),
        (
            "prior == next,",
            "prior.leading == next?.leading, prior.trailing == next?.trailing, prior.back == next?.back,",
            "retag lost the current button action",
        ),
        (
            "$0.projected = false }",
            "$0.projected = true }",
            "module received an inactive route",
        ),
        (
            "let bar = controller.navigationController?.navigationBar else",
            "let bar = (controller.navigationController?.navigationBar ?? UINavigationBar()) as UINavigationBar? else",
            "module received a detached controller",
        ),
        (
            "|| needsAppearance {",
            "{",
            "reactivated title missed the new bar material",
        ),
        (
            "(touched != nil || title.needsAppearance)",
            "(touched != nil)",
            "search lost the deferred subtitle",
        ),
        (
            "touched.contains(title.subtitle)",
            "false",
            "subtitle update lost nonbreaking space",
        ),
        (
            "let clear = index >= 2 && transparent",
            "let clear = false",
            "styled edge stopped being transparent",
        ),
        (
            "item.image = face.render()",
            "item.image = nil",
            "a loading badge became a text button",
        ),
        (
            "scene.node(id)?.generation == generation",
            "true",
            "stale image generation reached a badge",
        ),
        (
            "projectChromeBadge(host, button, item)",
            "_ = item",
            "a late photo missed or replaced its items",
        ),
        (
            "cornerRadius: radius).addClip()",
            "cornerRadius: 0).addClip()",
            "photo lost its circle or cover crop",
        ),
        (
            "case .scaleAspectFill: factor = max",
            "case .scaleAspectFill: factor = min",
            "photo lost its circle or cover crop",
        ),
        (
            "let hides = face != nil && !glass",
            "let hides = false",
            "plain badge gained a glass background",
        ),
        (
            "let glass = barHasGlass(host, id)",
            "let glass = false",
            "badge needs its own glass",
        ),
        (
            "item.sharesBackground = !glass",
            "item.sharesBackground = false",
            "removed glass left a separate item",
        ),
        (
            "guard old?.face != face else { return }",
            "guard face.picture != nil || old?.face != face else { return }",
            "unchanged photo redrew",
        ),
        (
            "text = value",
            "text = \"A\"",
            "updated badge initial did not draw",
        ),
        (
            "item.image = old.image",
            "_ = old.image",
            "removed badge retained a stale image",
        ),
    ];
