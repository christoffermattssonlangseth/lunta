import Foundation
#if os(macOS)
import IOKit
#endif

// A reading position as each device writes it in positions/<device>.json (ReadingPosition.swift),
// and the words for where it was saved. Foundation only: tested on its own (apple/position-tests).
//
// The fields added in 1.4.4 (model, page, pageY, pageAt) are optional: older apps (and the Windows and
// Linux app's positions.rs) read a newer file as before, ignoring them, and a file without them
// reads here.

struct ReadingSpot: Codable, Equatable {
    var offset: Int
    /// When the reading view's place was saved (`.distantPast`: only the PDF's page was).
    var at: Date
    /// "Mac", "iPad" or "iPhone" ("Windows PC", "Linux PC" from the desktop app), for the
    /// "continued from" note. (An iPad wrote "iPhone" before 1.4.4.)
    var device: String
    /// The device's model, where it can be told without the name its owner gave it ("MacBook
    /// Air"): tells two devices of one kind apart. Nil where it can't, and from older apps.
    var model: String? = nil
    /// The PDF's page last read on the device (0 is the first) and when; nil if its PDF wasn't
    /// read there. `at` stays the reading view's.
    var page: Int? = nil
    var pageAt: Date? = nil
    /// How far down that page the top of the screen was: 0 at the page's top, 1 at its bottom.
    /// Nil from apps that keep only the page (and before 1.4.4); the page's top then.
    var pageY: Double? = nil
}

/// A place found, with what it takes to say where it was saved.
struct FoundSpot {
    var spot: ReadingSpot
    /// Saved on this device.
    var mine: Bool
    /// How many devices of the spot's kind (`spot.device`) keep places in this library, this
    /// one included.
    var ofKind: Int

    /// "your Mac", "your MacBook Air", "your other iPad", "one of your iPhones"; nil when it was
    /// saved on this device. `here`: this device's kind ("iPad"), `model` its model. The model
    /// tells two devices of one kind apart where it can; never the device's own name (it is often
    /// a person's).
    func whereSaved(here: String, model: String?) -> String? {
        guard !mine else { return nil }
        let kind = spot.device
        let same = kind == here
        guard ofKind > 1 || same else { return "your \(kind)" }
        if let m = spot.model, !m.isEmpty, m != model { return "your \(m)" }
        return same ? "your other \(kind)" : "one of your \(kind)s"
    }
}

/// How long ago, in a few words: "just now", "5 min ago", "2 hours ago", "yesterday", "12 days
/// ago" (as the Windows and Linux app's positions.rs and the Android app say it).
func timeAgo(_ date: Date, now: Date = Date()) -> String {
    let min = Int((now.timeIntervalSince(date) / 60).rounded())
    if min < 1 { return "just now" }
    if min < 60 { return "\(min) min ago" }
    let hours = Int((Double(min) / 60).rounded())
    if hours < 24 { return hours == 1 ? "1 hour ago" : "\(hours) hours ago" }
    let days = Int((Double(hours) / 24).rounded())
    return days <= 1 ? "yesterday" : "\(days) days ago"
}

/// This device's model as people know it, without the name its owner gave it: "MacBook Pro" from
/// the Mac's own product name ("MacBook Pro (14-inch, 2021)", in the I/O registry on Apple
/// silicon Macs) or else its model identifier ("MacBookPro18,3"). Nil where neither says (an
/// Intel Mac's newer identifier, "Mac14,2"; an iPhone's or iPad's would take a table of every
/// model): two devices of one kind are then "your other iPad".
enum DeviceModel {
    static var name: String? {
        #if os(macOS)
        if let product = productName, let n = name(forProduct: product) { return n }
        var size = 0
        guard sysctlbyname("hw.model", nil, &size, nil, 0) == 0, size > 0 else { return nil }
        var buf = [CChar](repeating: 0, count: size)
        guard sysctlbyname("hw.model", &buf, &size, nil, 0) == 0 else { return nil }
        let id = String(decoding: buf.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
        return name(forIdentifier: id)
        #else
        return nil
        #endif
    }

    #if os(macOS)
    /// "MacBook Pro (14-inch, 2021)" from IODeviceTree:/product (Apple silicon Macs; nil on Intel).
    private static var productName: String? {
        let entry = IORegistryEntryFromPath(kIOMainPortDefault, "IODeviceTree:/product")
        guard entry != 0 else { return nil }
        defer { IOObjectRelease(entry) }
        guard let data = IORegistryEntryCreateCFProperty(entry, "product-name" as CFString, kCFAllocatorDefault, 0)?
                .takeRetainedValue() as? Data else { return nil }
        return String(decoding: data.prefix { $0 != 0 }, as: UTF8.self)
    }
    #endif

    /// "MacBook Pro (14-inch, 2021)" → "MacBook Pro", "Mac mini (2023)" → "Mac mini", "Mac Studio"
    /// → "Mac Studio": the family, without size and year; nil for what isn't a Mac's.
    static func name(forProduct product: String) -> String? {
        let family = product.split(separator: "(", maxSplits: 1).first.map { $0.trimmingCharacters(in: .whitespaces) } ?? ""
        guard family.hasPrefix("Mac") || family.hasPrefix("iMac"), family.count <= 24 else { return nil }
        return family
    }

    /// "MacBookAir10,1" → "MacBook Air"; nil for "Mac14,2" and what isn't a Mac's.
    static func name(forIdentifier id: String) -> String? {
        let names = [("MacBookPro", "MacBook Pro"), ("MacBookAir", "MacBook Air"), ("MacBook", "MacBook"),
                     ("iMacPro", "iMac Pro"), ("iMac", "iMac"), ("Macmini", "Mac mini"), ("MacPro", "Mac Pro")]
        guard let n = names.first(where: { id.hasPrefix($0.0) }) else { return nil }
        // the family's name and then only its version ("MacBookPro18,3", not "MacBookProX")
        let rest = id.dropFirst(n.0.count)
        return rest.first.map { $0.isNumber } ?? false ? n.1 : nil
    }
}
