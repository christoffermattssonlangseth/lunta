// Test driver for apple/Shared/CitationMapLayout.swift (run by citation-map-layout.test.js).
// A made-up map: a seed with 15 references, 15 works citing it and 5 similar papers, one of its
// references explored (8 more papers around it), and a few links between papers on the map.
import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String) {
    if ok { print("ok   \(what)") } else { print("FAIL \(what)"); failures += 1 }
}

func sample() -> ([MapLayoutNode], [MapLayoutEdge]) {
    var nodes = [MapLayoutNode(key: "lib:seed", seed: true, explored: true, year: 2019, citedBy: 340)]
    var edges: [MapLayoutEdge] = []
    for i in 0..<15 {
        nodes.append(MapLayoutNode(key: "doi:ref\(i)", explored: i == 3, year: 1990 + i, citedBy: UInt32(i * 97)))
        edges.append(MapLayoutEdge(from: "lib:seed", to: "doi:ref\(i)"))
    }
    for i in 0..<15 {
        nodes.append(MapLayoutNode(key: "doi:cite\(i)", year: i % 4 == 0 ? nil : 2020 + i % 5, citedBy: UInt32(i * 3)))
        edges.append(MapLayoutEdge(from: "doi:cite\(i)", to: "lib:seed"))
    }
    for i in 0..<5 {
        nodes.append(MapLayoutNode(key: "doi:sim\(i)", year: 2018, citedBy: 50, onlySimilar: true))
        edges.append(MapLayoutEdge(from: "lib:seed", to: "doi:sim\(i)", similar: true))
    }
    // exploring ref3: its references and works citing it
    for i in 0..<8 {
        nodes.append(MapLayoutNode(key: "doi:x\(i)", year: 1980 + i, citedBy: 10))
        edges.append(i < 5 ? MapLayoutEdge(from: "doi:ref3", to: "doi:x\(i)") : MapLayoutEdge(from: "doi:x\(i)", to: "doi:ref3"))
    }
    edges.append(MapLayoutEdge(from: "doi:ref3", to: "doi:ref1"))
    edges.append(MapLayoutEdge(from: "doi:cite2", to: "doi:ref5"))
    edges.append(MapLayoutEdge(from: "doi:ref3", to: "doi:sim1", similar: true))
    return (nodes, edges)
}

@main
struct Main {
    static func main() {
        let (nodes, edges) = sample()

        // sizes
        check(MapLayout.nodeRadius(citedBy: 0, seed: false) == MapLayout.minRadius, "uncited: the smallest circle")
        check(MapLayout.nodeRadius(citedBy: 10_000_000, seed: false) == MapLayout.maxRadius, "very cited: clamped")
        check(MapLayout.nodeRadius(citedBy: 100, seed: false) > MapLayout.nodeRadius(citedBy: 10, seed: false), "more cited, larger")
        check(MapLayout.nodeRadius(citedBy: 0, seed: true) > MapLayout.maxRadius, "the seed larger than any")
        check(MapLayout.year("2019-04-02") == 2019 && MapLayout.year("") == nil, "year from a date")

        // labels
        check(MapLayout.label(authors: ["Sarah Jäkel", "B C"], year: "2019", title: "x") == "Jäkel 2019", "label: Given Family")
        check(MapLayout.label(authors: ["Jäkel, Sarah"], year: "2019", title: "x") == "Jäkel 2019", "label: Family, Given")
        check(MapLayout.label(authors: ["Jäkel S"], year: "2019", title: "x") == "Jäkel 2019", "label: PubMed initials")
        check(MapLayout.label(authors: [], year: "", title: "Myelin in the brain today") == "Myelin in the…", "label: no authors, the title")

        // similar papers hidden
        let (off, offEdges) = MapLayout.visible(nodes, edges, showSimilar: false)
        check(!off.contains { $0.onlySimilar }, "similar off: no paper only similar links reach")
        check(!offEdges.contains { $0.similar }, "similar off: no Similar links")
        check(off.count == nodes.count - 5 && offEdges.count == edges.count - 6, "similar off: everything else shown")
        let (on, onEdges) = MapLayout.visible(nodes, edges, showSimilar: true)
        check(on == nodes && onEdges == edges, "similar on: everything shown")

        // the same map, the same layout
        let a = MapLayout.layout(off, offEdges), b = MapLayout.layout(off, offEdges)
        check(a == b, "laid out twice: the same")
        check(a.allSatisfy { $0.x.isFinite && $0.y.isFinite }, "all positions are numbers")
        check(a[0] == MapPoint(), "the seed in the middle")
        let all = MapLayout.layout(on, onEdges)
        check(all == MapLayout.layout(on, onEdges), "with similar papers, laid out twice: the same")

        func at(_ key: String, _ ns: [MapLayoutNode], _ ps: [MapPoint]) -> MapPoint { ps[ns.firstIndex { $0.key == key }!] }
        let refs = (0..<15).map { at("doi:ref\($0)", off, a) }, cites = (0..<15).map { at("doi:cite\($0)", off, a) }
        check(refs.filter { $0.x > 0 }.count >= 13, "references on the right")
        check(cites.filter { $0.x < 0 }.count >= 13, "works citing it on the left")
        check(refs[0].y < refs[14].y, "references: oldest at the top")
        let sims = (0..<5).map { at("doi:sim\($0)", on, all) }
        check(sims.filter { $0.y > 0 }.count >= 4, "similar papers below")

        // explored: its papers near it
        let ref3 = at("doi:ref3", off, a)
        let near = (0..<8).map { at("doi:x\($0)", off, a) }
        let dist = { (p: MapPoint, q: MapPoint) in ((p.x - q.x) * (p.x - q.x) + (p.y - q.y) * (p.y - q.y)).squareRoot() }
        check(near.allSatisfy { dist($0, ref3) < dist($0, MapPoint()) }, "an explored paper's connections nearer it than the seed")

        // tidy: the seed's references and the works citing it in upright columns, the explored
        // paper's connections outside them, and labels kept apart
        let refXs = Set(refs.map { ($0.x / 55).rounded() }), citeXs = Set(cites.map { ($0.x / 55).rounded() })
        check(refXs.count <= 4 && citeXs.count <= 4, "the seed's sides in a few columns")
        check(near.allSatisfy { $0.x > refs.map(\.x).max()! - 20 }, "an explored paper's connections outside the seed's references")
        var labelsApart = true
        for i in 0..<off.count { for j in (i + 1)..<off.count {
            let ri = MapLayout.nodeRadius(citedBy: off[i].citedBy, seed: off[i].seed), rj = MapLayout.nodeRadius(citedBy: off[j].citedBy, seed: off[j].seed)
            if abs(a[i].x - a[j].x) < max(ri, MapLayout.labelHalfWidth) + max(rj, MapLayout.labelHalfWidth) - 8
                && abs(a[i].y - a[j].y) < ri + rj + MapLayout.labelHeight - 8 { labelsApart = false }
        } }
        check(labelsApart, "labels don't run into the next paper")
        let keyed = MapLayout.keyLabels(off, count: 3)
        check(keyed.contains("lib:seed") && keyed.contains("doi:ref3") && keyed.count == 5, "key labels: the seed, explored papers and the most cited")
        check(keyed.contains("doi:ref14") && keyed.contains("doi:ref13") && keyed.contains("doi:ref12"), "key labels: the most cited")

        let timeline = MapLayout.timeline(on)
        let t = timeline.points
        check(t.count == on.count && t == MapLayout.timeline(on).points, "timeline: deterministic")
        check(timeline.ticks.map(\.label) == ["1980", "1990", "2000", "2010", "2020", "No date"], "timeline: decades and no date")
        var chronological = true, stacked = true, apart = true
        for i in on.indices {
            for j in on.indices where i < j {
                let left = on[i].year ?? Int.max, right = on[j].year ?? Int.max
                if left == right {
                    if t[i].x != t[j].x || (t[i].y < t[j].y) != (on[i].citedBy >= on[j].citedBy) { stacked = false }
                } else if left < right ? t[i].x >= t[j].x : t[i].x <= t[j].x { chronological = false }
                if dist(t[i], t[j]) < 76 { apart = false }
            }
        }
        check(chronological, "timeline: year order")
        check(stacked, "timeline: most cited first, then map order")
        check(apart, "timeline: circles apart")
        for (span, step) in [(8, 1), (9, 2), (17, 5), (41, 10)] {
            let pair = [MapLayoutNode(key: "a", year: 2000), MapLayoutNode(key: "b", year: 2000 + span)]
            let axis = MapLayout.timeline(pair).ticks
            check(axis[1].label == String(2000 + step), "timeline: tick interval")
        }
        let long = (0..<3).map { MapLayoutNode(key: "l\($0)", year: 1900 + 60 * ($0 % 2)) }
        let rows = MapLayout.timeline(long).points
        check(abs(rows[0].y - rows[2].y) <= 76 * 2 + 1e-9, "timeline: a year's papers not spread far apart over a long span")
        check(MapLayout.timeline([]).ticks.isEmpty, "timeline: empty")
        check(MapLayout.timeline([MapLayoutNode(key: "x")]).ticks.map(\.label) == ["No date"], "timeline: all undated")
        for (v, p) in zip(on, t) { print("pos timeline \(v.key) \(p.x) \(p.y)") }

        // circles apart
        var closest = Double.infinity
        for i in 0..<off.count { for j in (i + 1)..<off.count {
            let gap = dist(a[i], a[j]) - MapLayout.nodeRadius(citedBy: off[i].citedBy, seed: off[i].seed) - MapLayout.nodeRadius(citedBy: off[j].citedBy, seed: off[j].seed)
            closest = min(closest, gap)
        } }
        print("closest gap between circles: \(closest)")
        check(closest > 0, "no two circles overlap")
        let box = MapLayout.bounds(a, off)
        print("bounds: \(box.min) \(box.max)")
        check(box.min.x < box.max.x && box.min.y < box.max.y, "a box around them")

        for (v, p) in zip(on, all) { print("pos \(v.key) \(String(format: "%.6f %.6f", p.x, p.y))") }
        if failures == 0 { print("all passed") } else { print("\(failures) failed"); exit(1) }
    }
}
