// scripts/ui-check.sh's contact sheets: for each configuration, its screenshots
// (<out>/<config>/*.png) as labelled thumbnails in a grid, <out>/contact-<config>.png. A screen
// with a layout failure (its .findings.json) gets a red label.
//
//   xcrun swift scripts/ui-contact-sheet.swift <out> <config>...
import AppKit
import Foundation

let args = CommandLine.arguments
guard args.count >= 3 else { print("usage: ui-contact-sheet.swift <out> <config>..."); exit(2) }
let out = URL(fileURLWithPath: args[1])
let fm = FileManager.default

for config in args.dropFirst(2) {
    let dir = out.appendingPathComponent(config)
    guard let names = try? fm.contentsOfDirectory(atPath: dir.path) else { continue }
    let shots = names.filter { $0.hasSuffix(".png") }.sorted()
    guard !shots.isEmpty else { continue }
    let images = shots.compactMap { n -> (String, NSImage, Bool)? in
        guard let img = NSImage(contentsOf: dir.appendingPathComponent(n)) else { return nil }
        let screen = String(n.dropLast(4))
        var failed = false
        if let d = try? Data(contentsOf: dir.appendingPathComponent(screen + ".findings.json")),
           let list = try? JSONSerialization.jsonObject(with: d) as? [[String: Any]] {
            failed = list.contains { ($0["severity"] as? String) == "failure" }
        }
        return (screen, img, failed)
    }
    // thumbnails 240 pt wide (portrait) in up to 6 columns; landscape shots get the same height
    let first = images[0].1.size
    let thumbH: CGFloat = 240 * max(first.height, first.width) / min(first.height, first.width)
    let labelH: CGFloat = 34, pad: CGFloat = 16, headerH: CGFloat = 44
    let widths = images.map { min(thumbH * $0.1.size.width / $0.1.size.height, 520) }
    let maxRow: CGFloat = 6 * (240 + pad) + pad
    // lay out in rows
    var rows: [[Int]] = [[]]
    var x = pad
    for (i, w) in widths.enumerated() {
        if x + w + pad > maxRow, !rows[rows.count - 1].isEmpty { rows.append([]); x = pad }
        rows[rows.count - 1].append(i)
        x += w + pad
    }
    let sheetW = maxRow
    let sheetH = headerH + CGFloat(rows.count) * (thumbH + labelH + pad) + pad
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(sheetW), pixelsHigh: Int(sheetH), bitsPerSample: 8,
                               samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                               bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    NSColor(white: 0.93, alpha: 1).setFill()
    NSRect(x: 0, y: 0, width: sheetW, height: sheetH).fill()
    let title: [NSAttributedString.Key: Any] = [.font: NSFont.boldSystemFont(ofSize: 20), .foregroundColor: NSColor.black]
    ("\(config) · \(images.count) screens" as NSString).draw(at: NSPoint(x: pad, y: sheetH - headerH + 10), withAttributes: title)
    for (r, row) in rows.enumerated() {
        var x = pad
        let top = sheetH - headerH - CGFloat(r) * (thumbH + labelH + pad)
        for i in row {
            let (name, img, failed) = images[i]
            let w = widths[i]
            let rect = NSRect(x: x, y: top - thumbH, width: w, height: thumbH)
            NSColor.white.setFill(); rect.insetBy(dx: -1, dy: -1).fill()
            img.draw(in: rect)
            (failed ? NSColor.systemRed : NSColor(white: 0.6, alpha: 1)).setStroke()
            let border = NSBezierPath(rect: rect.insetBy(dx: -1, dy: -1)); border.lineWidth = failed ? 3 : 1; border.stroke()
            let label: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 12, weight: failed ? .bold : .regular),
                                                        .foregroundColor: failed ? NSColor.systemRed : NSColor.black]
            ((failed ? "✗ " : "") + name as NSString).draw(in: NSRect(x: x, y: top - thumbH - labelH + 4, width: w, height: labelH - 6), withAttributes: label)
            x += w + pad
        }
    }
    NSGraphicsContext.restoreGraphicsState()
    let dest = out.appendingPathComponent("contact-\(config).png")
    try rep.representation(using: .png, properties: [:])!.write(to: dest)
    print("contact sheet: \(dest.path)")
}
