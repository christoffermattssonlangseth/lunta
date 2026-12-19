import XCTest

/// iPad: a Pencil stroke along a line of the reading view highlights the words under it and no
/// more (PencilReader.swift, luntaSelectionBetween). The line is found where iOS says it is on
/// screen, stroked with a finger (`-pencilAnyInput`: the simulator has no Pencil), and the highlight
/// saved is read back from Highlights & Notes. A user reported strokes highlighting the wrong lines:
/// widening the stroke's ends to whole words ran across block edges (the page's text nodes are
/// joined with nothing between them, so a heading's last word and the paragraph's first read as one),
/// and a stroke from the abstract's first word took in the "Abstract" heading above it.
///   xcodebuild test … -only-testing:LuntaiOSUITests/PencilReadingTests
final class PencilReadingTests: XCTestCase {
    var app: XCUIApplication!

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    /// The top of the paper, as it opens.
    func testStrokeAtTheTop() throws {
        // the abstract: the first paragraph (the same sentence opens later ones; firstMatch is this one)
        try stroke(opening: "Cells in the developing cortex", expect: "Cells in")
    }

    /// Further down, brought on screen with Find in Paper: the page scrolled.
    func testStrokeScrolledDown() throws {
        try stroke(opening: "Our maps show that layer identity", expect: "Our maps show", find: "Our maps show")
    }

    /// In pages, on the second page (the title, authors and summary fill the first; turned with a tap at
    /// the page's right edge). A sideways stroke there went back a page and highlighted nothing: the
    /// scroll view's swipe had taken the Pencil back (keepScrollingFromPencil).
    func testStrokeInPages() throws {
        try stroke(opening: "Cells in the developing cortex", expect: "Cells in", paged: true)
    }

    // MARK: -

    func stroke(opening: String, expect: String, find: String? = nil, paged: Bool = false) throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "the Pencil in the reading view is iPad only")
        // portrait: the reader has the whole width, and the abstract is on screen as the paper opens
        XCUIDevice.shared.orientation = .portrait
        let fixture = Bundle(for: PencilReadingTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", paged ? "YES" : "NO", "-readerFontScale", "1",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US",
                               "-openPaper", "fx:reading", "-pencilAnyInput"]
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        // the reader beside the library at full iPad width: on a narrow one (iPad mini in portrait, as in
        // scripts/ui-check.sh) the bar's Find and the ⋯ menu are laid out differently
        try XCTSkipIf(app.windows.firstMatch.frame.width < 1000, "needs a full-width iPad (an iPad mini is narrower)")
        XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
        Thread.sleep(forTimeInterval: 5)
        if let find {
            app.buttons["Find in Paper"].firstMatch.tap()
            let field = app.textFields["Find in Paper"].firstMatch
            XCTAssertTrue(field.waitForExistence(timeout: 5), "no Find in Paper field")
            field.typeText(find + "\n")
            Thread.sleep(forTimeInterval: 3)
            app.buttons["Done"].firstMatch.tap()
            Thread.sleep(forTimeInterval: 2)
        }
        if paged {
            let page = app.webViews.firstMatch.frame
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: page.maxX - 30, dy: page.midY)).tap()
        }
        // the paragraph, where iOS has it on screen (once it has come to rest)
        let para = app.webViews.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", opening)).firstMatch
        XCTAssertTrue(para.waitForExistence(timeout: 10), "“\(opening)…” isn't in the reading view")
        let screen = app.windows.firstMatch.frame.insetBy(dx: 0, dy: 60)
        for _ in 0..<60 where !screen.contains(CGPoint(x: para.frame.minX + 10, y: para.frame.minY + 10)) {
            Thread.sleep(forTimeInterval: 1)
        }
        Thread.sleep(forTimeInterval: 1)
        let f = para.frame
        let w = XCTAttachment(string: "window \(app.windows.firstMatch.frame)\nparagraph \(f)\n\n" + app.webViews.firstMatch.debugDescription.prefix(6000))
        w.name = "reading view"; w.lifetime = .keepAlways; add(w)
        guard screen.contains(CGPoint(x: f.minX + 10, y: f.minY + 10)) else {
            shot("not on screen"); XCTFail("“\(opening)…” isn't on screen: \(f)"); return
        }
        let before = quotes()

        // along its first line: from inside the first word to ~3 words on
        let y = f.minY + min(10, f.height / 2)
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let a = origin.withOffset(CGVector(dx: f.minX + 4, dy: y))
        let b = origin.withOffset(CGVector(dx: f.minX + min(110, f.width - 4), dy: y))
        shot("before stroke")
        a.press(forDuration: 0.05, thenDragTo: b)
        shot("just after stroke")
        Thread.sleep(forTimeInterval: 2)
        shot("2 s after stroke")

        let added = quotes().subtracting(before)
        XCTAssertEqual(added.count, 1, "the stroke over “\(opening)…” (\(f)) didn't save one highlight: \(added)")
        let q = added.first ?? ""
        XCTAssertTrue(q.hasPrefix(expect), "the stroke over “\(opening)…” highlighted “\(q)” instead")
    }

    func shot(_ name: String) {
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot()); a.name = name; a.lifetime = .keepAlways; add(a)
    }

    /// The quotes listed in Highlights & Notes (its sheet opened, read, closed).
    func quotes() -> Set<String> {
        app.buttons["reader.more"].firstMatch.tap()
        let item = app.buttons["Highlights & Notes"].firstMatch
        guard item.waitForExistence(timeout: 5) else { XCTFail("no Highlights & Notes"); return [] }
        item.tap()
        _ = app.navigationBars["Highlights & Notes"].firstMatch.waitForExistence(timeout: 5)
        Thread.sleep(forTimeInterval: 1)
        // every label in the sheet's list: a row's quote may be its own text or part of its button's label
        let list = app.collectionViews.containing(.button, identifier: "annotation-edit").firstMatch
        let labels = list.descendants(matching: .any).allElementsBoundByIndex.map(\.label).filter { $0.count > 8 }
        let d = XCTAttachment(string: list.exists ? list.debugDescription : app.debugDescription)
        d.name = "Highlights & Notes"; d.lifetime = .keepAlways; add(d)
        app.buttons["Done"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 1)
        return Set(labels)
    }
}
