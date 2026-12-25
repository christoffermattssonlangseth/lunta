#if os(iOS)
import UIKit
import WebKit
import SwiftUI

/// Apple Pencil in the reading view (iPad). Fingers are not affected: they scroll and turn pages.
///  - A stroke along the text highlights it in the highlight-mode colour: from the word under the
///    stroke's start to the word under its end, coloured at once and saved like a highlight made
///    from the selection menu. The Pencil doesn't scroll or turn pages (fingers do).
///  - With the eraser, a stroke rubs out the highlights it crosses (Undo gives them back).
///  - A long press with the Pencil on a paragraph adds a note to that paragraph and opens the note
///    editor, where Scribble turns handwriting into text.
///  - A double-tap or a squeeze does what the user chose for it in Settings ▸ Apple Pencil: switch to
///    the eraser and back, switch to the tool used before, or show the palette (the colours, the
///    eraser, Add Note) at the Pencil.
///  - Hovering (Pencil 2 and Pro on the iPads that sense it) shows where a stroke would begin, in the
///    tool's colour.
@MainActor
final class PencilReader: NSObject, UIGestureRecognizerDelegate, UIPencilInteractionDelegate, UIEditMenuInteractionDelegate {
    enum Tool { case highlighter, eraser }

    private weak var webView: ReaderWebView?
    private let trail = CAShapeLayer()
    /// The stroke's preview, added to as the Pencil moves (not rebuilt from all its points each time).
    private var trailPath = UIBezierPath()
    private var points: [CGPoint] = []
    /// The stroke's words are being coloured on the page (luntaPencilPreview): one at a time, and
    /// once more when the Pencil moved meanwhile.
    private var previewing = false
    private var previewAgain = false
    /// In pages, the Pencil resting at the screen's left or right edge turns the page and the stroke
    /// carries on there (as a selection dragged to the edge does: SelectionDragWatcher's timings).
    /// `carry`: the passage covered on the pages before, as the page's text offsets [start, end].
    private var carry: [Int]?
    private var edgeWait: Task<Void, Never>?
    private var edgeRest: CGPoint?
    private var turns = 0
    /// A turn is sliding: the stroke's points start again once it has settled.
    private var turning = false
    /// Where the Pencil hovers.
    private let hoverMark = CAShapeLayer()
    /// Where the Pencil last was (hovering or touching), for a double-tap or a squeeze without a hover pose.
    private var lastPencil: CGPoint?
    /// Where the Pencil touched down (the stroke recognizer begins only after it has moved a little).
    private var touchedDown: CGPoint?
    /// A long press made a note: the rest of that touch draws nothing.
    private var pressed = false
    /// The page's layout as the stroke began (luntaLayoutToken): a stroke is read against it, and
    /// nothing is marked if the page has moved since.
    private var layoutToken: Task<String?, Never>?
    private(set) var tool = Tool.highlighter
    /// The tool before this one (a double-tap set to "Switch between current tool and last used").
    private var previousTool = Tool.eraser
    private var palette: UIEditMenuInteraction?
    private var toolNotice: UILabel?
    #if DEBUG
    private var testTap: NSObjectProtocol?
    #endif

    init(_ v: ReaderWebView) {
        webView = v
        super.init()
        var pencil = [NSNumber(value: UITouch.TouchType.pencil.rawValue)]
        #if DEBUG
        // UI tests (PencilReadingTests): `-pencilAnyInput` lets a finger stroke as the Pencil does (the
        // simulator has no Pencil); scrolling is then left to the test's code
        if Self.anyInput { pencil.append(NSNumber(value: UITouch.TouchType.direct.rawValue)) }
        #endif
        let stroke = UIPanGestureRecognizer(target: self, action: #selector(stroked(_:)))
        stroke.allowedTouchTypes = pencil
        stroke.maximumNumberOfTouches = 1
        stroke.delegate = self
        v.addGestureRecognizer(stroke)
        let press = UILongPressGestureRecognizer(target: self, action: #selector(longPressed(_:)))
        press.allowedTouchTypes = pencil
        press.minimumPressDuration = 0.45
        press.allowableMovement = 8
        press.delegate = self
        v.addGestureRecognizer(press)
        // the Pencil's hover only: a pointer (a trackpad or a mouse) moving over the page shows nothing
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:)))
        hover.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.pencil.rawValue)]
        v.addGestureRecognizer(hover)
        let interaction = UIPencilInteraction(delegate: self)
        v.addInteraction(interaction)
        let menu = UIEditMenuInteraction(delegate: self)
        v.addInteraction(menu)
        palette = menu
        keepScrollingFromPencil()

        trail.fillColor = nil
        trail.lineCap = .round
        trail.lineJoin = .round
        trail.lineWidth = 16
        trail.zPosition = 1000
        v.layer.addSublayer(trail)
        hoverMark.zPosition = 1001
        hoverMark.opacity = 0
        hoverMark.lineWidth = 1.5
        v.layer.addSublayer(hoverMark)
        #if DEBUG
        if Self.anyInput {
            // the simulator has no Pencil to double-tap: the UI tests post a Darwin notification instead,
            // with `-pencilTapAction` (switchEraser, switchPrevious, showColorPalette, ignore) as the setting.
            // (A two-finger double tap couldn't be placed reliably by XCTest, and a link made the app
            // inactive and active again, which moved the page.)
            Self.listenForTestTaps()
            testTap = NotificationCenter.default.addObserver(forName: Self.testTapNote, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.testTapped() }
            }
        }
        pencilTest()
        #endif
    }

    /// The Pencil marks text instead of scrolling or turning pages: the scroll view's swipe leaves its
    /// touches alone. WebKit sets that swipe's touch types back to its own (the Pencil among them) after
    /// this is first set, so the page scrolled or turned under a stroke (a sideways stroke in pages
    /// went back a page and highlighted nothing); the web view calls this again as each touch begins.
    func keepScrollingFromPencil() {
        guard let pan = webView?.scrollView.panGestureRecognizer else { return }
        var types: [UITouch.TouchType] = [.direct, .indirect, .indirectPointer]
        #if DEBUG
        if Self.anyInput { types = [.indirectPointer] }
        #endif
        let want = types.map { NSNumber(value: $0.rawValue) }
        if pan.allowedTouchTypes != want { pan.allowedTouchTypes = want }
    }

    #if DEBUG
    static let anyInput = ProcessInfo.processInfo.arguments.contains("-pencilAnyInput")
    #endif

    private var color: HighlightColor {
        HighlightColor(rawValue: UserDefaults.standard.string(forKey: "highlightModeColor") ?? "") ?? .yellow
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        if g is UIPanGestureRecognizer, let v = webView { touchedDown = touch.location(in: v) }
        return true
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        // the long press and the stroke watch the same touch; WebKit's own gestures stay out
        other.view === g.view && other.delegate === self
    }

    // MARK: strokes

    @objc private func stroked(_ g: UIPanGestureRecognizer) {
        guard let v = webView else { return }
        let p = g.location(in: v)
        lastPencil = p
        switch g.state {
        case .began:
            guard !pressed else { return }
            hideHover()
            // the page as it is now: asked before anything else the stroke asks of it
            layoutToken = Task { try? await v.evaluateJavaScript("window.luntaLayoutToken ? luntaLayoutToken() : ''") as? String }
            // from where it touched down: worked back from the translation instead, the start can land a
            // word late when the first moves come in together (a quick stroke), missing the first word
            let t = g.translation(in: v)
            let first = touchedDown ?? CGPoint(x: p.x - t.x, y: p.y - t.y)
            points = [first, p]
            carry = nil
            turns = 0
            turning = false
            trailPath = UIBezierPath()
            trailPath.move(to: first)
            trailPath.addLine(to: p)
            // the highlighter's words light up as it goes (preview): its trail is only a thin guide
            trail.strokeColor = tool == .eraser ? UIColor.systemGray.withAlphaComponent(0.35).cgColor
                                                : UIColor(color.color).withAlphaComponent(0.6).cgColor
            trail.lineWidth = tool == .eraser ? 22 : 3
            trail.opacity = 1
            drawTrail()
        case .changed:
            guard !pressed, !turning, let last = points.last else { return }
            watchEdge(p)
            guard hypot(p.x - last.x, p.y - last.y) >= 1 else { return }
            points.append(p)
            trailPath.addLine(to: p)
            drawTrail()
            preview()
        case .ended:
            stopEdgeWait()
            guard !pressed, let first = points.first else { clearPreview(); endStroke(); return }
            if points.last != p { points.append(p) }
            if turning {
                // lifted while the page slides over: the passage carried so far is the highlight
                let tok = layoutToken
                Task { @MainActor [weak self] in
                    _ = await tok?.value
                    guard let self, let c = self.carry else { self?.clearPreview(); return }
                    self.highlight(from: p, to: p, token: tok, carry: c)
                }
                endStroke()
                return
            }
            if tool == .eraser { erase(points, token: layoutToken) }
            // (the highlight takes the preview's place in one step: luntaPencilHighlight clears it)
            else { highlight(from: first, to: p, via: Array(points.dropFirst().dropLast()), token: layoutToken, carry: carry) }
            endStroke()
        default:
            stopEdgeWait()
            clearPreview()
            endStroke()
        }
    }

    /// Colours the words the stroke covers so far. Sent one at a time (a page busy with the last one
    /// isn't sent another), with the latest points once it is done; none once the stroke has ended,
    /// so the stroke's own highlight, sent after, is the last word.
    private func preview() {
        guard tool == .highlighter, let v = webView, points.count >= 2, let first = points.first, let last = points.last else { return }
        if previewing { previewAgain = true; return }
        previewing = true
        previewAgain = false
        let ca = client(first), cb = client(last), rest = clientList(Array(points.dropFirst().dropLast()))
        let js = "window.luntaPencilPreview ? luntaPencilPreview(\(ca.x), \(ca.y), \(cb.x), \(cb.y), '\(color.rawValue)', \(rest), \(carryJS)) : ''"
        Task { @MainActor in
            _ = try? await v.evaluateJavaScript(js)
            previewing = false
            if previewAgain, !points.isEmpty { preview() } else { previewAgain = false }
        }
    }

    private var carryJS: String { carry.map { "[\($0[0]),\($0[1])]" } ?? "null" }

    /// The highlighter at the left or right edge of the screen: once it has rested there (moving no
    /// more than a few points) the page turns that way and the stroke carries on.
    private func watchEdge(_ p: CGPoint) {
        guard tool == .highlighter, let v = webView else { return }
        let dir = p.x < v.bounds.minX + SelectionDragWatcher.edge ? -1 : p.x > v.bounds.maxX - SelectionDragWatcher.edge ? 1 : 0
        guard dir != 0 else { stopEdgeWait(); return }
        if let r = edgeRest, edgeWait != nil, hypot(p.x - r.x, p.y - r.y) <= SelectionDragWatcher.still { return }
        edgeWait?.cancel()
        edgeRest = p
        let hold = turns == 0 ? SelectionDragWatcher.hold : SelectionDragWatcher.repeatHold
        edgeWait = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(hold))
            guard !Task.isCancelled, let self else { return }
            self.edgeWait = nil
            self.turnPage(dir)
        }
    }

    private func stopEdgeWait() {
        edgeWait?.cancel()
        edgeWait = nil
        edgeRest = nil
    }

    private func turnPage(_ dir: Int) {
        guard let v = webView, !points.isEmpty, !turning, let first = points.first, let last = points.last else { return }
        let ca = client(first), cb = client(last), rest = clientList(Array(points.dropFirst().dropLast()))
        let js = "window.luntaPencilTurn ? luntaPencilTurn(\(dir), \(ca.x), \(ca.y), \(cb.x), \(cb.y), \(rest), \(carryJS)) : ''"
        turning = true
        let token = Task<String?, Never> { @MainActor in
            guard let json = try? await v.evaluateJavaScript(js) as? String, let d = json.data(using: .utf8),
                  let span = try? JSONDecoder().decode([Int].self, from: d), span.count == 2 else { return nil }
            // the page slides over (at once with Reduce Motion); the stroke starts again from where it rests
            try? await Task.sleep(for: .milliseconds(UIAccessibility.isReduceMotionEnabled ? 120 : 520))
            return json
        }
        let before = layoutToken
        layoutToken = Task { @MainActor [weak self] in
            guard let json = await token.value, let self else { self?.turning = false; return await before?.value }
            if let d = json.data(using: .utf8), let span = try? JSONDecoder().decode([Int].self, from: d) { self.carry = span }
            self.turns += 1
            self.turning = false
            if !self.points.isEmpty, let at = self.lastPencil {
                self.points = [at]
                self.trailPath = UIBezierPath()
                self.trailPath.move(to: at)
                self.drawTrail()
                // still resting at the edge: the next page turns after a longer rest
                self.edgeRest = nil
                self.watchEdge(at)
            }
            return try? await v.evaluateJavaScript("window.luntaLayoutToken ? luntaLayoutToken() : ''") as? String
        }
    }

    private func clearPreview() {
        previewAgain = false
        _ = webView?.evaluateJavaScript("window.luntaPencilPreview ? luntaPencilPreview(null) : ''", completionHandler: nil)
    }

    private func drawTrail() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        trail.frame = webView?.bounds ?? .zero
        trail.path = points.isEmpty ? nil : trailPath.cgPath
        CATransaction.commit()
    }

    private func endStroke() {
        points = []
        layoutToken = nil
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in
            guard let self, self.points.isEmpty else { return }
            self.trail.path = nil
        }
        trail.opacity = 0
        CATransaction.commit()
    }

    /// The page's coordinates (CSS pixels from the top left of what the page shows) of a point in
    /// the web view: the scroll view's insets (under the bars) aren't part of the page's viewport.
    private func client(_ p: CGPoint) -> CGPoint {
        guard let sv = webView?.scrollView else { return p }
        return CGPoint(x: p.x - sv.adjustedContentInset.left, y: p.y - sv.adjustedContentInset.top)
    }

    /// Points as the page has them, at most `max` of them (evenly picked, the first and last kept),
    /// as a JavaScript array: [x, y, x, y, …].
    private func clientList(_ ps: [CGPoint], max: Int = 48) -> String {
        var pick = ps
        if ps.count > max, max > 1 {
            pick = (0..<max).map { ps[Int((Double($0) * Double(ps.count - 1) / Double(max - 1)).rounded())] }
        }
        let xs = pick.map(client).flatMap { [$0.x, $0.y] }.map { String(format: "%.1f", Double($0)) }
        return "[" + xs.joined(separator: ",") + "]"
    }

    /// Highlights the text between two points of the web view (in the highlight-mode colour). `via`:
    /// the stroke's points between them; `token`: the page's layout as the stroke began.
    func highlight(from a: CGPoint, to b: CGPoint, via: [CGPoint] = [], token: Task<String?, Never>? = nil, carry: [Int]? = nil) {
        guard let v = webView else { return }
        let ca = client(a), cb = client(b), c = color, rest = clientList(via)
        let cj = carry.map { "[\($0[0]),\($0[1])]" } ?? "null"
        Task {
            let t = await token?.value ?? ""
            let js = "luntaPencilHighlight(\(ca.x), \(ca.y), \(cb.x), \(cb.y), '\(c.rawValue)', \(rest), \(Self.jsString(t)), \(cj))"
            guard let json = try? await v.evaluateJavaScript(js) as? String, let d = json.data(using: .utf8),
                  let sel = try? JSONDecoder().decode(PageSelection.self, from: d) else { return }
            v.controller?.onPencil?(.highlight(c), sel)
        }
    }

    /// The eraser: the highlights the stroke crossed are deleted, as one step for Undo.
    private func erase(_ stroke: [CGPoint], token: Task<String?, Never>?) {
        guard let v = webView else { return }
        // the points along the stroke a few points apart, so a quick stroke misses no highlight it crossed
        var dense: [CGPoint] = []
        for (p, q) in zip(stroke, stroke.dropFirst() + [stroke.last!]) {
            let n = max(1, Int(hypot(q.x - p.x, q.y - p.y) / 6))
            for k in 0..<n { dense.append(CGPoint(x: p.x + (q.x - p.x) * CGFloat(k) / CGFloat(n), y: p.y + (q.y - p.y) * CGFloat(k) / CGFloat(n))) }
        }
        let list = clientList(dense, max: 400)
        Task {
            let t = await token?.value ?? ""
            guard let json = try? await v.evaluateJavaScript("window.luntaHighlightsUnder ? luntaHighlightsUnder(\(list), \(Self.jsString(t))) : '[]'") as? String,
                  let ids = try? JSONDecoder().decode([String].self, from: Data(json.utf8)), !ids.isEmpty,
                  let controller = v.controller, let model = controller.model else { return }
            let paper = controller.paperID
            let gone = model.annotations(paper).filter { ids.contains($0.id) && !$0.isExplanation }
            guard !gone.isEmpty else { return }
            let undo = controller.undo
            // one step for Undo: deleted in one go, they fall in the same event's undo group (a group of
            // our own inside it took the step's name with it: Undo was left nameless)
            for a in gone { model.deleteAnnotation(a, undo: undo) }
            undo?.setActionName(gone.count == 1 ? LibraryModel.undoName(gone[0]) : "Highlights")
            controller.showAnnotations(model.annotations(paper))
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
        }
    }

    // MARK: notes

    @objc private func longPressed(_ g: UILongPressGestureRecognizer) {
        guard let v = webView else { return }
        switch g.state {
        case .began:
            pressed = true
            points = []
            trail.path = nil
            hideHover()
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            note(at: g.location(in: v))
        case .ended, .cancelled, .failed:
            pressed = false
        default: break
        }
    }

    /// A note on the paragraph at a point of the web view, opened in the note editor (ready for handwriting).
    func note(at p: CGPoint) {
        guard let v = webView else { return }
        let c = client(p)
        Task {
            _ = try? await v.evaluateJavaScript("window.getSelection().removeAllRanges()")
            guard let json = try? await v.evaluateJavaScript("luntaParagraphAt(\(c.x), \(c.y))") as? String,
                  let d = json.data(using: .utf8), let sel = try? JSONDecoder().decode(PageSelection.self, from: d) else { return }
            v.controller?.onPencil?(.note, sel)
        }
    }

    // MARK: hover

    @objc private func hovered(_ g: UIHoverGestureRecognizer) {
        guard let v = webView else { return }
        switch g.state {
        case .began, .changed:
            let p = g.location(in: v)
            lastPencil = p
            guard points.isEmpty, !pressed else { hideHover(); return }
            showHover(at: p, height: g.zOffset)
        default:
            hideHover()
        }
    }

    /// The mark where a stroke would begin: a dot in the highlight colour, a ring for the eraser;
    /// clearer as the Pencil comes closer (`height`: 0 touching, 1 as far as the iPad senses it).
    private func showHover(at p: CGPoint, height: CGFloat) {
        let r: CGFloat = tool == .eraser ? 9 : 4.5
        CATransaction.begin(); CATransaction.setDisableActions(true)
        hoverMark.path = UIBezierPath(ovalIn: CGRect(x: -r, y: -r, width: 2 * r, height: 2 * r)).cgPath
        hoverMark.position = p
        if tool == .eraser {
            hoverMark.fillColor = UIColor.systemGray.withAlphaComponent(0.12).cgColor
            hoverMark.strokeColor = UIColor.systemGray.cgColor
        } else {
            hoverMark.fillColor = UIColor(color.color).cgColor
            hoverMark.strokeColor = UIColor.black.withAlphaComponent(0.25).cgColor
        }
        hoverMark.opacity = Float(0.35 + 0.65 * (1 - min(max(height, 0), 1)))
        CATransaction.commit()
    }

    private func hideHover() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        hoverMark.opacity = 0
        CATransaction.commit()
    }

    // MARK: double-tap and squeeze

    func pencilInteraction(_ interaction: UIPencilInteraction, didReceiveTap tap: UIPencilInteraction.Tap) {
        perform(UIPencilInteraction.preferredTapAction, at: tap.hoverPose?.location)
    }

    func pencilInteraction(_ interaction: UIPencilInteraction, didReceiveSqueeze squeeze: UIPencilInteraction.Squeeze) {
        // once, as the squeeze lets go (it also reports its start and changes)
        guard squeeze.phase == .ended else { return }
        perform(UIPencilInteraction.preferredSqueezeAction, at: squeeze.hoverPose?.location)
    }

    /// What the user chose in Settings ▸ Apple Pencil for a double-tap or a squeeze: the reading
    /// view's tools are the highlighter and the eraser; the palette holds the colours, the eraser
    /// and Add Note. "Off" (and a shortcut, which the system runs itself) does nothing here.
    private func perform(_ action: UIPencilPreferredAction, at hover: CGPoint?) {
        guard let v = webView else { return }
        switch action {
        case .switchEraser: setTool(tool == .eraser ? .highlighter : .eraser)
        case .switchPrevious: setTool(previousTool)
        case .showColorPalette, .showInkAttributes, .showContextualPalette:
            showPalette(at: hover ?? lastPencil ?? CGPoint(x: v.bounds.midX, y: v.bounds.midY))
        case .ignore, .runSystemShortcut: return
        @unknown default: return
        }
    }

    func setTool(_ t: Tool) {
        guard t != tool else { return }
        previousTool = tool
        tool = t
        hideHover()
        notice(t == .eraser ? "Eraser" : "Highlighter")
    }

    private func showPalette(at p: CGPoint) {
        palette?.presentEditMenu(with: UIEditMenuConfiguration(identifier: "pencil.palette" as NSString, sourcePoint: p))
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
                             suggestedActions: [UIMenuElement]) -> UIMenu? {
        let at = configuration.sourcePoint
        let colors = HighlightColor.allCases.map { c in
            let dot = UIImage(systemName: "circle.fill")?.withTintColor(UIColor(c.color), renderingMode: .alwaysOriginal)
            return UIAction(title: c.name, image: dot, state: tool == .highlighter && color == c ? .on : .off) { [weak self] _ in
                UserDefaults.standard.set(c.rawValue, forKey: "highlightModeColor")
                self?.setTool(.highlighter)
            }
        }
        let eraser = UIAction(title: "Eraser", image: UIImage(systemName: "eraser"), state: tool == .eraser ? .on : .off) { [weak self] _ in
            self?.setTool(.eraser)
        }
        let note = UIAction(title: "Add Note", image: UIImage(systemName: "note.text.badge.plus")) { [weak self] _ in
            self?.note(at: at)
        }
        return UIMenu(children: colors + [eraser, note])
    }

    /// A word at the top of the page for a moment (and for VoiceOver) when the tool changes.
    private func notice(_ text: String) {
        UIAccessibility.post(notification: .announcement, argument: text)
        guard let v = webView else { return }
        let l = toolNotice ?? {
            let l = UILabel()
            l.font = .preferredFont(forTextStyle: .subheadline)
            l.textAlignment = .center
            l.textColor = .label
            l.backgroundColor = UIColor.secondarySystemBackground.withAlphaComponent(0.95)
            l.layer.cornerRadius = 14
            l.layer.masksToBounds = true
            l.isAccessibilityElement = false
            v.addSubview(l)
            toolNotice = l
            return l
        }()
        l.text = text
        let w = l.intrinsicContentSize.width + 28
        l.frame = CGRect(x: (v.bounds.width - w) / 2, y: v.safeAreaInsets.top + 12, width: w, height: 28)
        l.layer.removeAllAnimations()
        l.alpha = 1
        UIView.animate(withDuration: 0.3, delay: 1.2, options: [.beginFromCurrentState, .allowUserInteraction]) { l.alpha = 0 }
    }

    nonisolated static func jsString(_ s: String) -> String {
        let d = (try? JSONSerialization.data(withJSONObject: [s])) ?? Data("[\"\"]".utf8)
        return String(String(data: d, encoding: .utf8)!.dropFirst().dropLast())
    }
}


#if DEBUG
extension PencilReader {
    /// Simulator test (no Pencil there): -pencilTest takes the 3rd to 9th word of a paragraph on
    /// screen, strokes from the middle of one to the middle of the other (the trail is drawn as a
    /// stroke would) and checks the quote and offsets the page gives, then that the highlight was
    /// saved (drawn again with its real id). -pencilNoteTest then makes a note on that paragraph.
    func pencilTest() {
        let args = ProcessInfo.processInfo.arguments
        guard args.contains("-pencilTest") || args.contains("-pencilNoteTest") else { return }
        Task { @MainActor in
            func log(_ s: String) { print("PENCIL " + s); fflush(stdout) }
            try? await Task.sleep(for: .seconds(12))   // loaded, and past the restored place
            guard let v = webView else { return }
            _ = try? await v.evaluateJavaScript("window.luntaHold && luntaHold()")
            // a paragraph in view with enough words; the client rects of its 3rd and 9th words
            let probe = #"""
            (function(){
              var ps = document.querySelectorAll('p');
              for (var i = 0; i < ps.length; i++) {
                var p = ps[i], r = p.getBoundingClientRect();
                if (p.textContent.length < 300 || r.left < 0 || r.right > window.innerWidth) continue;
                var w = document.createTreeWalker(p, NodeFilter.SHOW_TEXT), n, words = [];
                while ((n = w.nextNode()) && words.length < 12) {
                  var re = /[A-Za-z]{3,}/g, m;
                  while ((m = re.exec(n.nodeValue)) && words.length < 12) words.push([n, m.index, m.index + m[0].length]);
                }
                if (words.length < 10) continue;
                function rect(k){ var g = document.createRange(); g.setStart(words[k][0], words[k][1]); g.setEnd(words[k][0], words[k][2]); return g.getClientRects()[0]; }
                var a = rect(2), b = rect(8);
                if (a.top < 100 || b.bottom > window.innerHeight - 60) { if (window.__pt) continue; window.__pt = 1; p.scrollIntoView({ block: 'center', behavior: 'instant' }); return 'scrolled'; }
                var g = document.createRange(); g.setStart(words[2][0], words[2][1]); g.setEnd(words[8][0], words[8][2]);
                return JSON.stringify({ x1: a.left + a.width / 2, y1: a.top + a.height / 2, x2: b.left + b.width / 2, y2: b.top + b.height / 2, expect: g.toString() });
              }
              return '';
            })()
            """#
            var pj0 = try? await v.evaluateJavaScript(probe) as? String
            if pj0 == "scrolled" { try? await Task.sleep(for: .seconds(1.5)); pj0 = try? await v.evaluateJavaScript(probe) as? String }
            guard let pj = pj0, let pd = pj.data(using: .utf8),
                  let probe = try? JSONSerialization.jsonObject(with: pd) as? [String: Any],
                  let x1 = probe["x1"] as? Double, let y1 = probe["y1"] as? Double,
                  let x2 = probe["x2"] as? Double, let y2 = probe["y2"] as? Double, let expect = probe["expect"] as? String else {
                log("no paragraph found"); return
            }
            let inset = v.scrollView.adjustedContentInset
            // client → web view points (the inverse of `client`)
            let a = CGPoint(x: x1 + inset.left, y: y1 + inset.top), b = CGPoint(x: x2 + inset.left, y: y2 + inset.top)
            log("inset top=\(inset.top) left=\(inset.left); stroke \(a) → \(b); expect “\(expect)”")
            // the bare selection first (no colouring)
            let check = """
            (function(){ var j = luntaSelectionBetween(\(x1), \(y1), \(x2), \(y2)); if (!j) return 'empty';
              var o = JSON.parse(j), t = '', w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT), n;
              while ((n = w.nextNode())) { var p = n.parentNode.nodeName.toLowerCase(); if (p !== 'script' && p !== 'style') t += n.nodeValue; }
              return JSON.stringify({ quote: o.quote, start: o.start, atStart: t.slice(o.start, o.start + o.quote.length) === o.quote,
                prefixOK: t.slice(o.start - o.prefix.length, o.start) === o.prefix, suffixOK: t.slice(o.start + o.quote.length, o.start + o.quote.length + o.suffix.length) === o.suffix }); })()
            """
            log("scripts: " + ((try? await v.evaluateJavaScript("typeof luntaSelectionBetween + ' ' + typeof luntaApplyAnnotations + ' ' + typeof luntaParagraphAt")) as? String ?? "-"))
            let res: String
            do { res = try await v.evaluateJavaScript(check) as? String ?? "-" } catch { res = "error \(error)" }
            log("selectionBetween: \(res)")
            if let d = res.data(using: .utf8), let o = try? JSONSerialization.jsonObject(with: d) as? [String: Any] {
                log("quote matches expected: \((o["quote"] as? String) == expect)")
            }
            if args.contains("-pencilTest") {
                points = [a, CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2), b]
                trail.strokeColor = UIColor(color.color).withAlphaComponent(0.45).cgColor
                trail.opacity = 1
                drawTrail()
                highlight(from: a, to: b)
                try? await Task.sleep(for: .milliseconds(150))
                let pending = (try? await v.evaluateJavaScript("Array.prototype.map.call(document.querySelectorAll('mark[data-ann=\"__pending\"]'), function(m){ return m.textContent; }).join('')")) as? String ?? "-"
                log("coloured at once: “\(pending)”")
                try? await Task.sleep(for: .seconds(2))
                let saved = (try? await v.evaluateJavaScript("""
                    (function(){ var by = {}; document.querySelectorAll('mark[data-ann]').forEach(function(m){ var id = m.getAttribute('data-ann'); by[id] = (by[id] || '') + m.textContent; });
                      var out = []; for (var id in by) if (by[id] === \(Self.jsString(expect))) out.push(id + ' ' + (document.querySelector('mark[data-ann="' + id + '"]').className)); return out.join(', '); })()
                    """)) as? String ?? "-"
                log("saved and drawn: \(saved.isEmpty ? "NO" : saved)")
                if !args.contains("-pencilKeepTrail") { endStroke() }
            }
            if args.contains("-pencilNoteTest") {
                try? await Task.sleep(for: .seconds(1))
                note(at: CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2))
                let pj2 = (try? await v.evaluateJavaScript("luntaParagraphAt(\(x1), \(y1))")) as? String ?? "-"
                log("paragraph note anchor: \(pj2)")
            }
        }
    }

    /// The UI tests' stand-in for a double-tap on the Pencil (see init).
    static let testTapNote = Notification.Name("LuntaTestPencilTap")
    private static var listening = false

    /// The UI tests' Darwin notification (`com.lunta.test.pencilTap`) as `testTapNote` in this process.
    static func listenForTestTaps() {
        guard !listening else { return }
        listening = true
        CFNotificationCenterAddObserver(CFNotificationCenterGetDarwinNotifyCenter(), nil, { _, _, _, _, _ in
            DispatchQueue.main.async { NotificationCenter.default.post(name: PencilReader.testTapNote, object: nil) }
        }, "com.lunta.test.pencilTap" as CFString, nil, .deliverImmediately)
    }

    func testTapped() {
        guard webView?.window != nil else { return }
        let names: [String: UIPencilPreferredAction] = ["ignore": .ignore, "switchEraser": .switchEraser,
                                                       "switchPrevious": .switchPrevious, "showColorPalette": .showColorPalette]
        let a = ProcessInfo.processInfo.arguments
        let i = a.firstIndex(of: "-pencilTapAction")
        let action = i.flatMap { a.indices.contains($0 + 1) ? names[a[$0 + 1]] : nil } ?? UIPencilInteraction.preferredTapAction
        print("PENCIL tap: \(action.rawValue)"); fflush(stdout)
        perform(action, at: nil)
    }
}
#endif
#endif
