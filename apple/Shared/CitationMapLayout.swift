// The citation map's layout (issue #3; the map itself: Shared/CitationMapViews.swift): where each paper
// sits, as plain functions of the map, so the same map always draws the same way. The seed is in
// the middle; its references in columns on the right and the works citing it on the left, oldest at
// the top; similar papers below. A paper's connections added by exploring it go in columns of their
// own outside the rest on its side, level with it. Then a fixed number of steps that only tidy that up, with no randomness: papers
// whose circles or labels would touch are pushed apart, long links pull a little, and each paper is
// held close to where it started, so the sides and the year order stay as placed (a stronger force
// layout pulled the columns into one tangle). Only Foundation: apple/citation-map-tests compiles
// this file alone with a test driver.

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
    static let seedRadius = 20.0
    static let minRadius = 6.0
    static let maxRadius = 15.0
    /// The room a label takes on each side of its paper and below its circle (an estimate: the
    /// layout doesn't measure text), so labels are kept apart too.
    static let labelHalfWidth = 30.0
    static let labelHeight = 14.0

    /// A paper's circle: larger the more it is cited (log scale, clamped); the seed larger still.
    /// The range is kept narrow so a few much-cited papers don't crowd the map.
    static func nodeRadius(citedBy: UInt32, seed: Bool) -> Double {
        if seed { return seedRadius }
        return min(maxRadius, max(minRadius, minRadius + 2.5 * log10(1 + Double(citedBy))))
    }

    /// The papers whose labels are drawn even when the whole map is in view: the seed, the explored
    /// papers and the `count` most cited of the others (ties in map order). The rest are labelled
    /// when zoomed in, or when selected.
    static func keyLabels(_ nodes: [MapLayoutNode], count: Int = 8) -> Set<String> {
        var keys = Set(nodes.filter { $0.seed || $0.explored }.map(\.key))
        let others = nodes.indices.filter { !nodes[$0].seed && !nodes[$0].explored }
            .sorted { a, b in nodes[a].citedBy == nodes[b].citedBy ? a < b : nodes[a].citedBy > nodes[b].citedBy }
        for i in others.prefix(count) { keys.insert(nodes[i].key) }
        return keys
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
        // Long spans would otherwise fit into a thin strip across the middle of the view; but not
        // more than twice as tall, or the papers of one year sit far apart and their links fan out.
        let tallest = columns.values.map(\.count).max() ?? 1
        let stretch = min(2, max(1, Double(span) / (2 * Double(tallest))))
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
                    columns(kids.filter { $0.1 == .cites }.sorted(by: byYear).map(\.0), side: 1, from: 240, level: 0, into: &pos)
                    columns(kids.filter { $0.1 == .citedBy }.sorted(by: byYear).map(\.0), side: -1, from: 240, level: 0, into: &pos)
                    place(kids.filter { $0.1 == .similar }.sorted(by: byYear).map(\.0), around: at, angle: .pi / 2, span: 1.6, radius: 330, reversed: true, into: &pos)
                } else {
                    // in columns of their own just outside the papers on its side, level with it
                    let side: Double = at.x < 0 ? -1 : 1
                    let outer = pos.compactMap { $0 }.map { $0.x * side }.max() ?? 0
                    let sorted = kids.sorted { a, b in a.1 != b.1 ? a.1.rawValue < b.1.rawValue : byYear(a, b) }
                    columns(sorted.map(\.0), side: side, from: max(outer, at.x * side) + 150, level: at.y, into: &pos)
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

    /// Puts `items` in upright columns from `from` outwards on one side (`side` 1: the right, -1:
    /// the left), centred on `level`, at most 12 to a column, filled row by row so the years run from
    /// the top down across them. Every other column is half a row lower, so a link to the outer one
    /// passes between the papers of the inner.
    private static func columns(_ items: [Int], side: Double, from: Double, level: Double, into pos: inout [MapPoint?]) {
        guard !items.isEmpty else { return }
        let row = 44.0
        let count = (items.count + 11) / 12
        let rows = (items.count + count - 1) / count
        for (k, i) in items.enumerated() {
            let c = k % count, r = k / count
            let y = level + (Double(r) - Double(rows - 1) / 2) * row + (c % 2 == 1 ? row / 2 : 0)
            pos[i] = MapPoint(x: side * (from + Double(c) * 110), y: y)
        }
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

    /// A fixed number of deterministic steps from `start` that tidy it: papers whose circles (with a
    /// gap) or label boxes overlap are pushed apart, links longer than their rest length pull a
    /// little, and each paper is held near its start so the sides and the year order stay as placed;
    /// the seed doesn't move. The steps shrink as it goes.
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
        let w = r.map { max($0, labelHalfWidth) }
        let fixed = nodes.firstIndex { $0.seed } ?? 0
        var p = start
        for it in 0..<iterations {
            let limit = 12.0 * (1 - Double(it) / Double(iterations)) + 0.5
            var d = [MapPoint](repeating: MapPoint(), count: n)
            for i in 0..<n {
                for j in (i + 1)..<n {
                    var dx = p[i].x - p[j].x, dy = p[i].y - p[j].y
                    if abs(dx) > 200 || abs(dy) > 200 { continue }   // too far apart to touch
                    var dist2 = dx * dx + dy * dy
                    if dist2 < 1e-6 {   // on top of each other: apart in a direction fixed by the pair
                        let a = Double(i * 7 + j * 13)
                        dx = cos(a); dy = sin(a); dist2 = 1
                    }
                    let dist = dist2.squareRoot()
                    var fx = 0.0, fy = 0.0
                    // circles: at least a gap apart, and a slight push so near ones spread evenly
                    let gap = r[i] + r[j] + 14
                    let f = (dist < gap ? (gap - dist) * 0.5 : 0) + 500 / dist2
                    fx += dx / dist * f; fy += dy / dist * f
                    // labels: the box of each paper and the label below it, apart along the shorter way out
                    let ox = w[i] + w[j] + 6 - abs(dx)
                    let oy = r[i] + r[j] + labelHeight + 2 - abs(dy)
                    if ox > 0 && oy > 0 {
                        if ox * 0.6 < oy {
                            fx += (dx >= 0 ? 1 : -1) * ox * 0.3
                        } else {
                            fy += (dy >= 0 ? 1 : -1) * oy * 0.3
                        }
                    }
                    d[i].x += fx; d[i].y += fy
                    d[j].x -= fx; d[j].y -= fy
                }
            }
            for (a, b, rest) in links {
                let dx = p[b].x - p[a].x, dy = p[b].y - p[a].y
                let dist = max((dx * dx + dy * dy).squareRoot(), 0.01)
                guard dist > rest else { continue }
                let f = (dist - rest) * 0.003
                let fx = dx / dist * f, fy = dy / dist * f
                d[a].x += fx; d[a].y += fy
                d[b].x -= fx; d[b].y -= fy
            }
            for i in 0..<n where i != fixed {
                d[i].x += (start[i].x - p[i].x) * 0.12
                d[i].y += (start[i].y - p[i].y) * 0.12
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
