#if os(iOS)
import UIKit
import PDFKit
import SwiftUI

/// Apple Pencil in the PDF view (iPad), as in the reading view (PencilReader.swift): a stroke along
/// the text highlights it, from the word under the stroke's start to the word under its end, in the
/// highlight colour. These are Lunta's highlights, the same as the reading view's, so they show in
/// both views. In Markup mode the Pencil draws with Apple's tools instead (PencilInk.swift).
/// Fingers scroll and select as before; the Pencil no longer scrolls the pages.
@MainActor
final class PDFPencil: NSObject, UIGestureRecognizerDelegate {
    private weak var view: PDFView?
    private let ink: PDFInk
    /// The stroke has ended over text: the PDF view's selection is the passage, to be highlighted.
    var onStroke: () -> Void = {}
    private var start: CGPoint?
    private var touchedDown: CGPoint?

    init(_ v: PDFView, ink: PDFInk) {
        view = v
        self.ink = ink
        super.init()
        var pencil = [NSNumber(value: UITouch.TouchType.pencil.rawValue)]
        #if DEBUG
        if PencilReader.anyInput { pencil.append(NSNumber(value: UITouch.TouchType.direct.rawValue)) }
        #endif
        let stroke = UIPanGestureRecognizer(target: self, action: #selector(stroked(_:)))
        stroke.allowedTouchTypes = pencil
        stroke.maximumNumberOfTouches = 1
        stroke.delegate = self
        v.addGestureRecognizer(stroke)
        keepScrollingFromPencil()
    }

    /// The pages' scroll view leaves the Pencil's touches to the stroke (fingers still scroll).
    /// Called again as the PDF view lays out: PDFKit may make its scroll view anew.
    func keepScrollingFromPencil() {
        guard let v = view else { return }
        var types: [UITouch.TouchType] = [.direct, .indirect, .indirectPointer]
        #if DEBUG
        if PencilReader.anyInput { types = [.indirectPointer] }
        #endif
        let want = types.map { NSNumber(value: $0.rawValue) }
        for sv in Self.scrollViews(in: v) where sv.panGestureRecognizer.allowedTouchTypes != want {
            sv.panGestureRecognizer.allowedTouchTypes = want
        }
    }

    private static func scrollViews(in v: UIView) -> [UIScrollView] {
        v.subviews.flatMap { s -> [UIScrollView] in (s as? UIScrollView).map { [$0] + scrollViews(in: $0) } ?? scrollViews(in: s) }
    }

    func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool { !ink.markup }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        guard !ink.markup, let v = view else { return false }
        touchedDown = touch.location(in: v)
        return true
    }

    @objc private func stroked(_ g: UIPanGestureRecognizer) {
        guard let v = view else { return }
        let p = g.location(in: v)
        switch g.state {
        case .began:
            let t = g.translation(in: v)
            start = touchedDown ?? CGPoint(x: p.x - t.x, y: p.y - t.y)
            v.currentSelection = selection(from: start!, to: p)
        case .changed:
            guard let s = start else { return }
            v.currentSelection = selection(from: s, to: p)
        case .ended:
            guard let s = start else { return }
            start = nil
            guard let sel = selection(from: s, to: p),
                  !(sel.string ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { v.clearSelection(); return }
            v.currentSelection = sel
            onStroke()
        default:
            start = nil
            v.clearSelection()
        }
    }

    /// The text from the word at `a` to the word at `b` (points in the PDF view), as whole words.
    func selection(from a: CGPoint, to b: CGPoint) -> PDFSelection? {
        guard let v = view, let doc = v.document,
              let pa = v.page(for: a, nearest: true), let pb = v.page(for: b, nearest: true) else { return nil }
        let ca = v.convert(a, to: pa), cb = v.convert(b, to: pb)
        // backwards strokes (right to left, or up the page) mark the same text
        let forward = doc.index(for: pa) < doc.index(for: pb) ||
            (pa == pb && (pa.characterIndex(at: ca) <= pb.characterIndex(at: cb)))
        let (p1, c1, p2, c2) = forward ? (pa, ca, pb, cb) : (pb, cb, pa, ca)
        guard let sel = doc.selection(from: p1, at: c1, to: p2, at: c2) else { return nil }
        if let w = p1.selectionForWord(at: c1) { sel.add(w) }
        if let w = p2.selectionForWord(at: c2) { sel.add(w) }
        return sel
    }
}

/// The PDF view's highlighter (iPad): on while Markup is off, when the Pencil makes Lunta's
/// highlights. Tap it to leave Markup; hold it for the colour.
struct PDFPencilHighlightButton: View {
    @ObservedObject var ink: PDFInk
    @Binding var color: String
    var body: some View {
        let on = !ink.markup, c = (HighlightColor(rawValue: color) ?? .yellow).color
        Menu {
            Picker("Color", selection: $color) {
                ForEach(HighlightColor.allCases) { h in
                    Label { Text(h.name) } icon: { Image(systemName: "circle.fill").foregroundStyle(h.color) }.tag(h.rawValue)
                }
            }
        } label: {
            Image(systemName: "highlighter")
                .foregroundStyle(on ? c : Color.accentColor)
                .padding(4)
                .background(on ? c.opacity(0.22) : .clear, in: Circle())
        } primaryAction: { ink.markup = false }
        .accessibilityLabel(on ? "Pencil highlights" : "Pencil highlights off")
        .help("Highlight with Apple Pencil (shown in the reading view too)")
    }
}
#endif
