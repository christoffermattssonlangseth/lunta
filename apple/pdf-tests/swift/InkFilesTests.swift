// Test driver for apple/Shared/InkFiles.swift (run by ink-files.test.js).
import Foundation
import PencilKit

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(got), want \(want)"); failures += 1 }
}

func stroke(_ x: Double, _ y: Double, at t: TimeInterval) -> PKStroke {
    let pts = (0..<6).map { k in
        PKStrokePoint(location: CGPoint(x: x + Double(k) * 10, y: y), timeOffset: Double(k) * 0.02,
                      size: CGSize(width: 4, height: 4), opacity: 1, force: 1, azimuth: 0, altitude: .pi / 2)
    }
    return PKStroke(ink: PKInk(.pen, color: .red), path: PKStrokePath(controlPoints: pts, creationDate: Date(timeIntervalSinceReferenceDate: t)))
}

@main
struct Main {
    static func main() {
        let dir = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
        let page = dir.appendingPathComponent(InkFiles.name(page: 0))
        let a = stroke(10, 10, at: 1), b = stroke(10, 50, at: 2), c = stroke(10, 90, at: 3)

        // file names
        check(InkFiles.name(page: 2), "ink-page-3.drawing", "page 3's file")
        check(InkFiles.page(of: ".ink-page-3.drawing.icloud")?.index, 2, "placeholder's page")
        check(InkFiles.page(of: "ink-page-0.drawing")?.index, nil, "no page 0")

        // writing: true only once the file holds the drawing
        check(InkFiles.write(PKDrawing(strokes: [a, b]), to: page), true, "write reports success")
        check(InkFiles.read(page)?.strokes.count, 2, "read back")
        let nowhere = dir.appendingPathComponent("missing-folder/ink-page-1.drawing")
        check(InkFiles.write(PKDrawing(strokes: [a]), to: nowhere), false, "a write that can't happen reports failure")
        check(InkFiles.write(PKDrawing(), to: nowhere), true, "clearing a page without a file: nothing to do")

        // merging keeps every stroke once
        let m = InkFiles.merged(PKDrawing(strokes: [a, b]), adding: PKDrawing(strokes: [b, c]))
        check(m.strokes.count, 3, "merge counts a shared stroke once")

        // conflict versions: merged into the file, and resolved only once they're in it
        let v1 = dir.appendingPathComponent("v1.drawing"), bad = dir.appendingPathComponent("bad.drawing")
        try! PKDrawing(strokes: [c]).dataRepresentation().write(to: v1)
        try! Data("not a drawing".utf8).write(to: bad)
        var resolved: [String] = [], removed = 0
        var changed = InkFiles.resolve(page, versions: [(v1, { resolved.append("v1") }), (bad, { resolved.append("bad") })],
                                       removeOthers: { removed += 1 })
        check(changed, true, "a conflict's strokes go into the file")
        check(InkFiles.read(page)?.strokes.count, 3, "the file has both devices' strokes")
        check(resolved, ["v1"], "an unreadable version stays unresolved")
        check(removed, 0, "versions aren't removed while one is unresolved")

        // the file itself unreadable (still downloading, damaged): nothing resolved, nothing written
        let broken = dir.appendingPathComponent(InkFiles.name(page: 1))
        try! Data("partial".utf8).write(to: broken)
        resolved = []
        changed = InkFiles.resolve(broken, versions: [(v1, { resolved.append("v1") })], removeOthers: { removed += 1 })
        check(changed, false, "unreadable file: not merged")
        check(resolved, [], "unreadable file: versions kept")
        check((try? Data(contentsOf: broken)) == Data("partial".utf8), true, "unreadable file: left as it was")

        // the merged file can't be written: versions kept for the next try
        let locked = dir.appendingPathComponent("locked", isDirectory: true)
        try! FileManager.default.createDirectory(at: locked, withIntermediateDirectories: true)
        let lockedPage = locked.appendingPathComponent(InkFiles.name(page: 0))
        InkFiles.write(PKDrawing(strokes: [a]), to: lockedPage)
        try! FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: locked.path)
        resolved = []
        changed = InkFiles.resolve(lockedPage, versions: [(v1, { resolved.append("v1") })], removeOthers: { removed += 1 })
        try! FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: locked.path)
        check(changed, false, "failed merge write: reported unchanged")
        check(resolved, [], "failed merge write: versions kept")
        check(InkFiles.read(lockedPage)?.strokes.count, 1, "failed merge write: the file as it was")

        // every version merged: resolved and removed
        resolved = []; removed = 0
        changed = InkFiles.resolve(page, versions: [(v1, { resolved.append("v1") })], removeOthers: { removed += 1 })
        check(changed, false, "a version already in the file changes nothing")
        check(resolved, ["v1"], "…and is resolved")
        check(removed, 1, "…and the old versions removed")

        // revisions: a read never replaces strokes not yet in the file
        var r = InkRevisions()
        let atStart = r.drawn
        r.changed(0)
        check(r.accepts(0, readStartedAt: atStart), false, "a read begun before a stroke is older than it")
        check(r.isUnsaved(0), true, "a stroke is unsaved until written")
        let rev = r.writeStarted(0)
        check(r.accepts(0, readStartedAt: r.drawn), false, "a read while the write goes on is rejected")
        check(r.needingWrite, [], "a page being written isn't written twice")
        r.writeEnded(0, revision: rev, ok: false)
        check(r.isUnsaved(0), true, "a failed write leaves the page unsaved")
        check(r.needingWrite, [0], "…and to be written again")
        let rev2 = r.writeStarted(0)
        r.changed(0)   // drawn on while the second write goes on
        check(r.needingWrite, [0], "a stroke during a write needs another write")
        r.writeEnded(0, revision: rev2, ok: true)
        check(r.isUnsaved(0), true, "a write of an older revision doesn't make the page saved")
        r.writeEnded(0, revision: r.writeStarted(0), ok: true)
        check(r.isUnsaved(0), false, "the latest revision written: saved")
        let later = r.drawn
        check(r.accepts(0, readStartedAt: later), true, "a read begun after that may be shown")
        check(r.accepts(1, readStartedAt: atStart), true, "other pages aren't held")

        if failures == 0 { print("all passed") } else { print("\(failures) failed"); exit(1) }
    }
}
