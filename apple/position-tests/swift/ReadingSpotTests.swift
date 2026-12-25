// Test driver for reading positions (ReadingSpot, FoundSpot and DeviceModel in
// apple/Shared/ReadingSpot.swift; run by reading-spot.test.js).
import Foundation

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(String(describing: got)), want \(String(describing: want))"); failures += 1 }
}

func decode(_ json: String) -> [String: ReadingSpot]? {
    try? JSONDecoder().decode([String: ReadingSpot].self, from: Data(json.utf8))
}

func found(_ device: String, model: String? = nil, mine: Bool = false, ofKind: Int = 1) -> FoundSpot {
    FoundSpot(spot: ReadingSpot(offset: 500, at: Date(), device: device, model: model), mine: mine, ofKind: ofKind)
}

@main
struct Main {
    static func main() {
        // a file written by an older app, or by the Windows and Linux app (positions.rs): no page, no model
        let old = decode(#"{"p1":{"offset":500,"at":100.5,"device":"Mac"}}"#)
        check(old?["p1"]?.offset, 500, "an older file reads")
        check(old?["p1"]?.page, nil, "an older file: no PDF page")
        check(old?["p1"]?.model, nil, "an older file: no model")

        // a spot with the PDF's page: written with it, and read back
        var spot = ReadingSpot(offset: 1200, at: Date(timeIntervalSinceReferenceDate: 1000), device: "iPad")
        spot.page = 11
        spot.pageAt = Date(timeIntervalSinceReferenceDate: 2000)
        let data = try! JSONEncoder().encode(["p1": spot])
        let back = try? JSONDecoder().decode([String: ReadingSpot].self, from: data)
        check(back?["p1"], spot, "a spot with a page reads back the same")
        // what an older app sees in it: the same three fields as ever (its decoder ignores the rest)
        struct OldSpot: Codable, Equatable { var offset: Int; var at: Date; var device: String }
        let seenByOld = try? JSONDecoder().decode([String: OldSpot].self, from: data)
        check(seenByOld?["p1"], OldSpot(offset: 1200, at: Date(timeIntervalSinceReferenceDate: 1000), device: "iPad"), "an older app reads a newer file")
        let json = String(decoding: data, as: UTF8.self)
        check(json.contains("\"model\""), false, "no model: not written")
        check(json.contains("\"page\":11"), true, "the page is written")

        // a spot with only the PDF's page: its reading-view time is the distant past, which older
        // apps never take for the newest place
        let pdfOnly = ReadingSpot(offset: 0, at: .distantPast, device: "Mac", page: 3, pageAt: Date())
        let pdfBack = try? JSONDecoder().decode(ReadingSpot.self, from: JSONEncoder().encode(pdfOnly))
        check(pdfBack?.at, Date.distantPast, "a PDF-only spot keeps the distant past")

        // where it was saved
        check(found("Mac").whereSaved(here: "iPad", model: nil), "your Mac", "one Mac")
        check(found("iPad", mine: true).whereSaved(here: "iPad", model: nil), nil, "this device: nothing to say")
        check(found("iPad").whereSaved(here: "iPad", model: nil), "your other iPad", "another iPad, on an iPad")
        check(found("iPhone", ofKind: 2).whereSaved(here: "Mac", model: "MacBook Air"), "one of your iPhones", "one of two iPhones, model unknown")
        check(found("Mac", model: "MacBook Pro", ofKind: 2).whereSaved(here: "Mac", model: "MacBook Air"), "your MacBook Pro", "two Macs: the other's model")
        check(found("Mac", model: "MacBook Air", ofKind: 2).whereSaved(here: "Mac", model: "MacBook Air"), "your other Mac", "two Macs of one model")
        check(found("Mac", model: "iMac", ofKind: 1).whereSaved(here: "iPhone", model: nil), "your Mac", "one Mac: its kind, not its model")

        // a Mac's model from its identifier; nothing for newer Macs and other devices
        check(DeviceModel.name(forIdentifier: "MacBookPro18,3"), "MacBook Pro", "MacBook Pro")
        check(DeviceModel.name(forIdentifier: "MacBookAir10,1"), "MacBook Air", "MacBook Air")
        check(DeviceModel.name(forIdentifier: "MacBook10,1"), "MacBook", "MacBook")
        check(DeviceModel.name(forIdentifier: "iMac21,1"), "iMac", "iMac")
        check(DeviceModel.name(forIdentifier: "Macmini9,1"), "Mac mini", "Mac mini")
        check(DeviceModel.name(forIdentifier: "Mac14,2"), nil, "a newer Mac's identifier doesn't say")
        check(DeviceModel.name(forIdentifier: "iPad13,1"), nil, "an iPad's identifier")
        check(DeviceModel.name(forIdentifier: "MacBookProX"), nil, "not a version after the family")

        if failures == 0 { print("all passed") } else { print("\(failures) failed"); exit(1) }
    }
}
