// Test driver for Go to Page's numbers (PageNumber in apple/Shared/GoToPage.swift; run by page-number.test.js).
import Foundation

var failures = 0
func check<T: Equatable>(_ got: T, _ want: T, _ what: String) {
    if got == want { print("ok   \(what)") } else { print("FAIL \(what): got \(String(describing: got)), want \(String(describing: want))"); failures += 1 }
}

@main
struct Main {
    static func main() {
        check(PageNumber.index(typed: "3", pageCount: 10), 2, "page 3")
        check(PageNumber.index(typed: " 10 ", pageCount: 10), 9, "the last page, spaces around")
        check(PageNumber.index(typed: "11", pageCount: 10), 9, "past the end: the last page")
        check(PageNumber.index(typed: "0", pageCount: 10), 0, "0: the first page")
        check(PageNumber.index(typed: "-4", pageCount: 10), 0, "negative: the first page")
        check(PageNumber.index(typed: String(Int.min), pageCount: 10), 0, "Int.min doesn't trap")
        check(PageNumber.index(typed: String(Int.max), pageCount: 10), 9, "Int.max doesn't trap")
        check(PageNumber.index(typed: "99999999999999999999", pageCount: 10), nil, "too big for Int: not a number")
        check(PageNumber.index(typed: "two", pageCount: 10), nil, "not a number")
        check(PageNumber.index(typed: "", pageCount: 10), nil, "nothing typed")
        check(PageNumber.index(typed: "1", pageCount: 0), nil, "no pages")
        check(PageNumber.shown(index: 4, pageCount: 10), 5, "current page 5")
        check(PageNumber.shown(index: NSNotFound, pageCount: 10), 1, "a page not in the document (NSNotFound) doesn't trap")
        check(PageNumber.shown(index: nil, pageCount: 10), 1, "no current page")
        check(PageNumber.shown(index: 10, pageCount: 10), 1, "an index past the end")
        if failures == 0 { print("all passed") } else { print("\(failures) failed"); exit(1) }
    }
}
