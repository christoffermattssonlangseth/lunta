// Citation Map… (issue #3): a paper's references and the works citing it drawn as a map, grown by
// exploring papers on it (core: citation_map, citation_map_explore in citation_map.rs). The seed is
// in the middle; an arrow goes from the citing paper to the cited one; papers in the library are
// filled, the rest outlined. Similar papers (not citations) are shown only when asked for. OpenAlex
// is asked when the map opens and when a paper is explored, as by Citations & Similar Papers;
// nothing is saved or synced. The layout is in Shared/CitationMapLayout.swift. A Map / List switch
// lists the same connections as text: every action on the map can be done from the list too.

import SwiftUI
import AppKit
import LuntaCore

/// Whether a paper can be mapped: OpenAlex can be asked about it (DOI, PubMed ID or arXiv id) and
/// it isn't kept from online lookups.
func canMap(_ p: Paper) -> Bool { canConnect(p) && !p.noLookups }

// MARK: - Opening it from a menu

struct CitationMapRequest: Identifiable {
    let paperID: String
    var id: String { paperID }
}

@MainActor
final class CitationMapUI: ObservableObject {
    static let shared = CitationMapUI()
    @Published var request: CitationMapRequest?

    func open(_ paperID: String) { request = CitationMapRequest(paperID: paperID) }
}

/// The Citation Map sheet on the library window (opened from a paper's menu).
struct CitationMapPresenter: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var ui = CitationMapUI.shared

    func body(content: Content) -> some View {
        content.sheet(item: $ui.request) { r in CitationMapSheet(paperID: r.paperID).environmentObject(model) }
    }
}

extension View {
    func citationMapSheet() -> some View { modifier(CitationMapPresenter()) }
}

// MARK: - The map

/// The papers shown and where they are (from MapLayout), as indices into the map's nodes.
private struct Drawn {
    var nodes: [Int] = []
    var points: [CGPoint] = []
    var radii: [CGFloat] = []
    /// (from, to, similar) as positions in `nodes`.
    var edges: [(Int, Int, Bool)] = []
    var bounds = CGRect(x: -100, y: -100, width: 200, height: 200)
    /// position in `nodes` of a node key
    var at: [String: Int] = [:]
}

struct CitationMapSheet: View {
    let paperID: String
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openWindow) private var openWindow

    enum Mode: String, CaseIterable, Identifiable {
        case map = "Map", list = "List"
        var id: String { rawValue }
    }

    @State private var map: CitationMap?
    @State private var revision = 0
    @State private var looking = false
    @State private var failed: String?
    @State private var showSimilar = false
    @State private var mode: Mode = .map
    @State private var selected: String?
    @State private var hovered: String?
    @State private var exploring: String?
    @State private var rebuilding = false
    @State private var exploreFailed: [String: String] = [:]
    @State private var adding: Set<String> = []
    @State private var drawn = Drawn()
    @State private var scale: CGFloat = 1
    @State private var offset: CGSize = .zero
    @State private var dragStart: CGSize?
    @State private var pinchStart: CGFloat?
    @State private var canvasSize: CGSize = .zero
    @State private var fitted = false
    @State private var laidOut = false
    @FocusState private var mapFocused: Bool

    private var paper: Paper? { model.paper(paperID) }

    var body: some View {
        NavigationStack {
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    content
                    footer
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                Divider()
                details
                    .frame(width: 300)
            }
            .navigationTitle("Citation Map")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
                }
                ToolbarItem(placement: .principal) {
                    Picker("View", selection: $mode) {
                        ForEach(Mode.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .accessibilityIdentifier("citationMap.mode")
                }
                ToolbarItem(placement: .automatic) {
                    Toggle("Show Similar Papers", isOn: $showSimilar)
                        .toggleStyle(.checkbox)
                        .help("Papers OpenAlex lists as similar: they are not citations")
                        .accessibilityIdentifier("citationMap.similar")
                }
                ToolbarItem(placement: .automatic) {
                    Button { Task { await lookUp(refresh: true) } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                        .disabled(looking || exploring != nil || rebuilding)
                        .help("Ask OpenAlex again (the map starts again from this paper)")
                }
            }
        }
        .frame(minWidth: 960, idealWidth: 1120, minHeight: 640, idealHeight: 780)
        .accessibilityIdentifier("citation-map-sheet")
        .task { await lookUp(refresh: false) }
        .task(id: "\(revision)-\(showSimilar)") { await relayout() }
    }

    // MARK: Map or list, and the states before there is one

    @ViewBuilder private var content: some View {
        if looking && map == nil {
            centered {
                HStack(spacing: 8) { ProgressView().controlSize(.small); Text("Asking OpenAlex…").foregroundStyle(.secondary) }
            }
        } else if let failed, map == nil {
            centered {
                VStack(spacing: 10) {
                    Label(failed, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary).multilineTextAlignment(.center)
                    Button("Try Again") { Task { await lookUp(refresh: true) } }
                }
                .padding(30)
            }
        } else if let map {
            if map.nodes.count <= 1 {
                centered { Text("OpenAlex lists no references, citing works or similar papers for this paper.").foregroundStyle(.secondary) }
            } else if mode == .list {
                list(map)
            } else if laidOut && drawn.nodes.count <= 1 && !showSimilar {
                centered {
                    VStack(spacing: 8) {
                        Text("OpenAlex lists only similar papers for this one.").foregroundStyle(.secondary)
                        Button("Show Similar Papers") { showSimilar = true }
                    }
                }
            } else {
                canvas(map)
            }
        } else {
            centered { Text("Sends this paper's DOI (or PubMed or arXiv id) to OpenAlex, the open catalogue of scholarly papers.").foregroundStyle(.secondary) }
        }
    }

    private func centered<V: View>(@ViewBuilder _ v: () -> V) -> some View {
        v().frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// Legend, then problems (visible) and notes (quiet).
    @ViewBuilder private var footer: some View {
        if let map, map.nodes.count > 1 {
            VStack(alignment: .leading, spacing: 6) {
                Divider()
                HStack(spacing: 16) {
                    legend(fill: true, "In your library")
                    legend(fill: false, "Not in your library")
                    HStack(spacing: 4) {
                        Image(systemName: "arrow.right").foregroundStyle(.secondary)
                        Text("cites")
                    }
                    HStack(spacing: 4) {
                        Text("- -").foregroundStyle(.secondary)
                        Text("similar (not a citation)")
                    }
                    .opacity(showSimilar ? 1 : 0.5)
                    Spacer()
                    if mode == .map {
                        Button { zoom(by: 1 / 1.25, at: nil) } label: { Image(systemName: "minus.magnifyingglass") }
                            .buttonStyle(.borderless).help("Zoom out (−)").accessibilityLabel("Zoom Out")
                        Button { zoom(by: 1.25, at: nil) } label: { Image(systemName: "plus.magnifyingglass") }
                            .buttonStyle(.borderless).help("Zoom in (+)").accessibilityLabel("Zoom In")
                        Button { fit() } label: { Image(systemName: "arrow.up.left.and.down.right.magnifyingglass") }
                            .buttonStyle(.borderless).help("Show the whole map (0)").accessibilityLabel("Show the Whole Map")
                    }
                }
                .font(.caption)
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Legend")
                ForEach(map.problems, id: \.self) { p in
                    Label(p, systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(.orange)
                }
                if !map.notes.isEmpty {
                    Text(map.notes.joined(separator: " ")).font(.caption).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, 14)
            .padding(.bottom, 10)
        }
    }

    private func legend(fill: Bool, _ text: String) -> some View {
        HStack(spacing: 4) {
            Circle()
                .fill(fill ? Color.luntaTeal : Color(nsColor: .textBackgroundColor))
                .overlay(Circle().strokeBorder(fill ? Color.luntaTeal : Color.gray, lineWidth: 1.5))
                .frame(width: 10, height: 10)
            Text(text)
        }
    }

    // MARK: The drawing

    private func toScreen(_ p: CGPoint, _ size: CGSize) -> CGPoint {
        CGPoint(x: size.width / 2 + offset.width + p.x * scale, y: size.height / 2 + offset.height + p.y * scale)
    }

    private func screenRadius(_ r: CGFloat) -> CGFloat { max(3, r * scale) }

    private func canvas(_ map: CitationMap) -> some View {
        GeometryReader { geo in
            let size = geo.size
            Canvas { ctx, size in draw(map, in: &ctx, size: size) }
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 3)
                        .onChanged { v in
                            if dragStart == nil { dragStart = offset }
                            if let s = dragStart { offset = CGSize(width: s.width + v.translation.width, height: s.height + v.translation.height) }
                        }
                        .onEnded { _ in dragStart = nil }
                )
                .simultaneousGesture(
                    MagnifyGesture()
                        .onChanged { v in
                            if pinchStart == nil { pinchStart = scale }
                            if let s = pinchStart { setScale(s * v.magnification, around: v.startLocation, size: size) }
                        }
                        .onEnded { _ in pinchStart = nil }
                )
                .onTapGesture(coordinateSpace: .local) { loc in
                    selected = node(at: loc, size: size)
                    mapFocused = true
                }
                .onContinuousHover(coordinateSpace: .local) { phase in
                    switch phase {
                    case .active(let loc): hovered = node(at: loc, size: size)
                    case .ended: hovered = nil
                    }
                }
                .background(ScrollWheelCatcher { e, loc in scrolled(e, at: loc, size: size) })
                .overlay { overlays(map, size: size) }
                .focusable()
                .focused($mapFocused)
                .onKeyPress(phases: .down) { press in key(press) }
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Citation map of “\(paper?.meta.title ?? "this paper")”")
                .accessibilityChildren { accessibleNodes(map, size: size) }
                .onAppear { canvasSize = size; if !fitted { fit() } }
                .onChange(of: size) { _, s in canvasSize = s }
        }
        .clipped()
    }

    private func draw(_ map: CitationMap, in ctx: inout GraphicsContext, size: CGSize) {
        let d = drawn
        let sel = selected.flatMap { d.at[$0] }
        // links first, under the papers
        for (a, b, similar) in d.edges {
            let p = toScreen(d.points[a], size), q = toScreen(d.points[b], size)
            let dx = q.x - p.x, dy = q.y - p.y
            let len = max((dx * dx + dy * dy).squareRoot(), 0.01)
            let ux = dx / len, uy = dy / len
            let ra = screenRadius(d.radii[a]) + 1, rb = screenRadius(d.radii[b]) + 1
            guard len > ra + rb + 2 else { continue }
            let start = CGPoint(x: p.x + ux * ra, y: p.y + uy * ra), end = CGPoint(x: q.x - ux * rb, y: q.y - uy * rb)
            let lit = sel != nil && (a == sel || b == sel)
            var line = Path()
            line.move(to: start)
            line.addLine(to: end)
            if similar {
                ctx.stroke(line, with: .color(lit ? Color.luntaTeal : Color.gray.opacity(0.55)),
                           style: StrokeStyle(lineWidth: lit ? 1.6 : 1, dash: [4, 4]))
            } else {
                let color = lit ? Color.luntaTeal : Color.secondary.opacity(0.5)
                ctx.stroke(line, with: .color(color), lineWidth: lit ? 1.6 : 1)
                // the arrowhead, at the cited paper
                let s: CGFloat = lit ? 8 : 7
                var head = Path()
                head.move(to: end)
                head.addLine(to: CGPoint(x: end.x - ux * s - uy * s * 0.5, y: end.y - uy * s + ux * s * 0.5))
                head.addLine(to: CGPoint(x: end.x - ux * s + uy * s * 0.5, y: end.y - uy * s - ux * s * 0.5))
                head.closeSubpath()
                ctx.fill(head, with: .color(color))
            }
        }
        // the papers
        let labels = scale >= 0.55
        for (i, ni) in d.nodes.enumerated() where ni < map.nodes.count {
            let n = map.nodes[ni]
            let c = toScreen(d.points[i], size)
            let r = screenRadius(d.radii[i])
            let circle = Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r))
            if inLibrary(n) != nil {
                ctx.fill(circle, with: .color(.luntaTeal))
            } else {
                ctx.fill(circle, with: .color(Color(nsColor: .textBackgroundColor)))
                ctx.stroke(circle, with: .color(.gray), lineWidth: 1.5)
            }
            if n.seed {
                let ring = Path(ellipseIn: CGRect(x: c.x - r - 4, y: c.y - r - 4, width: 2 * r + 8, height: 2 * r + 8))
                ctx.stroke(ring, with: .color(.luntaCopper), lineWidth: 2)
            }
            if i == sel {
                let ring = Path(ellipseIn: CGRect(x: c.x - r - 4, y: c.y - r - 4, width: 2 * r + 8, height: 2 * r + 8))
                ctx.stroke(ring, with: .color(.luntaHighlight), lineWidth: 3)
            }
            if n.explored && !n.seed {
                // explored: a small dot in the middle
                let dot = Path(ellipseIn: CGRect(x: c.x - 2, y: c.y - 2, width: 4, height: 4))
                ctx.fill(dot, with: .color(inLibrary(n) != nil ? .white : .gray))
            }
            if labels || n.seed || i == sel {
                let t = Text(label(n)).font(n.seed ? .caption.weight(.semibold) : .caption2)
                    .foregroundColor(i == sel ? .primary : .secondary)
                ctx.draw(t, at: CGPoint(x: c.x, y: c.y + r + 3), anchor: .top)
            }
        }
    }

    /// The full title on hover, and progress on the paper being explored.
    @ViewBuilder private func overlays(_ map: CitationMap, size: CGSize) -> some View {
        ZStack(alignment: .topLeading) {
            if let k = exploring, let i = drawn.at[k], i < drawn.points.count {
                let c = toScreen(drawn.points[i], size)
                ProgressView().controlSize(.small)
                    .position(x: c.x, y: c.y)
                    .accessibilityLabel("Exploring")
            }
            if let k = hovered ?? selected, let i = drawn.at[k], i < drawn.nodes.count, drawn.nodes[i] < map.nodes.count {
                let n = map.nodes[drawn.nodes[i]]
                let c = toScreen(drawn.points[i], size)
                let r = screenRadius(drawn.radii[i])
                Text(n.hit.meta.title)
                    .font(.caption)
                    .lineLimit(3)
                    .frame(width: 260, alignment: .leading)
                    .padding(8)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .shadow(color: .black.opacity(0.12), radius: 4, y: 1)
                    .fixedSize()
                    .position(x: min(max(c.x, 140), max(size.width - 140, 140)), y: c.y - r - 40 < 40 ? c.y + r + 52 : c.y - r - 40)
                    .accessibilityHidden(true)
            }
        }
        .allowsHitTesting(false)
    }

    private func accessibleNodes(_ map: CitationMap, size: CGSize) -> some View {
        ZStack(alignment: .topLeading) {
            ForEach(Array(drawn.nodes.enumerated()), id: \.offset) { i, ni in
                if ni < map.nodes.count, i < drawn.points.count {
                    let n = map.nodes[ni]
                    let c = toScreen(drawn.points[i], size)
                    let r = screenRadius(drawn.radii[i])
                    Rectangle()
                        .frame(width: 2 * r, height: 2 * r)
                        .position(x: c.x, y: c.y)
                        .accessibilityLabel(accessibleLabel(n))
                        .accessibilityAddTraits(selected == n.key ? [.isButton, .isSelected] : .isButton)
                        .accessibilityAction { selected = n.key }
                }
            }
        }
    }

    // MARK: Pan, zoom, picking, keys

    private func node(at loc: CGPoint, size: CGSize) -> String? {
        guard let map else { return nil }
        var best: (Int, CGFloat)?
        for i in drawn.nodes.indices {
            let c = toScreen(drawn.points[i], size)
            let dist = ((c.x - loc.x) * (c.x - loc.x) + (c.y - loc.y) * (c.y - loc.y)).squareRoot()
            if dist <= screenRadius(drawn.radii[i]) + 5, best == nil || dist < best!.1 { best = (i, dist) }
        }
        guard let b = best, drawn.nodes[b.0] < map.nodes.count else { return nil }
        return map.nodes[drawn.nodes[b.0]].key
    }

    private func setScale(_ s: CGFloat, around loc: CGPoint?, size: CGSize) {
        let new = min(4, max(0.15, s))
        let at = loc ?? CGPoint(x: size.width / 2, y: size.height / 2)
        // keep the point under `at` where it is
        let wx = (at.x - size.width / 2 - offset.width) / scale, wy = (at.y - size.height / 2 - offset.height) / scale
        offset = CGSize(width: at.x - size.width / 2 - wx * new, height: at.y - size.height / 2 - wy * new)
        scale = new
    }

    private func zoom(by f: CGFloat, at loc: CGPoint?) { setScale(scale * f, around: loc, size: canvasSize) }

    /// A trackpad's two-finger scroll moves the map; a mouse wheel, or scrolling with ⌘ or ⌥, zooms.
    private func scrolled(_ e: NSEvent, at loc: CGPoint, size: CGSize) {
        let zooming = !e.hasPreciseScrollingDeltas || !e.modifierFlags.intersection([.command, .option]).isEmpty
        if zooming {
            let dy = e.scrollingDeltaY * (e.hasPreciseScrollingDeltas ? 0.01 : 0.1)
            setScale(scale * exp(dy), around: loc, size: size)
        } else {
            offset = CGSize(width: offset.width + e.scrollingDeltaX, height: offset.height + e.scrollingDeltaY)
        }
    }

    /// Shows the whole map.
    private func fit() {
        guard canvasSize.width > 0, drawn.nodes.count > 0 else { return }
        let b = drawn.bounds
        let s = min(1.4, max(0.15, min(canvasSize.width / max(b.width, 1), canvasSize.height / max(b.height, 1)) * 0.95))
        scale = s
        offset = CGSize(width: -b.midX * s, height: -b.midY * s)
        fitted = true
    }

    /// Tab and the arrow keys go from paper to paper (in the map's order); Return opens a paper in
    /// the library or explores one that isn't; + and − zoom, 0 shows the whole map.
    private func key(_ press: KeyPress) -> KeyPress.Result {
        guard let map else { return .ignored }
        let keys = drawn.nodes.compactMap { $0 < map.nodes.count ? map.nodes[$0].key : nil }
        guard !keys.isEmpty else { return .ignored }
        let now = selected.flatMap { keys.firstIndex(of: $0) }
        switch press.key {
        case .tab, .rightArrow, .downArrow, .leftArrow, .upArrow:
            let back = press.key == .leftArrow || press.key == .upArrow || (press.key == .tab && press.modifiers.contains(.shift))
            let next = now.map { back ? $0 - 1 : $0 + 1 } ?? (back ? keys.count - 1 : 0)
            if next < 0 || next >= keys.count {
                if press.key == .tab { selected = nil; return .ignored }   // on out of the map
                return .handled
            }
            selected = keys[next]
            return .handled
        case .return:
            guard let k = selected, let n = map.nodes.first(where: { $0.key == k }) else { return .ignored }
            if let id = inLibrary(n) { openWindow(value: id) } else if n.explorable && !n.explored { explore(k) }
            return .handled
        default:
            switch press.characters {
            case "+", "=": zoom(by: 1.25, at: nil); return .handled
            case "-": zoom(by: 1 / 1.25, at: nil); return .handled
            case "0": fit(); return .handled
            default: return .ignored
            }
        }
    }

    // MARK: The list (the keyboard and screen-reader path)

    private struct Group: Identifiable {
        let id: String
        let title: String
        let keys: [String]
    }

    private func groups(_ map: CitationMap) -> [Group] {
        let shown = Set(map.nodes.filter { showSimilar || !$0.onlySimilar }.map(\.key))
        var out: [Group] = []
        for n in map.nodes where n.explored && shown.contains(n.key) {
            let name = label(n)
            let refs = map.edges.filter { $0.link == .cites && $0.from == n.key && shown.contains($0.to) }.map(\.to)
            let citing = map.edges.filter { $0.link == .cites && $0.to == n.key && shown.contains($0.from) }.map(\.from)
            if !refs.isEmpty { out.append(Group(id: "r-\(n.key)", title: "References of \(name)", keys: refs)) }
            if !citing.isEmpty { out.append(Group(id: "c-\(n.key)", title: "Cited by \(name)", keys: citing)) }
            if showSimilar {
                let similar = map.edges.filter { $0.link == .similar && ($0.from == n.key || $0.to == n.key) }
                    .map { $0.from == n.key ? $0.to : $0.from }.filter { shown.contains($0) }
                if !similar.isEmpty { out.append(Group(id: "s-\(n.key)", title: "Similar to \(name)", keys: similar)) }
            }
        }
        return out
    }

    private func list(_ map: CitationMap) -> some View {
        let byKey = Dictionary(map.nodes.map { ($0.key, $0) }, uniquingKeysWith: { a, _ in a })
        return List {
            if let seed = map.nodes.first(where: \.seed) {
                Section("This Paper") { row(seed) }
            }
            ForEach(groups(map)) { g in
                Section(g.title) {
                    ForEach(g.keys, id: \.self) { k in
                        if let n = byKey[k] { row(n) }
                    }
                }
            }
        }
        .accessibilityIdentifier("citationMap.list")
    }

    private func row(_ n: MapNode) -> some View {
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Text(n.hit.meta.title).font(.body.weight(.medium)).lineLimit(3)
                Text([n.hit.meta.authorLine, n.hit.meta.journal, n.hit.meta.year].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                HStack(spacing: 4) {
                    if inLibrary(n) != nil { Pill(text: "In your library", icon: "checkmark.circle.fill") }
                    if n.hit.citedBy > 0 { Pill(text: "Cited \(n.hit.citedBy)", color: .secondary) }
                    if n.explored && !n.seed { Pill(text: "Explored", color: .secondary) }
                }
                if let e = exploreFailed[n.key] {
                    Label(e, systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(.orange)
                }
            }
            Spacer(minLength: 6)
            actions(n, compact: true)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .onTapGesture { selected = n.key }
        .listRowBackground(selected == n.key ? Color.luntaTeal.opacity(0.10) : Color.clear)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(accessibleLabel(n))
        .accessibilityAction(named: "Show Details") { selected = n.key }
    }

    // MARK: Details of the paper selected

    @ViewBuilder private var details: some View {
        if let k = selected, let n = map?.nodes.first(where: { $0.key == k }) {
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 6) {
                        if inLibrary(n) != nil {
                            Pill(text: "In your library", icon: "checkmark.circle.fill")
                        } else {
                            Pill(text: "Not in your library", icon: "globe")
                        }
                        if n.seed { Pill(text: "This paper", color: .luntaCopper) }
                    }
                    Text(n.hit.meta.title).font(.title3.weight(.semibold)).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                    if !n.hit.meta.authors.isEmpty {
                        Text(n.hit.meta.authors.prefix(12).joined(separator: ", ") + (n.hit.meta.authors.count > 12 ? " et al." : ""))
                            .font(.callout).foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    let place = [n.hit.meta.journal, n.hit.meta.year].filter { !$0.isEmpty }.joined(separator: " · ")
                    if !place.isEmpty { Text(place).font(.caption).foregroundStyle(.secondary) }
                    Text(n.hit.citedBy == 1 ? "Cited 1 time" : "Cited \(n.hit.citedBy) times").font(.caption).foregroundStyle(.secondary)
                    if !n.seed, let rel = relation(n) {
                        Text(rel.prefix(1).uppercased() + rel.dropFirst()).font(.caption).foregroundStyle(.secondary)
                    }
                    actions(n, compact: false).padding(.top, 4)
                    if n.explored {
                        Text(n.seed ? "Its references and the works citing it are on the map." : "Its connections are on the map.")
                            .font(.caption).foregroundStyle(.secondary)
                    } else if !n.explorable {
                        Text("Its connections can't be looked up: it has no DOI, PubMed ID or arXiv id, or it is kept from online lookups.")
                            .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                    if let e = exploreFailed[n.key] {
                        Label(e, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .accessibilityIdentifier("citationMap.details")
        } else {
            VStack(spacing: 8) {
                Image(systemName: "point.3.connected.trianglepath.dotted").font(.largeTitle).foregroundStyle(.secondary)
                Text("Select a paper on the map to see it here. Explore Connections adds its own references and the works citing it.")
                    .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
            }
            .padding(20)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    /// Open or Add to Library, and Explore Connections.
    @ViewBuilder private func actions(_ n: MapNode, compact: Bool) -> some View {
        let layout = compact ? AnyLayout(HStackLayout(spacing: 8)) : AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
        layout {
            if let id = inLibrary(n) {
                Button { openWindow(value: id) } label: { Label("Open", systemImage: "book") }
                    .modifier(MapButton(compact: compact, prominent: true))
                    .help("Open this paper")
            } else if adding.contains(n.key) || model.discoverAdding.contains(LibraryModel.hitKey(n.hit)) {
                HStack(spacing: 6) { ProgressView().controlSize(.small); if !compact { Text("Adding…").foregroundStyle(.secondary) } }
            } else if !n.hit.meta.doi.isEmpty || !n.hit.meta.pmid.isEmpty {
                Button { add(n) } label: { Label("Add to Library", systemImage: "plus") }
                    .modifier(MapButton(compact: compact, prominent: true))
                    .help("Add to your library")
            }
            if n.explorable && !n.explored {
                if exploring == n.key {
                    HStack(spacing: 6) { ProgressView().controlSize(.small); if !compact { Text("Asking OpenAlex…").foregroundStyle(.secondary) } }
                } else {
                    Button { explore(n.key) } label: { Label("Explore Connections", systemImage: "point.3.connected.trianglepath.dotted") }
                        .modifier(MapButton(compact: compact, prominent: false))
                        .disabled(exploring != nil || rebuilding)
                        .help("Add its references and the works citing it to the map")
                }
            }
        }
    }

    private struct MapButton: ViewModifier {
        let compact: Bool
        let prominent: Bool
        func body(content: Content) -> some View {
            if compact {
                content.labelStyle(.iconOnly).font(.title3).buttonStyle(.borderless).foregroundStyle(Color.luntaTeal)
            } else if prominent {
                content.buttonStyle(.borderedProminent).tint(.luntaTealFill)
            } else {
                content.buttonStyle(.bordered).tint(.luntaTeal)
            }
        }
    }

    // MARK: Words

    private func inLibrary(_ n: MapNode) -> String? {
        if let id = n.hit.inLibrary, !id.isEmpty { return id }
        return model.libraryID(of: n.hit)
    }

    private func label(_ n: MapNode) -> String {
        MapLayout.label(authors: n.hit.meta.authors, year: n.hit.meta.year, title: n.hit.meta.title)
    }

    /// How the paper is linked to the seed ("cites the paper"), else to the first explored paper it
    /// is linked to ("cited by Jäkel 2019").
    private func relation(_ n: MapNode) -> String? {
        guard let map, let seed = map.nodes.first(where: \.seed) else { return nil }
        let edges = map.edges.filter { showSimilar || $0.link != .similar }
        func words(_ e: MapEdge, _ other: String) -> String {
            if e.link == .similar { return "similar to \(other)" }
            return e.from == n.key ? "cites \(other)" : "cited by \(other)"
        }
        if let e = edges.first(where: { ($0.from == n.key && $0.to == seed.key) || ($0.to == n.key && $0.from == seed.key) }) {
            return words(e, "the paper")
        }
        for e in edges where e.from == n.key || e.to == n.key {
            let k = e.from == n.key ? e.to : e.from
            if let o = map.nodes.first(where: { $0.key == k && $0.explored }) { return words(e, label(o)) }
        }
        return nil
    }

    /// "Jäkel 2019, in your library, cites the paper".
    private func accessibleLabel(_ n: MapNode) -> String {
        var parts = [label(n)]
        if n.seed {
            parts.append("the paper this map is of")
        }
        parts.append(inLibrary(n) != nil ? "in your library" : "not in your library")
        if !n.seed, let r = relation(n) { parts.append(r) }
        if n.explored && !n.seed { parts.append("explored") }
        if exploring == n.key { parts.append("exploring") }
        return parts.joined(separator: ", ")
    }

    // MARK: Asking OpenAlex

    private func lookUp(refresh: Bool) async {
        looking = true
        failed = nil
        let lib = model.lib
        let id = paperID
        do {
            let m = try await Task.detached { try lib.citationMap(id: id, refresh: refresh) }.value
            map = m
            exploreFailed = [:]
            if let k = selected, !m.nodes.contains(where: { $0.key == k }) { selected = nil }
            fitted = false
            revision += 1
        } catch {
            // the core's words: kept from online lookups, no id, OpenAlex doesn't have it, or not reached
            if map == nil { failed = error.readable }
        }
        looking = false
    }

    /// Adds the paper's connections to the map; the selection stays, an error is shown in the panel.
    private func explore(_ key: String) {
        guard exploring == nil, !rebuilding, let m = map else { return }
        exploring = key
        exploreFailed[key] = nil
        let lib = model.lib
        Task {
            do {
                var new = try await Task.detached { try lib.citationMapExplore(map: m, key: key, refresh: false) }.value
                // papers added to the library while it was asked stay marked
                if let now = map {
                    for i in new.nodes.indices where new.nodes[i].hit.inLibrary == nil {
                        if let id = now.nodes.first(where: { $0.key == new.nodes[i].key })?.hit.inLibrary { new.nodes[i].hit.inLibrary = id }
                    }
                }
                map = new
                revision += 1
            } catch {
                exploreFailed[key] = error.readable
            }
            exploring = nil
        }
    }

    /// Adds it as the Citations dialog does; the map shows it as in the library at once, then is
    /// made again from the core's kept lookups, so the paper has its library key there (the core
    /// names a library paper "lib:<id>": without this, exploring a paper that cites it later would
    /// add it a second time).
    private func add(_ n: MapNode) {
        let key = n.key
        adding.insert(key)
        Task {
            if let id = await model.addDiscovered(n.hit), var m = map, let i = m.nodes.firstIndex(where: { $0.key == key }) {
                m.nodes[i].hit.inLibrary = id
                map = m   // no new layout: only its colour changes
                await rebuild()
            }
            adding.remove(key)
        }
    }

    /// The map made again: the seed's, then each paper explored on it, in the same order, from what
    /// the core kept of OpenAlex's answers (refresh: false). A paper whose key changed (added to the
    /// library) is found again by its DOI or PubMed ID. Nothing changes if any step fails.
    private func rebuild() async {
        guard exploring == nil, !rebuilding, let old = map else { return }
        rebuilding = true
        defer { rebuilding = false }
        let explored = old.nodes.filter { $0.explored && !$0.seed }
        let lib = model.lib
        let id = paperID
        let made: (CitationMap, [String: String])? = await Task.detached {
            guard var m = try? lib.citationMap(id: id, refresh: false) else { return nil }
            var renamed: [String: String] = [:]
            for o in explored {
                let doi = o.hit.meta.doi.lowercased(), pmid = o.hit.meta.pmid
                guard let k = m.nodes.first(where: { $0.key == o.key })?.key
                    ?? m.nodes.first(where: { (!doi.isEmpty && $0.hit.meta.doi.lowercased() == doi) || (!pmid.isEmpty && $0.hit.meta.pmid == pmid) })?.key
                else { continue }
                if k != o.key { renamed[o.key] = k }
                guard let next = try? lib.citationMapExplore(map: m, key: k, refresh: false) else { return nil }
                m = next
            }
            return (m, renamed)
        }.value
        guard let made, exploring == nil else { return }
        let (m, renamed) = made
        if let s = selected { selected = renamed[s] ?? s }
        for (a, b) in renamed { if let e = exploreFailed.removeValue(forKey: a) { exploreFailed[b] = e } }
        map = m
        revision += 1
    }

    /// Lays out the papers shown (off the main thread: up to 300 papers).
    private func relayout() async {
        guard let map else { drawn = Drawn(); return }
        let all = map.nodes.map {
            MapLayoutNode(key: $0.key, seed: $0.seed, explored: $0.explored, year: MapLayout.year($0.hit.meta.date),
                          citedBy: $0.hit.citedBy, onlySimilar: $0.onlySimilar)
        }
        let links = map.edges.map { MapLayoutEdge(from: $0.from, to: $0.to, similar: $0.link == .similar) }
        let (nodes, edges) = MapLayout.visible(all, links, showSimilar: showSimilar)
        let points = await Task.detached(priority: .userInitiated) { MapLayout.layout(nodes, edges) }.value
        guard !Task.isCancelled else { return }
        var d = Drawn()
        var where_: [String: Int] = [:]
        for (i, n) in map.nodes.enumerated() where where_[n.key] == nil { where_[n.key] = i }
        for (i, v) in nodes.enumerated() {
            d.at[v.key] = i
            d.nodes.append(where_[v.key] ?? 0)
            d.points.append(CGPoint(x: points[i].x, y: points[i].y))
            d.radii.append(CGFloat(MapLayout.nodeRadius(citedBy: v.citedBy, seed: v.seed)))
        }
        d.edges = edges.compactMap { e in
            guard let a = d.at[e.from], let b = d.at[e.to] else { return nil }
            return (a, b, e.similar)
        }
        let box = MapLayout.bounds(points, nodes)
        d.bounds = CGRect(x: box.min.x, y: box.min.y, width: box.max.x - box.min.x, height: box.max.y - box.min.y)
        drawn = d
        laidOut = true
        if let k = selected, d.at[k] == nil { selected = nil }   // hidden with the similar papers
        if !fitted { fit() }
    }
}

// MARK: - Scroll wheel and trackpad scrolling over the map

/// Scroll events over this view, to pan and zoom the map (SwiftUI has no scroll-wheel gesture on
/// macOS 15). A local event monitor sees them before the window does; events elsewhere pass on.
private struct ScrollWheelCatcher: NSViewRepresentable {
    let onScroll: (NSEvent, CGPoint) -> Void

    final class Catcher: NSView {
        var onScroll: ((NSEvent, CGPoint) -> Void)?
        private var monitor: Any?
        override var isFlipped: Bool { true }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor); self.monitor = nil }
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] e in
                guard let self, let w = self.window, e.window === w else { return e }
                let p = self.convert(e.locationInWindow, from: nil)
                guard self.bounds.contains(p) else { return e }
                self.onScroll?(e, p)
                return nil
            }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }   // clicks go to the map

        deinit { if let monitor { NSEvent.removeMonitor(monitor) } }
    }

    func makeNSView(context: Context) -> Catcher {
        let v = Catcher()
        v.onScroll = onScroll
        return v
    }

    func updateNSView(_ v: Catcher, context: Context) { v.onScroll = onScroll }
}
