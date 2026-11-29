import XCTest
import UIKit

/// The checks run on every screen the UI tests visit (scripts/ui-check.sh):
///
/// (a) overflow: a text, button, image or link that is on screen but runs past the window's left or
///     right edge (more than 1 pt) fails the test: it is cut off, as the paper page's long journal
///     chip did (f5e6398). Elements entirely off to one side are other pages or a hidden column
///     (page mode, the iPad's sidebar) and are not counted; nor is vertical overflow (scrolling).
///     Inside the reading view (a web view) and in rows marked `uitest.hscroll` (horizontal
///     scrollers) overflow is only a warning.
/// (a2) squeezed: a text of several lines far narrower than an ordinary word of it (in the smallest
///     text style), so it breaks inside words, fails too.
/// (b) truncation, best effort: a text whose label can't fit its frame even in the smallest text
///     style at this text size (caption 2) is most likely cut short ("…").
/// (c) overlap: two tappable elements (not one inside the other) sharing more than a third of the
///     smaller one's area.
/// (d) small targets (iPhone): a button or link smaller than 44 pt both ways, outside the system's bars.
/// (b)–(d) are warnings, listed in the report.
struct LayoutFinding: Codable {
    var screen: String
    var kind: String        // overflow, overflow-web, truncated, overlap, small-target
    var severity: String    // failure, warning
    var element: String
    var detail: String
}

enum LayoutChecker {
    private static let checked: Set<XCUIElement.ElementType> = [.staticText, .button, .image, .link, .textField, .searchField, .switch, .segmentedControl, .textView]
    private static let tappable: Set<XCUIElement.ElementType> = [.button, .link, .switch, .textField, .searchField, .segmentedControl]

    struct Node {
        var type: XCUIElement.ElementType
        var frame: CGRect
        var label: String
        var identifier: String
        var inWeb: Bool
        var inHScroll: Bool
        var inKeyboard: Bool
        var inBar: Bool
        var ignored: Bool
        var ancestors: [Int]
    }

    static func flatten(_ root: XCUIElementSnapshot) -> [Node] {
        var out: [Node] = []
        func walk(_ s: XCUIElementSnapshot, web: Bool, hscroll: Bool, keyboard: Bool, bar: Bool, ignored: Bool, ancestors: [Int]) {
            let i = out.count
            let isWeb = web || s.elementType == .webView
            let isH = hscroll || s.identifier.contains("uitest.hscroll")
            let isK = keyboard || s.elementType == .keyboard
            let isBar = bar || [.navigationBar, .toolbar, .tabBar].contains(s.elementType)
            // hidden keyboard-shortcut buttons (opacity 0) still show in the tree
            let isIgnored = ignored || s.identifier.contains("uitest.ignore")
            out.append(Node(type: s.elementType, frame: s.frame, label: s.label, identifier: s.identifier,
                            inWeb: web, inHScroll: hscroll, inKeyboard: isK, inBar: isBar, ignored: isIgnored, ancestors: ancestors))
            for c in s.children { walk(c, web: isWeb, hscroll: isH, keyboard: isK, bar: isBar, ignored: isIgnored, ancestors: ancestors + [i]) }
        }
        walk(root, web: false, hscroll: false, keyboard: false, bar: false, ignored: false, ancestors: [])
        return out
    }

    static func describe(_ n: Node) -> String {
        let name = n.label.isEmpty ? (n.identifier.isEmpty ? "(no label)" : n.identifier) : n.label
        let short = name.count > 90 ? String(name.prefix(87)) + "…" : name
        return "\(typeName(n.type)) “\(short)” at \(rect(n.frame))"
    }

    static func rect(_ r: CGRect) -> String {
        String(format: "(x %.0f, y %.0f, w %.0f, h %.0f)", r.minX, r.minY, r.width, r.height)
    }

    static func typeName(_ t: XCUIElement.ElementType) -> String {
        switch t {
        case .staticText: return "text"
        case .button: return "button"
        case .image: return "image"
        case .link: return "link"
        case .textField: return "text field"
        case .searchField: return "search field"
        case .switch: return "switch"
        case .segmentedControl: return "segmented control"
        case .textView: return "text view"
        default: return "element \(t.rawValue)"
        }
    }

    static func check(_ app: XCUIApplication, screen: String, phone: Bool, contentSize: UIContentSizeCategory) -> [LayoutFinding] {
        guard let snap = try? app.snapshot() else { return [] }
        let window = snap.frame
        let nodes = flatten(snap)
        var out: [LayoutFinding] = []
        var onScreen: [Int] = []

        for (i, n) in nodes.enumerated() where checked.contains(n.type) && !n.inKeyboard && !n.ignored {
            let f = n.frame
            guard f.width > 0.5, f.height > 0.5, !f.isInfinite, !f.isNull else { continue }
            // vertically off screen (scrolled away) or entirely to one side (another page, a hidden column)
            guard f.maxY > window.minY + 1, f.minY < window.maxY - 1 else { continue }
            guard f.maxX > window.minX + 1, f.minX < window.maxX - 1 else { continue }
            onScreen.append(i)
            // an unlabelled image wider than the window is decoration (a sheet's shadow on iPad)
            if n.type == .image, n.label.isEmpty, f.width > window.width { continue }
            let left = window.minX - f.minX, right = f.maxX - window.maxX
            if left > 1 || right > 1 {
                let side = left > 1 && right > 1 ? "both edges (\(Int(left)) pt left, \(Int(right)) pt right)"
                    : left > 1 ? "the left edge by \(Int(left)) pt" : "the right edge by \(Int(right)) pt"
                let soft = n.inWeb || n.inHScroll
                out.append(LayoutFinding(screen: screen, kind: soft ? "overflow-web" : "overflow", severity: soft ? "warning" : "failure",
                                         element: describe(n), detail: "runs past \(side) of the \(Int(window.width)) pt window"))
            }
        }

        // (b) truncation: can't fit even in caption 2 at this text size
        let traits = UITraitCollection(preferredContentSizeCategory: contentSize)
        let smallest = UIFont.preferredFont(forTextStyle: .caption2, compatibleWith: traits)
        for i in onScreen {
            let n = nodes[i]
            // (the bars' titles keep their size whatever the text size)
            guard n.type == .staticText, !n.inWeb, !n.inBar, n.label.count > 3 else { continue }
            let f = n.frame
            let need = (n.label as NSString).boundingRect(with: CGSize(width: f.width, height: .greatestFiniteMagnitude),
                                                        options: [.usesLineFragmentOrigin, .usesFontLeading],
                                                        attributes: [.font: smallest], context: nil)
            if need.height > f.height + smallest.lineHeight * 0.6 {
                out.append(LayoutFinding(screen: screen, kind: "truncated", severity: "warning", element: describe(n),
                                         detail: String(format: "%d characters need %.0f pt of height even in caption 2; the frame has %.0f", n.label.count, need.height, f.height)))
            }
        }

        // (a2) squeezed: an ordinary word (up to 16 letters) far wider than its text's frame even in
        // caption 2, so the text breaks inside words ("iCloud Drive" a letter a line beside a badge).
        // Long unbroken strings (URLs, chemical names) and CJK may break anywhere and aren't counted;
        // nor a text of one line, or a word a little wider than the frame: a text cut short with "…"
        // (its label has words it never shows) or kept to a smaller size than the setting.
        for i in onScreen {
            let n = nodes[i]
            guard n.type == .staticText, !n.inWeb, !n.inBar, n.frame.height >= smallest.lineHeight * 1.9 else { continue }
            let cjk = { (w: Substring) in w.unicodeScalars.contains { (0x3000...0x9FFF).contains($0.value) || (0xAC00...0xD7AF).contains($0.value) || (0xFF00...0xFFEF).contains($0.value) } }
            let words = n.label.split(whereSeparator: { $0.isWhitespace || "-/–—".contains($0) }).filter { $0.count >= 3 && $0.count <= 16 && !cjk($0) }
            guard let widest = words.map({ (String($0) as NSString).size(withAttributes: [.font: smallest]).width }).max() else { continue }
            if widest > max(n.frame.width * 1.5, n.frame.width + 24) {
                out.append(LayoutFinding(screen: screen, kind: "squeezed", severity: "failure", element: describe(n),
                                         detail: String(format: "a word needs %.0f pt even in caption 2; the text is %.0f pt wide, so it breaks inside words", widest, n.frame.width)))
            }
        }

        // (c) overlapping tappable elements
        let taps = onScreen.filter { tappable.contains(nodes[$0].type) && !nodes[$0].inWeb }
        for (a, i) in taps.enumerated() {
            for j in taps[(a + 1)...] {
                let p = nodes[i], q = nodes[j]
                if q.ancestors.contains(i) || p.ancestors.contains(j) { continue }
                // the bars (and the search field at the bottom) float over the list scrolled under them
                if p.inBar != q.inBar || (p.type == .searchField) != (q.type == .searchField) { continue }
                let x = p.frame.intersection(q.frame)
                guard !x.isNull, x.width > 0, x.height > 0 else { continue }
                let smaller = min(p.frame.width * p.frame.height, q.frame.width * q.frame.height)
                if smaller > 0, x.width * x.height > smaller / 3 {
                    out.append(LayoutFinding(screen: screen, kind: "overlap", severity: "warning", element: describe(p),
                                             detail: "overlaps \(describe(q)) by \(Int(100 * x.width * x.height / smaller))% of the smaller"))
                }
            }
        }

        // (d) small targets on iPhone: smaller than 44 pt both ways (the system's own bars, 36 pt
        // high, aren't counted; nor a text button's long, low frame)
        if phone {
            for i in taps where [.button, .link].contains(nodes[i].type) && !nodes[i].inBar {
                let f = nodes[i].frame
                if f.width < 43.5 && f.height < 43.5 {
                    out.append(LayoutFinding(screen: screen, kind: "small-target", severity: "warning", element: describe(nodes[i]),
                                             detail: String(format: "%.0f × %.0f pt (44 × 44 recommended)", f.width, f.height)))
                }
            }
        }
        return out
    }
}
