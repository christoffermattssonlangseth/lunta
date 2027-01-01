// Citation Map… (issue #3): a paper's references and the works citing it drawn as a map, grown by
// exploring papers on it (core: citation_map, citation_map_explore in citation_map.rs). In Network the seed is
// in the middle. An arrow goes from the citing paper to the cited one; papers in the library are
// filled, the rest outlined. Similar papers (not citations) are shown only when asked for. A missing
// abstract is looked up only on selection. The layout is in CitationMapLayout.swift. List shows
// the same connections as text: every action on the map can be done from the list too.
//
// This file is what the Mac and the iPhone/iPad share: the map's state and the calls to OpenAlex
// (CitationMapState), the drawing, the list, the details of the paper selected and its buttons.
// The windows around them are Mac/CitationMap.swift (a sheet with a side panel; hover, scroll
// wheel and keys) and iOS/CitationMap.swift (full screen on a phone with the details as a card at
// the bottom, a side panel on an iPad; pinch, drag, tap, double-tap).

import SwiftUI
import LuntaCore
#if os(macOS)
import AppKit
#endif

/// Whether a paper can be mapped: OpenAlex can be asked about it (DOI, PubMed ID or arXiv id) and
/// it isn't kept from online lookups.
func canMap(_ p: Paper) -> Bool { canConnect(p) && !p.noLookups }

/// The papers shown and where they are (from MapLayout), as indices into the map's nodes.
struct CitationMapDrawn {
    var nodes: [Int] = []
    var points: [CGPoint] = []
    var ticks: [MapLayout.Tick] = []
    var radii: [CGFloat] = []
    /// (from, to, similar) as positions in `nodes`.
    var edges: [(Int, Int, Bool)] = []
    var bounds = CGRect(x: -100, y: -100, width: 200, height: 200)
    /// position in `nodes` of a node key
    var at: [String: Int] = [:]
    /// The papers labelled even when the whole map is in view (MapLayout.keyLabels).
    var keyLabels: Set<String> = []
}

enum CitationMapMode: String, CaseIterable, Identifiable {
    case network = "Network", timeline = "Timeline", list = "List"
    var id: String { rawValue }
}

// MARK: - The map's state

@MainActor
final class CitationMapState: ObservableObject {
    let paperID: String
    /// The library (set by the window before the first lookup).
    weak var library: LibraryModel?

    @Published var map: CitationMap?
    @Published var revision = 0
    @Published var looking = false
    @Published var failed: String?
    @Published var showSimilar = false
    @Published var mode: CitationMapMode = UserDefaults.standard.bool(forKey: "citationMap.timeline") ? .timeline : .network {
        didSet {
            if mode != .list {
                UserDefaults.standard.set(mode == .timeline, forKey: "citationMap.timeline")
                fitted = false
            }
        }
    }
    private var lookingForAbstract = Set<String>()
    @Published var selected: String?
    @Published var hovered: String?
    @Published var exploring: String?
    @Published var exploreFailed: [String: String] = [:]
    @Published var adding: Set<String> = []
    @Published var drawn = CitationMapDrawn()
    @Published var scale: CGFloat = 1
    @Published var offset: CGSize = .zero
    @Published var laidOut = false
    var canvasSize: CGSize = .zero
    var fitted = false
    var adjusted = false

    init(paperID: String) { self.paperID = paperID }

    var paper: Paper? { library?.paper(paperID) }

    /// The node of a key.
    func node(_ key: String?) -> MapNode? {
        guard let key else { return nil }
        return map?.nodes.first { $0.key == key }
    }

    /// The request belongs to the paper, not the panel (selection can change while it runs).
    func loadAbstract(_ n: MapNode) async {
        guard !n.abstractChecked, let lib = library?.lib, lookingForAbstract.insert(n.key).inserted else { return }
        defer { lookingForAbstract.remove(n.key) }
        let text = await Task.detached { (try? lib.mapAbstract(meta: n.hit.meta)) ?? "" }.value
        guard var m = map, let i = m.nodes.firstIndex(where: { $0.key == n.key }), !m.nodes[i].abstractChecked else { return }
        m.nodes[i].hit.meta.abstractText = text
        m.nodes[i].abstractChecked = true
        map = m
    }

    // MARK: Words

    func inLibrary(_ n: MapNode) -> String? {
        if let id = n.hit.inLibrary, !id.isEmpty { return id }
        return library?.libraryID(of: n.hit)
    }

    func label(_ n: MapNode) -> String {
        MapLayout.label(authors: n.hit.meta.authors, year: n.hit.meta.year, title: n.hit.meta.title)
    }

    /// How the paper is linked to the seed ("cites the paper"), else to the first explored paper it
    /// is linked to ("cited by Jäkel 2019").
    func relation(_ n: MapNode) -> String? {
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
    func accessibleLabel(_ n: MapNode) -> String {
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

    /// Papers can be added when they have a DOI or PubMed ID (as in the Citations dialog).
    func canAdd(_ n: MapNode) -> Bool { !n.hit.meta.doi.isEmpty || !n.hit.meta.pmid.isEmpty }

    func isAdding(_ n: MapNode) -> Bool {
        adding.contains(n.key) || (library?.discoverAdding.contains(LibraryModel.hitKey(n.hit)) ?? false)
    }

    // MARK: The list's groups

    struct Group: Identifiable {
        let id: String
        let title: String
        let keys: [String]
    }

    func groups(_ map: CitationMap) -> [Group] {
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

    // MARK: Pan, zoom, picking

    func toScreen(_ p: CGPoint, _ size: CGSize) -> CGPoint {
        CGPoint(x: size.width / 2 + offset.width + p.x * scale, y: size.height / 2 + offset.height + p.y * scale)
    }

    func screenRadius(_ r: CGFloat) -> CGFloat {
        // At Fit even the minimum dot must fit between neighbouring timeline rows.
        let minimum = drawn.ticks.isEmpty ? 3 : min(3, 32 * scale)
        return max(minimum, r * scale)
    }

    /// The key of the paper at a point of the map (within `slop` of its circle).
    func node(at loc: CGPoint, size: CGSize, slop: CGFloat = 5) -> String? {
        guard let map else { return nil }
        var best: (Int, CGFloat)?
        for i in drawn.nodes.indices {
            let c = toScreen(drawn.points[i], size)
            let dist = ((c.x - loc.x) * (c.x - loc.x) + (c.y - loc.y) * (c.y - loc.y)).squareRoot()
            if dist <= screenRadius(drawn.radii[i]) + slop, best == nil || dist < best!.1 { best = (i, dist) }
        }
        guard let b = best, drawn.nodes[b.0] < map.nodes.count else { return nil }
        return map.nodes[drawn.nodes[b.0]].key
    }

    func setScale(_ s: CGFloat, around loc: CGPoint?, size: CGSize) {
        adjusted = true
        let new = min(4, max(min(scale, 0.15), s))
        let at = loc ?? CGPoint(x: size.width / 2, y: size.height / 2)
        // keep the point under `at` where it is
        let wx = (at.x - size.width / 2 - offset.width) / scale, wy = (at.y - size.height / 2 - offset.height) / scale
        offset = CGSize(width: at.x - size.width / 2 - wx * new, height: at.y - size.height / 2 - wy * new)
        scale = new
    }

    func zoom(by f: CGFloat, at loc: CGPoint?) { setScale(scale * f, around: loc, size: canvasSize) }

    /// Shows the whole map.
    func fit() {
        guard canvasSize.width > 0, canvasSize.height > 0, drawn.nodes.count > 0 else { return }
        let b = drawn.bounds
        let timeline = !drawn.ticks.isEmpty
        let width = max(1, canvasSize.width - (timeline ? 60 : 0))
        let height = max(1, canvasSize.height - (timeline ? 40 : 0))
        let s = min(1.4, max(timeline ? 0.0001 : 0.15, min(width / max(b.width, 1), height / max(b.height, 1)) * 0.95))
        scale = s
        offset = CGSize(width: -b.midX * s, height: -b.midY * s)
        fitted = true
        adjusted = false
    }

    // MARK: Asking OpenAlex

    func lookUp(refresh: Bool) async {
        guard let lib = library?.lib else { return }
        looking = true
        failed = nil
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
    func explore(_ key: String) {
        guard exploring == nil, let m = map, let lib = library?.lib else { return }
        exploring = key
        exploreFailed[key] = nil
        Task {
            do {
                var new = try await Task.detached { try lib.citationMapExplore(map: m, key: key, refresh: false) }.value
                // papers added to the library while it was asked stay marked
                if let now = map {
                    for i in new.nodes.indices {
                        guard let old = now.nodes.first(where: { $0.key == new.nodes[i].key }) else { continue }
                        if new.nodes[i].hit.inLibrary == nil { new.nodes[i].hit.inLibrary = old.hit.inLibrary }
                        if old.abstractChecked && !new.nodes[i].abstractChecked {
                            new.nodes[i].hit.meta.abstractText = old.hit.meta.abstractText
                            new.nodes[i].abstractChecked = true
                        }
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

    /// Adds it as the Citations dialog does; the map shows it as in the library at once. No new
    /// layout: only its colour changes. The key stays; the core matches the paper to this node
    /// when an Explore finds it again (citation_map.rs, node).
    func add(_ n: MapNode) {
        guard let library else { return }
        let key = n.key
        adding.insert(key)
        Task {
            if let id = await library.addDiscovered(n.hit), var m = map, let i = m.nodes.firstIndex(where: { $0.key == key }) {
                m.nodes[i].hit.inLibrary = id
                map = m
            }
            adding.remove(key)
        }
    }

    /// Lays out the papers shown (off the main thread: up to 300 papers).
    func relayout() async {
        guard let map else { drawn = CitationMapDrawn(); return }
        if !showSimilar, node(selected)?.onlySimilar == true { selected = nil }
        guard mode != .list else { return }
        let all = map.nodes.map {
            MapLayoutNode(key: $0.key, seed: $0.seed, explored: $0.explored, year: MapLayout.year($0.hit.meta.date),
                          citedBy: $0.hit.citedBy, onlySimilar: $0.onlySimilar)
        }
        let links = map.edges.map { MapLayoutEdge(from: $0.from, to: $0.to, similar: $0.link == .similar) }
        let (nodes, edges) = MapLayout.visible(all, links, showSimilar: showSimilar)
        let timeline = mode == .timeline
        let (points, ticks) = await Task.detached(priority: .userInitiated) {
            if timeline { return MapLayout.timeline(nodes) }
            return (points: MapLayout.layout(nodes, edges), ticks: [MapLayout.Tick]())
        }.value
        guard !Task.isCancelled else { return }
        var d = CitationMapDrawn()
        d.ticks = ticks
        d.keyLabels = MapLayout.keyLabels(nodes)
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
        let changedLayout = drawn.ticks.isEmpty != d.ticks.isEmpty
        drawn = d
        laidOut = true
        if let k = selected, d.at[k] == nil { selected = nil }   // hidden with the similar papers
        if timeline || changedLayout || !fitted { fit() }
    }
}

extension Color {
    /// The inside of a paper not in the library (the page's own background).
    static var mapPaperBackground: Color {
        #if os(macOS)
        Color(nsColor: .textBackgroundColor)
        #else
        Color(uiColor: .systemBackground)
        #endif
    }
}

// MARK: - Map or list, and the states before there is one

struct CitationMapContent: View {
    @ObservedObject var state: CitationMapState
    /// Opens a paper in the library.
    let open: (String) -> Void

    var body: some View {
        if state.looking && state.map == nil {
            centered {
                HStack(spacing: 8) { ProgressView().controlSize(.small); Text("Asking OpenAlex…").foregroundStyle(.secondary) }
            }
        } else if let failed = state.failed, state.map == nil {
            centered {
                VStack(spacing: 10) {
                    Label(failed, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary).multilineTextAlignment(.center)
                    Button("Try Again") { Task { await state.lookUp(refresh: true) } }
                }
                .padding(30)
            }
        } else if let map = state.map {
            if map.nodes.count <= 1 {
                centered {
                    Text("OpenAlex lists no references, citing works or similar papers for this paper.")
                        .foregroundStyle(.secondary).multilineTextAlignment(.center).padding(30)
                }
            } else if state.mode == .list {
                CitationMapList(state: state, open: open)
            } else if state.laidOut && state.drawn.nodes.count <= 1 && !state.showSimilar {
                centered {
                    VStack(spacing: 8) {
                        Text("OpenAlex lists only similar papers for this one.").foregroundStyle(.secondary)
                        Button("Show Similar Papers") { state.showSimilar = true }
                    }
                    .padding(30)
                }
            } else {
                VStack(spacing: 0) {
                    CitationMapCanvas(state: state, map: map, open: open)
                    if state.mode == .timeline { CitationYearAxis(state: state) }
                }
            }
        } else {
            centered {
                Text("Sends this paper's DOI (or PubMed or arXiv id) to OpenAlex, the open catalogue of scholarly papers.")
                    .foregroundStyle(.secondary).multilineTextAlignment(.center).padding(30)
            }
        }
    }

    private func centered<V: View>(@ViewBuilder _ v: () -> V) -> some View {
        v().frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// MARK: - Legend, problems and notes

struct CitationMapFooter: View {
    @ObservedObject var state: CitationMapState

    var body: some View {
        if let map = state.map, map.nodes.count > 1 {
            VStack(alignment: .leading, spacing: 6) {
                Divider()
                HStack(alignment: .top, spacing: 16) {
                    #if os(macOS)
                    HStack(spacing: 16) { legendItems }
                    #else
                    WrapLayout(spacing: 12) { legendItems }
                    #endif
                    Spacer(minLength: 0)
                    if state.mode != .list {
                        HStack(spacing: 16) {
                            Button { state.zoom(by: 1 / 1.25, at: nil) } label: { Image(systemName: "minus.magnifyingglass") }
                                .buttonStyle(.borderless).help("Zoom out (−)").accessibilityLabel("Zoom Out")
                            Button { state.zoom(by: 1.25, at: nil) } label: { Image(systemName: "plus.magnifyingglass") }
                                .buttonStyle(.borderless).help("Zoom in (+)").accessibilityLabel("Zoom In")
                            Button { state.fit() } label: { Image(systemName: "arrow.up.left.and.down.right.magnifyingglass") }
                                .buttonStyle(.borderless).help("Show the whole map (0)").accessibilityLabel("Show the Whole Map")
                        }
                        #if os(iOS)
                        .font(.body)
                        #endif
                    }
                }
                .font(.caption)
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Legend")
                ForEach(map.problems, id: \.self) { p in
                    Label(p, systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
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

    @ViewBuilder private var legendItems: some View {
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
        .opacity(state.showSimilar ? 1 : 0.5)
    }

    private func legend(fill: Bool, _ text: String) -> some View {
        HStack(spacing: 4) {
            Circle()
                .fill(fill ? Color.luntaTeal : Color.mapPaperBackground)
                .overlay(Circle().strokeBorder(fill ? Color.luntaTeal : Color.gray, lineWidth: 1.5))
                .frame(width: 10, height: 10)
            Text(text)
        }
    }
}

// MARK: - The drawing

/// Only x follows the pan and zoom. At a small scale keep tick marks but omit crowded words.
private struct CitationYearAxis: View {
    @ObservedObject var state: CitationMapState

    var body: some View {
        Canvas { ctx, size in
            var line = Path()
            line.move(to: .zero)
            line.addLine(to: CGPoint(x: size.width, y: 0))
            var next = size.width + 50
            for tick in state.drawn.ticks.reversed() {
                let x = size.width / 2 + state.offset.width + CGFloat(tick.x) * state.scale
                guard x >= 0, x <= size.width else { continue }
                line.move(to: CGPoint(x: x, y: 0))
                line.addLine(to: CGPoint(x: x, y: 5))
                if next - x >= 48 {
                    ctx.draw(Text(tick.label).font(.caption).foregroundColor(.secondary), at: CGPoint(x: x, y: 7), anchor: .top)
                    next = x
                }
            }
            ctx.stroke(line, with: .color(.secondary), lineWidth: 1)
        }
        .frame(height: 28)
        .clipped()
    }
}

struct CitationMapCanvas: View {
    @ObservedObject var state: CitationMapState
    let map: CitationMap
    let open: (String) -> Void
    @State private var dragStart: CGSize?
    @State private var pinchStart: CGFloat?
    #if os(macOS)
    @FocusState private var mapFocused: Bool
    #endif

    var body: some View {
        GeometryReader { geo in
            let size = geo.size
            gestures(Canvas { ctx, size in draw(in: &ctx, size: size) }, size: size)
                .overlay { overlays(size: size) }
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Citation map of “\(state.paper?.meta.title ?? "this paper")”")
                .accessibilityChildren { accessibleNodes(size: size) }
                .onAppear { state.canvasSize = size; if !state.fitted { state.fit() } }
                .onChange(of: size) { _, s in
                    state.canvasSize = s
                    if !state.adjusted { state.fit() }
                }
        }
        .clipped()
    }

    /// Drag to pan, pinch to zoom, tap (click) to select; on the Mac also hover, the scroll wheel
    /// and keys; on the iPhone and iPad a double-tap zooms in.
    @ViewBuilder private func gestures(_ canvas: some View, size: CGSize) -> some View {
        let base = canvas
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 3)
                    .onChanged { v in
                        state.adjusted = true
                        if dragStart == nil { dragStart = state.offset }
                        if let s = dragStart { state.offset = CGSize(width: s.width + v.translation.width, height: s.height + v.translation.height) }
                    }
                    .onEnded { _ in dragStart = nil }
            )
            .simultaneousGesture(
                MagnifyGesture()
                    .onChanged { v in
                        if pinchStart == nil { pinchStart = state.scale }
                        if let s = pinchStart { state.setScale(s * v.magnification, around: v.startLocation, size: size) }
                    }
                    .onEnded { _ in pinchStart = nil }
            )
        #if os(macOS)
        base
            .onTapGesture(coordinateSpace: .local) { loc in
                state.selected = state.node(at: loc, size: size)
                mapFocused = true
            }
            .onContinuousHover(coordinateSpace: .local) { phase in
                switch phase {
                case .active(let loc): state.hovered = state.node(at: loc, size: size)
                case .ended: state.hovered = nil
                }
            }
            .background(ScrollWheelCatcher { e, loc in scrolled(e, at: loc, size: size) })
            .focusable()
            .focused($mapFocused)
            .onKeyPress(phases: .down) { press in key(press) }
        #else
        base
            .onTapGesture(count: 2, coordinateSpace: .local) { loc in
                withAnimation(.easeOut(duration: 0.2)) { state.setScale(state.scale * 2, around: loc, size: size) }
            }
            .onTapGesture(coordinateSpace: .local) { loc in
                // a finger is less exact than a pointer: a little more room around each paper
                state.selected = state.node(at: loc, size: size, slop: 12)
            }
        #endif
    }

    private func draw(in ctx: inout GraphicsContext, size: CGSize) {
        let d = state.drawn
        let sel = state.selected.flatMap { d.at[$0] }
        // links first, under the papers: thin and light, those of the paper selected on top in color
        // (the others fainter still while one is selected)
        let lit = { (a: Int, b: Int) in sel != nil && (a == sel || b == sel) }
        for pass in 0..<2 {
            for (a, b, similar) in d.edges where lit(a, b) == (pass == 1) {
                let p = state.toScreen(d.points[a], size), q = state.toScreen(d.points[b], size)
                let dx = q.x - p.x, dy = q.y - p.y
                let len = max((dx * dx + dy * dy).squareRoot(), 0.01)
                let ux = dx / len, uy = dy / len
                let ra = state.screenRadius(d.radii[a]) + 1, rb = state.screenRadius(d.radii[b]) + 1
                guard len > ra + rb + 2 else { continue }
                let start = CGPoint(x: p.x + ux * ra, y: p.y + uy * ra), end = CGPoint(x: q.x - ux * rb, y: q.y - uy * rb)
                let on = pass == 1
                var line = Path()
                line.move(to: start)
                line.addLine(to: end)
                let faint = on ? Color.luntaTeal : Color.secondary.opacity(sel == nil ? 0.3 : 0.15)
                if similar {
                    ctx.stroke(line, with: .color(faint), style: StrokeStyle(lineWidth: on ? 1.6 : 0.75, dash: [4, 4]))
                } else {
                    ctx.stroke(line, with: .color(faint), lineWidth: on ? 1.6 : 0.75)
                    // the arrowhead, at the cited paper
                    let s: CGFloat = on ? 8 : 5
                    var head = Path()
                    head.move(to: end)
                    head.addLine(to: CGPoint(x: end.x - ux * s - uy * s * 0.5, y: end.y - uy * s + ux * s * 0.5))
                    head.addLine(to: CGPoint(x: end.x - ux * s + uy * s * 0.5, y: end.y - uy * s - ux * s * 0.5))
                    head.closeSubpath()
                    ctx.fill(head, with: .color(faint))
                }
            }
        }
        // the papers
        var circles: [CGRect] = []
        for (i, ni) in d.nodes.enumerated() where ni < map.nodes.count {
            let n = map.nodes[ni]
            let c = state.toScreen(d.points[i], size)
            let r = state.screenRadius(d.radii[i])
            let circle = Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r))
            circles.append(CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r))
            if state.inLibrary(n) != nil {
                ctx.fill(circle, with: .color(.luntaTeal))
            } else {
                ctx.fill(circle, with: .color(Color.mapPaperBackground))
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
                ctx.fill(dot, with: .color(state.inLibrary(n) != nil ? .white : .gray))
            }
        }
        // the labels: the seed's, the explored papers', the selected and hovered paper's always;
        // the most cited few too, and the rest once zoomed in, each only where it doesn't cover a
        // label or a circle already drawn (most cited first)
        let all = state.scale >= (d.ticks.isEmpty ? 0.9 : 1.1)
        let hov = state.hovered.flatMap { d.at[$0] }
        func must(_ i: Int) -> Bool {
            let n = map.nodes[d.nodes[i]]
            return n.seed || n.explored || i == sel || i == hov
        }
        let order = d.nodes.indices.filter { d.nodes[$0] < map.nodes.count }.sorted { a, b in
            let ma = must(a), mb = must(b)
            if ma != mb { return ma }
            let ca = map.nodes[d.nodes[a]].hit.citedBy, cb = map.nodes[d.nodes[b]].hit.citedBy
            return ca == cb ? a < b : ca > cb
        }
        var taken: [CGRect] = []
        for i in order {
            let n = map.nodes[d.nodes[i]]
            let forced = must(i)
            guard forced || all || d.keyLabels.contains(n.key) else { continue }
            let c = state.toScreen(d.points[i], size)
            let r = state.screenRadius(d.radii[i])
            let t = ctx.resolve(Text(state.label(n)).font(n.seed ? .caption.weight(.semibold) : .caption2)
                .foregroundColor(i == sel || i == hov ? .primary : .secondary))
            let m = t.measure(in: CGSize(width: 400, height: 100))
            let box = CGRect(x: c.x - m.width / 2, y: c.y + r + 3, width: m.width, height: m.height)
            if !forced {
                guard !taken.contains(where: { $0.intersects(box) }),
                      !circles.enumerated().contains(where: { $0.offset != i && $0.element.intersects(box) }) else { continue }
            }
            taken.append(box)
            ctx.draw(t, at: CGPoint(x: c.x, y: c.y + r + 3), anchor: .top)
        }
    }

    /// Progress on the paper being explored; on the Mac the full title on hover or selection (on a
    /// touch screen there is no hover: the details show the title).
    @ViewBuilder private func overlays(size: CGSize) -> some View {
        let d = state.drawn
        ZStack(alignment: .topLeading) {
            if let k = state.exploring, let i = d.at[k], i < d.points.count {
                let c = state.toScreen(d.points[i], size)
                ProgressView().controlSize(.small)
                    .position(x: c.x, y: c.y)
                    .accessibilityLabel("Exploring")
            }
            #if os(macOS)
            if let k = state.hovered ?? state.selected, let i = d.at[k], i < d.nodes.count, d.nodes[i] < map.nodes.count {
                let n = map.nodes[d.nodes[i]]
                let c = state.toScreen(d.points[i], size)
                let r = state.screenRadius(d.radii[i])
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
            #endif
        }
        .allowsHitTesting(false)
    }

    private func accessibleNodes(size: CGSize) -> some View {
        let d = state.drawn
        return ZStack(alignment: .topLeading) {
            ForEach(Array(d.nodes.enumerated()), id: \.offset) { i, ni in
                if ni < map.nodes.count, i < d.points.count {
                    let n = map.nodes[ni]
                    let c = state.toScreen(d.points[i], size)
                    let r = max(state.screenRadius(d.radii[i]), 11)
                    Rectangle()
                        .frame(width: 2 * r, height: 2 * r)
                        .position(x: c.x, y: c.y)
                        .accessibilityLabel(state.accessibleLabel(n))
                        .accessibilityAddTraits(state.selected == n.key ? [.isButton, .isSelected] : .isButton)
                        .accessibilityAction { state.selected = n.key }
                }
            }
        }
    }

    #if os(macOS)
    /// A trackpad's two-finger scroll moves the map; a mouse wheel, or scrolling with ⌘ or ⌥, zooms.
    private func scrolled(_ e: NSEvent, at loc: CGPoint, size: CGSize) {
        let zooming = !e.hasPreciseScrollingDeltas || !e.modifierFlags.intersection([.command, .option]).isEmpty
        if zooming {
            let dy = e.scrollingDeltaY * (e.hasPreciseScrollingDeltas ? 0.01 : 0.1)
            state.setScale(state.scale * exp(dy), around: loc, size: size)
        } else {
            state.adjusted = true
            state.offset = CGSize(width: state.offset.width + e.scrollingDeltaX, height: state.offset.height + e.scrollingDeltaY)
        }
    }

    /// Tab and the arrow keys go from paper to paper (in the map's order); Return opens a paper in
    /// the library or explores one that isn't; + and − zoom, 0 shows the whole map.
    private func key(_ press: KeyPress) -> KeyPress.Result {
        let keys = state.drawn.nodes.compactMap { $0 < map.nodes.count ? map.nodes[$0].key : nil }
        guard !keys.isEmpty else { return .ignored }
        let now = state.selected.flatMap { keys.firstIndex(of: $0) }
        switch press.key {
        case .tab, .rightArrow, .downArrow, .leftArrow, .upArrow:
            let back = press.key == .leftArrow || press.key == .upArrow || (press.key == .tab && press.modifiers.contains(.shift))
            let next = now.map { back ? $0 - 1 : $0 + 1 } ?? (back ? keys.count - 1 : 0)
            if next < 0 || next >= keys.count {
                if press.key == .tab { state.selected = nil; return .ignored }   // on out of the map
                return .handled
            }
            state.selected = keys[next]
            return .handled
        case .return:
            guard let k = state.selected, let n = state.node(k) else { return .ignored }
            if let id = state.inLibrary(n) { open(id) } else if n.explorable && !n.explored { state.explore(k) }
            return .handled
        default:
            switch press.characters {
            case "+", "=": state.zoom(by: 1.25, at: nil); return .handled
            case "-": state.zoom(by: 1 / 1.25, at: nil); return .handled
            case "0": state.fit(); return .handled
            default: return .ignored
            }
        }
    }
    #endif
}

// MARK: - The list (the keyboard and screen-reader path)

struct CitationMapList: View {
    @ObservedObject var state: CitationMapState
    let open: (String) -> Void

    var body: some View {
        if let map = state.map {
            let byKey = Dictionary(map.nodes.map { ($0.key, $0) }, uniquingKeysWith: { a, _ in a })
            List {
                if let seed = map.nodes.first(where: \.seed) {
                    Section("This Paper") { row(seed) }
                }
                ForEach(state.groups(map)) { g in
                    Section(g.title) {
                        ForEach(g.keys, id: \.self) { k in
                            if let n = byKey[k] { row(n) }
                        }
                    }
                }
            }
            .accessibilityIdentifier("citationMap.list")
        }
    }

    private func row(_ n: MapNode) -> some View {
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Text(n.hit.meta.title).font(.body.weight(.medium)).lineLimit(3)
                Text([n.hit.meta.authorLine, n.hit.meta.journal, n.hit.meta.year].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                HStack(spacing: 4) {
                    if state.inLibrary(n) != nil { Pill(text: "In your library", icon: "checkmark.circle.fill") }
                    if n.hit.citedBy > 0 { Pill(text: "Cited \(n.hit.citedBy)", color: .secondary) }
                    if n.explored && !n.seed { Pill(text: "Explored", color: .secondary) }
                }
                if let e = state.exploreFailed[n.key] {
                    Label(e, systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(.orange)
                }
            }
            Spacer(minLength: 6)
            CitationMapActions(state: state, node: n, compact: true, open: open)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
        .onTapGesture { state.selected = n.key }
        .listRowBackground(state.selected == n.key ? Color.luntaTeal.opacity(0.10) : Color.clear)
        // one element for VoiceOver, its buttons as actions (a combined row's buttons are not reachable)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(state.accessibleLabel(n))
        .accessibilityAddTraits(state.selected == n.key ? .isSelected : [])
        .modifier(CitationMapNodeActions(state: state, node: n, open: open))
        .accessibilityAction(named: "Show Details") { state.selected = n.key }
    }
}

/// A paper's Open / Add to Library / Explore Connections as accessibility actions (the list's rows).
struct CitationMapNodeActions: ViewModifier {
    @ObservedObject var state: CitationMapState
    let node: MapNode
    let open: (String) -> Void

    func body(content: Content) -> some View {
        let id = state.inLibrary(node)
        let addable = id == nil && !state.isAdding(node) && state.canAdd(node)
        let explorable = node.explorable && !node.explored && state.exploring == nil
        content
            .modifier(Action(on: id != nil, name: "Open") { if let id { open(id) } })
            .modifier(Action(on: addable, name: "Add to Library") { state.add(node) })
            .modifier(Action(on: explorable, name: "Explore Connections") { state.explore(node.key) })
    }

    private struct Action: ViewModifier {
        let on: Bool
        let name: String
        let run: () -> Void
        func body(content: Content) -> some View {
            if on { content.accessibilityAction(named: Text(name), run) } else { content }
        }
    }
}

// MARK: - Details of the paper selected

struct CitationMapDetails: View {
    @ObservedObject var state: CitationMapState
    let open: (String) -> Void
    /// What to say before a paper is selected ("Select a paper on the map…").
    var hint = "Select a paper on the map to see it here. Explore Connections adds its own references and the works citing it."

    var body: some View {
        if let n = state.node(state.selected) {
            ScrollView {
                CitationMapPaperDetails(state: state, node: n, open: open)
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .id(n.key)
            .accessibilityIdentifier("citationMap.details")
        } else {
            VStack(spacing: 8) {
                Image(systemName: "point.3.connected.trianglepath.dotted").font(.largeTitle).foregroundStyle(.secondary)
                Text(hint).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
            }
            .padding(20)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// Title, authors, journal and year, "Cited N times", how it is linked, and its buttons.
struct CitationMapPaperDetails: View {
    @ObservedObject var state: CitationMapState
    let node: MapNode
    let open: (String) -> Void

    var body: some View {
        let n = node
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                if state.inLibrary(n) != nil {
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
                    .font(.callout).foregroundStyle(Color.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            let place = [n.hit.meta.journal, n.hit.meta.year].filter { !$0.isEmpty }.joined(separator: " · ")
            if !place.isEmpty { Text(place).font(.caption).foregroundStyle(Color.secondary) }
            Text(n.hit.citedBy == 1 ? "Cited 1 time" : "Cited \(n.hit.citedBy) times").font(.caption).foregroundStyle(Color.secondary)
            if !n.seed, let rel = state.relation(n) {
                Text(rel.prefix(1).uppercased() + rel.dropFirst()).font(.caption).foregroundStyle(Color.secondary)
            }
            CitationMapActions(state: state, node: n, compact: false, open: open).padding(.top, 4)
            if n.explored {
                Text(n.seed ? "Its references and the works citing it are on the map." : "Its connections are on the map.")
                    .font(.caption).foregroundStyle(Color.secondary)
            } else if !n.explorable {
                Text("Its connections can't be looked up: it has no DOI, PubMed ID or arXiv id, or it is kept from online lookups.")
                    .font(.caption).foregroundStyle(Color.secondary).fixedSize(horizontal: false, vertical: true)
            }
            if let e = state.exploreFailed[n.key] {
                Label(e, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Divider()
            if !n.abstractChecked {
                Text("Looking for the abstract…").foregroundStyle(Color.secondary)
                    .task(id: n.key) { await state.loadAbstract(n) }
            } else if !n.hit.meta.abstractText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text(verbatim: n.hit.meta.abstractText).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            } else {
                Text("No abstract available").foregroundStyle(Color.secondary)
                if let page = LibraryAccess.target(doi: n.hit.meta.doi, url: n.hit.meta.url), let url = URL(string: page) {
                    Link("Open Paper Page", destination: url)
                }
            }
        }
    }
}

/// Open or Add to Library, and Explore Connections.
struct CitationMapActions: View {
    @ObservedObject var state: CitationMapState
    let node: MapNode
    let compact: Bool
    let open: (String) -> Void

    var body: some View {
        let n = node
        let layout = compact ? AnyLayout(HStackLayout(spacing: 8)) : AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
        layout {
            if let id = state.inLibrary(n) {
                Button { open(id) } label: { Label("Open", systemImage: "book") }
                    .modifier(MapButton(compact: compact, prominent: true))
                    .help("Open this paper")
            } else if state.isAdding(n) {
                HStack(spacing: 6) { ProgressView().controlSize(.small); if !compact { Text("Adding…").foregroundStyle(.secondary) } }
            } else if state.canAdd(n) {
                Button { state.add(n) } label: { Label("Add to Library", systemImage: "plus") }
                    .modifier(MapButton(compact: compact, prominent: true))
                    .help("Add to your library")
            }
            if n.explorable && !n.explored {
                if state.exploring == n.key {
                    HStack(spacing: 6) { ProgressView().controlSize(.small); if !compact { Text("Asking OpenAlex…").foregroundStyle(.secondary) } }
                } else {
                    Button { state.explore(n.key) } label: { Label("Explore Connections", systemImage: "point.3.connected.trianglepath.dotted") }
                        .modifier(MapButton(compact: compact, prominent: false))
                        .disabled(state.exploring != nil)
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
}
