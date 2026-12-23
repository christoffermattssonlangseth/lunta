import XCTest

/// iPad, the reader read full screen in landscape (a wide reader): Highlights & Notes and References
/// open beside the text instead of over it, the navigator shows the contents or the PDF's pages, the
/// PDF can show two pages side by side; and the reading view's figure cards are buttons VoiceOver can
/// name, with Previous / Next in the figure viewer. Run alone:
///   xcodebuild test … -only-testing:LuntaiOSUITests/WideReaderTests
final class WideReaderTests: XCTestCase {
    var app: XCUIApplication!

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    private func launch(_ extra: [String], pdf: Bool = false) throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "iPad only")
        XCUIDevice.shared.orientation = .landscapeLeft
        let fixture = Bundle(for: WideReaderTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", "NO", "-readerFigurePanel", "NO",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-openPaper", "fx:reading", "-fullScreen"]
            + (pdf ? ["-pdfMode"] : []) + extra
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        XCTAssertTrue(app.buttons["reader.more"].firstMatch.waitForExistence(timeout: 30), "the reader didn't open")
        if pdf {
            let page = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 1 of the fixture PDF'")).firstMatch
            XCTAssertTrue(page.waitForExistence(timeout: 30), "the PDF didn't open")
        } else {
            XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
            let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"),
                                                 object: app.descendants(matching: .any)["reader.opening"].firstMatch)
            XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 25), .completed, "the reading view's page didn't draw itself")
        }
        // -fullScreen hides the library's columns a moment after the reader opens
        Thread.sleep(forTimeInterval: 2.5)
    }

    private func menu(_ item: String) {
        app.buttons["reader.more"].firstMatch.tap()
        let b = app.buttons[item].firstMatch
        XCTAssertTrue(b.waitForExistence(timeout: 4), "no \(item) in the ⋯ menu")
        b.tap()
        Thread.sleep(forTimeInterval: 1.2)
    }

    private func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }

    private var readingPage: XCUIElement { app.webViews.firstMatch }

    func testHighlightsAndReferencesOpenBesideTheText() throws {
        try launch([])
        let width = app.windows.firstMatch.frame.width
        menu("Highlights & Notes")
        let panel = element("reader.highlightsPanel")
        XCTAssertTrue(panel.waitForExistence(timeout: 5), "Highlights & Notes didn't open beside the text")
        XCTAssertFalse(app.navigationBars["Highlights & Notes"].exists, "Highlights & Notes opened as a sheet in a wide reader")
        XCTAssertGreaterThan(panel.frame.minX, width * 0.55, "the panel isn't on the right: \(panel.frame)")
        XCTAssertLessThanOrEqual(readingPage.frame.maxX, panel.frame.minX + 2, "the text is under the panel, not beside it")
        XCTAssertGreaterThan(readingPage.frame.width, 480, "the text has too little room beside the panel")
        // the text can still be read and scrolled beside it, and a highlight in the list is shown there
        XCTAssertTrue(app.buttons["annotation-edit"].firstMatch.waitForExistence(timeout: 5), "the panel lists no highlights")

        // References takes its place; its close button closes it
        menu("References")
        let refs = element("reader.referencesPanel")
        XCTAssertTrue(refs.waitForExistence(timeout: 5), "References didn't open beside the text")
        XCTAssertFalse(panel.exists, "Highlights & Notes stayed open beside References")
        XCTAssertFalse(app.navigationBars["References"].exists, "References opened as a sheet in a wide reader")
        app.buttons["Hide References"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 1)
        XCTAssertFalse(refs.exists, "References didn't close")
        XCTAssertGreaterThan(readingPage.frame.width, width * 0.9, "the text didn't take the panel's room back")
    }

    func testNavigatorShowsTheContents() throws {
        try launch([])
        let button = app.buttons["reader.navigatorButton"].firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 5), "no navigator button in a wide reader")
        XCTAssertEqual(button.label, "Show Contents")
        button.tap()
        let nav = element("reader.navigator")
        XCTAssertTrue(nav.waitForExistence(timeout: 5), "the navigator didn't open")
        XCTAssertLessThan(nav.frame.minX, 10, "the navigator isn't on the left: \(nav.frame)")
        XCTAssertGreaterThanOrEqual(readingPage.frame.minX, nav.frame.maxX - 2, "the text is under the navigator, not beside it")
        XCTAssertEqual(button.label, "Hide Contents")
        // a section in it: the text goes there, the navigator stays
        let entry = nav.buttons["Introduction"].firstMatch
        XCTAssertTrue(entry.waitForExistence(timeout: 3), "the contents don't list the fixture's Introduction")
        entry.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertTrue(nav.exists, "the navigator closed when a section was picked")
        // with Highlights & Notes too (a 13-inch iPad in landscape has room for both)
        menu("Highlights & Notes")
        XCTAssertTrue(element("reader.highlightsPanel").waitForExistence(timeout: 5), "Highlights & Notes didn't open")
        if app.windows.firstMatch.frame.width >= 1180 {
            XCTAssertTrue(nav.exists, "the navigator closed although both panels fit")
        }
        button.tap()
        Thread.sleep(forTimeInterval: 1)
        XCTAssertFalse(nav.exists, "the navigator didn't close")
    }

    func testPDFPagesAndTwoPagesSideBySide() throws {
        try launch([], pdf: true)
        let button = app.buttons["reader.navigatorButton"].firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 5), "no navigator button beside the PDF")
        XCTAssertEqual(button.label, "Show Pages")
        button.tap()
        XCTAssertTrue(element("reader.pdfPages").waitForExistence(timeout: 5), "the PDF's page thumbnails aren't shown")
        button.tap()
        Thread.sleep(forTimeInterval: 1)

        let page1 = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 1 of the fixture PDF'")).firstMatch
        let page2 = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 2 of the fixture PDF'")).firstMatch
        let one = page1.frame
        menu("Two Pages Side by Side")
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertTrue(page2.waitForExistence(timeout: 5), "page 2 isn't on screen in two-page view")
        // (the elements are the pages' text, which starts lower on page 1, below the title: side by
        // side, they overlap in height)
        XCTAssertTrue(page2.frame.minY < page1.frame.maxY && page1.frame.minY < page2.frame.maxY,
                      "pages 1 and 2 aren't side by side: \(page1.frame) \(page2.frame)")
        XCTAssertGreaterThan(page2.frame.minX, page1.frame.maxX - 2, "page 2 isn't to the right of page 1")
        XCTAssertLessThan(page1.frame.width, one.width * 0.75, "the pages weren't fitted two to the width")
        // and back to one page
        menu("Two Pages Side by Side")
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertGreaterThan(page1.frame.width, one.width * 0.9, "one page again isn't as wide as before")
    }

    func testFigureCardsAreNamedButtonsAndTheViewerSteps() throws {
        try launch([])
        // the card: a button named by the figure's label and title (VoiceOver reads that)
        let card = readingPage.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Figure 1:'")).firstMatch
        for _ in 0..<6 where !(card.exists && card.isHittable) {
            readingPage.swipeUp()
            Thread.sleep(forTimeInterval: 0.8)
        }
        XCTAssertTrue(card.exists, "no figure card named \"Figure 1: …\" in the reading view")
        card.tap()
        let next = app.buttons["figure.next"].firstMatch, previous = app.buttons["figure.previous"].firstMatch
        XCTAssertTrue(next.waitForExistence(timeout: 6), "no Next Figure button in the iPad's figure viewer")
        XCTAssertEqual(next.label, "Next Figure")
        XCTAssertFalse(previous.isEnabled, "Previous Figure isn't dimmed at the first figure")
        next.tap()
        Thread.sleep(forTimeInterval: 1)
        // (the viewer's title: "Figure 2, 2 of 3", one element for VoiceOver)
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Figure 2' AND label CONTAINS '2 of'")).firstMatch
                        .waitForExistence(timeout: 3), "Next Figure didn't show Figure 2")
        XCTAssertTrue(previous.isEnabled, "Previous Figure is dimmed at the second figure")
        previous.tap()
        Thread.sleep(forTimeInterval: 1)
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Figure 1' AND label CONTAINS '1 of'")).firstMatch
                        .waitForExistence(timeout: 3), "Previous Figure didn't go back to Figure 1")
    }

    /// Larger Text (an accessibility size, as a launch argument stands in for Settings): the reading
    /// view's text grows with it (it used to stay at the reader's own size), and the find bar puts its
    /// field on a line of its own.
    func testLargerTextReachesTheReadingViewAndTheFindBar() throws {
        try launch([])
        let heading = readingPage.staticTexts["Abstract"].firstMatch
        XCTAssertTrue(heading.waitForExistence(timeout: 5), "no Abstract heading in the reading view")
        let normal = heading.frame.height
        app.terminate()

        try launch(["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"])
        let big = readingPage.staticTexts["Abstract"].firstMatch
        XCTAssertTrue(big.waitForExistence(timeout: 5), "no Abstract heading in the reading view")
        let large = big.frame.height
        XCTAssertGreaterThan(large, normal * 1.8, "the reading view's text didn't follow Larger Text: \(normal) → \(large)")

        app.typeKey("f", modifierFlags: .command)
        let field = app.textFields["Find in paper"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5), "⌘F didn't open the find bar")
        let done = app.buttons["Done"].firstMatch
        XCTAssertTrue(done.exists, "no Done in the find bar")
        XCTAssertGreaterThanOrEqual(done.frame.minY, field.frame.maxY - 2,
                                    "the find bar's buttons aren't below its field at a large text size: \(field.frame) \(done.frame)")
        XCTAssertGreaterThan(field.frame.width, 300, "the find field is squeezed at a large text size: \(field.frame)")
    }
}
