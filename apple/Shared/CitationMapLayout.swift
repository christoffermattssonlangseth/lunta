// The citation map's layout (issue #3; the map itself: Shared/CitationMapViews.swift): where each paper
// sits, as plain functions of the map, so the same map always draws the same way. The seed is in
// the middle; its references on the right and the works citing it on the left, oldest at the top;
// similar papers below. A paper's connections added by exploring it go around it, on the side away
// from the seed. Then a fixed number of steps of a simple force layout (papers push each other
// apart, links pull, each is held near where it started) with no randomness. Only Foundation:
// apple/citation-map-tests compiles this file alone with a test driver.

import Foundation

struct MapPoint: Equatable {
    var x = 0.0
    var y = 0.0
}

/// A paper on the map, as the layout needs it.
struct MapLayoutNode: Equatable {
    let key: String
    var seed = false
    var explored = false
    /// Its year of publication (nil: not known).
    var year: Int?
    var citedBy: UInt32 = 0
    /// Only Similar links reach it (hidden while similar papers aren't shown).
    var onlySimilar = false
}

/// A link: `from` cites `to`, or (similar) the two are similar, without a direction.
struct MapLayoutEdge: Equatable {
    let from: String
    let to: String
    var similar = false
}

enum MapLayout {
    static let seedRadius = 26.0
    static let minRadius = 7.0
    static let maxRadius = 20.0

    /// A paper's circle: larger the more it is cited (log scale, clamped); the seed larger still.
    static func nodeRadius(citedBy: UInt32, seed: Bool) -> Double {
        if seed { return seedRadius }
        return min(maxRadius, max(minRadius, minRadius + 3.2 * log10(1 + Double(citedBy))))
    }

    /// The year in a date ("2019-04-02" → 2019).
    static func year(_ date: String) -> Int? {
        let y = date.prefix(4)
        guard y.count == 4, y.allSatisfy(\.isNumber), let value = Int(y), value > 0 else { return nil }
        return value
    }

    /// A paper's label on the map: its first author's family name and its year ("Jäkel 2019"); the
    /// start of its title when it has no authors. Names come as "Family, Given", "Given Family" or
    /// "Family GS" (PubMed's initials).
    static func label(authors: [String], year: String, title: String) -> String {
        let first = authors.first?.trimmingCharacters(in: .whitespaces) ?? ""
        var family: String
        if let comma = first.firstIndex(of: ",") {
            family = String(first[..<comma])
        } else {
            let words = first.split(separator: " ").map(String.init)
            if words.count > 1, let last = words.last, last.count <= 3, last == last.uppercased(), last.allSatisfy(\.isLetter) {
                family = words.dropLast().joined(separator: " ")   // "Jäkel S", "van der Berg AB"
            } else {
                family = words.last ?? ""
            }
        }
        family = family.trimmingCharacters(in: .whitespaces)
        if family.isEmpty {
            let words = title.split(separator: " ").prefix(3).joined(separator: " ")
            family = words.isEmpty ? "Untitled" : words + (title.split(separator: " ").count > 3 ? "…" : "")
        }
        return year.isEmpty ? family : "\(family) \(year)"
    }

    /// What is shown: without similar papers, no Similar links and no paper only they reach. A link
    /// is shown only when both its papers are.
    static func visible(_ nodes: [MapLayoutNode], _ edges: [MapLayoutEdge], showSimilar: Bool) -> ([MapLayoutNode], [MapLayoutEdge]) {
        let shown = nodes.filter { showSimilar || !$0.onlySimilar }
        let keys = Set(shown.map(\.key))
        let links = edges.filter { (showSimilar || !$0.similar) && keys.contains($0.from) && keys.contains($0.to) }
        return (shown, links)
    }

    /// Where each paper sits (in the order of `nodes`): the first placement, then the force steps.
    static func layout(_ nodes: [MapLayoutNode], _ edges: [MapLayoutEdge], iterations: Int = 120) -> [MapPoint] {
        relax(initial(nodes, edges), nodes, edges, iterations: iterations)
    }

    struct Tick: Equatable {
        let x: Double
        let label: String
    }

    /// Equal distances for equal spans of time. Stagger the columns a little so links between
    /// years with just one paper don't all lie on the same line.
    static func timeline(_ nodes: [MapLayoutNode]) -> (points: [MapPoint], ticks: [Tick]) {
        let years = nodes.compactMap(\.year)
        let first = years.min() ?? 0, last = years.max() ?? 0
        let span = last - first
        let step = span <= 8 ? 1 : span <= 16 ? 2 : span <= 40 ? 5 : 10
        let undated = years.isEmpty ? 0 : span + step
        let columns = Dictionary(grouping: nodes.indices) { i in nodes[i].year.map { $0 - first } ?? undated }
        // Long spans would otherwise fit into a thin strip across the middle of the view.
        let tallest = columns.values.map(\.count).max() ?? 1
        let stretch = max(1, Double(span) / (2 * Double(tallest)))
        var points = [MapPoint](repeating: MapPoint(), count: nodes.count)
        for (column, indices) in columns {
            let sorted = indices.sorted { a, b in
                nodes[a].citedBy == nodes[b].citedBy ? a < b : nodes[a].citedBy > nodes[b].citedBy
            }
            let shift = Double(column * 2 % 5 - 2) * 20
            for (row, i) in sorted.enumerated() {
                points[i] = MapPoint(x: Double(column) * 80, y: ((Double(row) - Double(sorted.count - 1) / 2) * 76 + shift) * stretch)
            }
        }
        var ticks: [Tick] = []
        if !years.isEmpty {
            for y in stride(from: (first + step - 1) / step * step, through: last, by: step) {
                ticks.append(Tick(x: Double(y - first) * 80, label: String(y)))
            }
        }
        if years.count < nodes.count { ticks.append(Tick(x: Double(undated) * 80, label: "No date")) }
        return (points, ticks)
    }

    private enum Relation: Int { case cites = 0, citedBy = 1, similar = 2 }

    /// The first placement. Papers are taken in the map's order (the core adds a paper's connections
    /// after it): each paper's unplaced neighbours are put around it.
    static func initial(_ nodes: [MapLayoutNode], _ edges: [MapLayoutEdge]) -> [MapPoint] {
        let n = nodes.count
        guard n > 0 else { return [] }
        var index: [String: Int] = [:]
        for (i, v) in nodes.enumerated() where index[v.key] == nil { index[v.key] = i }
        // neighbours in the order of the links (arrays only: a dictionary's order changes between runs)
        var adj = [[(Int, Relation)]](repeating: [], count: n)
        for e in edges {
            guard let a = index[e.from], let b = index[e.to], a != b else { continue }
            if e.similar {
                adj[a].append((b, .similar)); adj[b].append((a, .similar))
            } else {
                adj[a].append((b, .cites)); adj[b].append((a, .citedBy))
            }
        }
        var pos = [MapPoint?](repeating: nil, count: n)
        let seed = nodes.firstIndex { $0.seed } ?? 0
        pos[seed] = MapPoint()
        let parents = [seed] + nodes.indices.filter { nodes[$0].explored && $0 != seed }
        var done = Set<Int>()
        var progress = true
        while progress {
            progress = false
            for p in parents where !done.contains(p) {
                guard let at = pos[p] else { continue }
                done.insert(p)
                progress = true
                var kids: [(Int, Relation)] = []
                var seen = Set<Int>()
                for (o, r) in adj[p] where pos[o] == nil && !seen.contains(o) {
                    seen.insert(o)
                    kids.append((o, r))
                }
                let byYear: ((Int, Relation), (Int, Relation)) -> Bool = { a, b in
                    let ya = nodes[a.0].year ?? Int.max, yb = nodes[b.0].year ?? Int.max
                    return ya != yb ? ya < yb : a.0 < b.0
                }
                if p == seed {
                    // references on the right, works citing it on the left (both oldest at the top), similar below
                    place(kids.filter { $0.1 == .cites }.sorted(by: byYear).map(\.0), around: at, angle: 0, span: 2.3, radius: 250, reversed: false, into: &pos)
                    place(kids.filter { $0.1 == .citedBy }.sorted(by: byYear).map(\.0), around: at, angle: .pi, span: 2.3, radius: 250, reversed: true, into: &pos)
                    place(kids.filter { $0.1 == .similar }.sorted(by: byYear).map(\.0), around: at, angle: .pi / 2, span: 1.6, radius: 330, reversed: true, into: &pos)
                } else {
                    // around it, facing away from the seed
                    let away = at.x == 0 && at.y == 0 ? 0 : atan2(at.y, at.x)
                    let sorted = kids.sorted { a, b in a.1 != b.1 ? a.1.rawValue < b.1.rawValue : byYear(a, b) }
                    place(sorted.map(\.0), around: at, angle: away, span: 2.6, radius: 140, reversed: false, into: &pos)
                }
            }
        }
        // anything not reached from the seed: on a ring outside the rest
        let rest = (0..<n).filter { pos[$0] == nil }
        let far = (pos.compactMap { $0 }.map { ($0.x * $0.x + $0.y * $0.y).squareRoot() }.max() ?? 0) + 120
        for (k, i) in rest.enumerated() {
            let a = 2 * Double.pi * Double(k) / Double(max(rest.count, 1))
            pos[i] = MapPoint(x: far * cos(a), y: far * sin(a))
        }
        return pos.map { $0 ?? MapPoint() }
    }

    /// Puts `items` on an arc around `c`, spaced so neighbours don't touch.
    private static func place(_ items: [Int], around c: MapPoint, angle: Double, span: Double, radius: Double, reversed: Bool, into pos: inout [MapPoint?]) {
        guard !items.isEmpty else { return }
        let spacing = 44.0
        let r = max(radius, spacing * Double(items.count - 1) / span)
        for (k, i) in items.enumerated() {
            let t = items.count == 1 ? 0.5 : Double(k) / Double(items.count - 1)
            let a = reversed ? angle + span / 2 - span * t : angle - span / 2 + span * t
            // every other one a little further out, so labels on a crowded arc don't run together
            let rr = r + (k % 2 == 1 && items.count > 6 ? 22 : 0)
            pos[i] = MapPoint(x: c.x + rr * cos(a), y: c.y + rr * sin(a))
        }
    }

    /// A fixed number of deterministic force steps from `start`: papers push each other apart (and
    /// out of each other's circles), links pull towards a rest length, each paper is held near its
    /// start so the sides stay as placed; the seed doesn't move. The steps shrink as it goes.
    static func relax(_ start: [MapPoint], _ nodes: [MapLayoutNode], _ edges: [MapLayoutEdge], iterations: Int = 120) -> [MapPoint] {
        let n = start.count
        guard n > 1, nodes.count == n else { return start }
        var index: [String: Int] = [:]
        for (i, v) in nodes.enumerated() where index[v.key] == nil { index[v.key] = i }
        let links: [(Int, Int, Double)] = edges.compactMap { e in
            guard let a = index[e.from], let b = index[e.to], a != b else { return nil }
            return (a, b, e.similar ? 170 : 130)
        }
        let r = nodes.map { nodeRadius(citedBy: $0.citedBy, seed: $0.seed) }
        let fixed = nodes.firstIndex { $0.seed } ?? 0
        var p = start
        for it in 0..<iterations {
            let limit = 20.0 * (1 - Double(it) / Double(iterations)) + 0.5
            var d = [MapPoint](repeating: MapPoint(), count: n)
            for i in 0..<n {
                for j in (i + 1)..<n {
                    var dx = p[i].x - p[j].x, dy = p[i].y - p[j].y
                    var dist2 = dx * dx + dy * dy
                    if dist2 < 1e-6 {   // on top of each other: apart in a direction fixed by the pair
                        let a = Double(i * 7 + j * 13)
                        dx = cos(a); dy = sin(a); dist2 = 1
                    }
                    if dist2 > 360_000 { continue }   // 600 apart: no effect worth the work
                    let dist = dist2.squareRoot()
                    var f = 40_000 / dist2
                    let gap = r[i] + r[j] + 16
                    if dist < gap { f += (gap - dist) * 0.5 }
                    let fx = dx / dist * f, fy = dy / dist * f
                    d[i].x += fx; d[i].y += fy
                    d[j].x -= fx; d[j].y -= fy
                }
            }
            for (a, b, rest) in links {
                let dx = p[b].x - p[a].x, dy = p[b].y - p[a].y
                let dist = max((dx * dx + dy * dy).squareRoot(), 0.01)
                let f = (dist - rest) * 0.05
                let fx = dx / dist * f, fy = dy / dist * f
                d[a].x += fx; d[a].y += fy
                d[b].x -= fx; d[b].y -= fy
            }
            for i in 0..<n where i != fixed {
                d[i].x += (start[i].x - p[i].x) * 0.06
                d[i].y += (start[i].y - p[i].y) * 0.06
                let len = (d[i].x * d[i].x + d[i].y * d[i].y).squareRoot()
                let s = len > limit ? limit / len : 1
                p[i].x += d[i].x * s
                p[i].y += d[i].y * s
            }
        }
        return p
    }

    /// The box around the papers (with their circles), to fit the map in view.
    static func bounds(_ points: [MapPoint], _ nodes: [MapLayoutNode]) -> (min: MapPoint, max: MapPoint) {
        guard !points.isEmpty, points.count == nodes.count else { return (MapPoint(x: -100, y: -100), MapPoint(x: 100, y: 100)) }
        var lo = MapPoint(x: .infinity, y: .infinity), hi = MapPoint(x: -.infinity, y: -.infinity)
        for (q, v) in zip(points, nodes) {
            let r = nodeRadius(citedBy: v.citedBy, seed: v.seed) + 24   // and the label below
            lo.x = min(lo.x, q.x - r); lo.y = min(lo.y, q.y - r)
            hi.x = max(hi.x, q.x + r); hi.y = max(hi.y, q.y + r)
        }
        return (lo, hi)
    }
}
