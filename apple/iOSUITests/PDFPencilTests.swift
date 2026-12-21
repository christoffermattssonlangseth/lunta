import XCTest

/// iPad: a Pencil stroke along a line of the PDF highlights it as Lunta's highlight (PDFPencil.swift),
/// shown in Highlights & Notes and in the reading view; in Markup the Pencil draws instead. A finger
/// stands in for the Pencil (`-pencilAnyInput`: the simulator has none). A user asked for it (issue #1).
final class PDFPencilTests: XCTestCase {
    var app: XCUIApplication!

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    func testStrokeHighlightsInThePDF() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "the Pencil is iPad only")
        XCUIDevice.shared.orientation = .landscapeLeft
        let fixture = Bundle(for: PDFPencilTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-highlightModeColor", "green",
                               "-openPaper", "fx:reading", "-pdfMode", "-pencilAnyInput"]
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        let button = app.buttons["Pencil highlights"]
        XCTAssertTrue(button.waitForExistence(timeout: 20), "no Pencil highlighter in the PDF's bar")
        let page = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 1 of the fixture PDF'")).firstMatch
        XCTAssertTrue(page.waitForExistence(timeout: 10), "page 1 of the PDF isn't on screen")
        Thread.sleep(forTimeInterval: 2)
        let f = page.frame
        let before = quotes()

        let origin = app.coordinate(withNormalizedOffset: .zero)
        let y = f.minY + f.height * 0.15
        origin.withOffset(CGVector(dx: f.minX + f.width * 0.12, dy: y))
            .press(forDuration: 0.05, thenDragTo: origin.withOffset(CGVector(dx: f.minX + f.width * 0.5, dy: y)))
        Thread.sleep(forTimeInterval: 2)
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot()); shot.name = "after stroke"; shot.lifetime = .keepAlways; add(shot)
        XCTAssertEqual(app.state, .runningForeground, "Lunta quit after the stroke")
        let added = quotes().subtracting(before)
        XCTAssertEqual(added.count, 1, "the stroke didn't save one highlight: \(added)")
        XCTAssertTrue(added.first?.contains("fixture") == true || added.first?.contains("Page") == true,
                      "the stroke highlighted “\(added.first ?? "")”")

        // Markup: the Pencil draws, and highlights nothing
        app.buttons["Markup off"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Pencil highlights off"].waitForExistence(timeout: 5), "Markup didn't turn the highlighter off")
        let before2 = quotes()
        let y2 = f.minY + f.height * 0.3
        origin.withOffset(CGVector(dx: f.minX + f.width * 0.12, dy: y2))
            .press(forDuration: 0.05, thenDragTo: origin.withOffset(CGVector(dx: f.minX + f.width * 0.5, dy: y2)))
        Thread.sleep(forTimeInterval: 2)
        XCTAssertEqual(quotes().subtracting(before2).count, 0, "a stroke in Markup made a highlight")
        app.buttons["Pencil highlights off"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Markup off"].waitForExistence(timeout: 5), "the highlighter didn't turn Markup off")
    }

    /// The quotes listed in Highlights & Notes (its sheet opened, read, closed).
    func quotes() -> Set<String> {
        app.buttons["reader.more"].firstMatch.tap()
        let item = app.buttons["Highlights & Notes"].firstMatch
        guard item.waitForExistence(timeout: 5) else { XCTFail("no Highlights & Notes"); return [] }
        item.tap()
        _ = app.navigationBars["Highlights & Notes"].firstMatch.waitForExistence(timeout: 5)
        Thread.sleep(forTimeInterval: 1)
        let list = app.collectionViews.containing(.button, identifier: "annotation-edit").firstMatch
        let labels = list.descendants(matching: .any).allElementsBoundByIndex.map(\.label).filter { $0.count > 8 && !$0.contains("scroll bar") }
        app.buttons["Done"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 1)
        return Set(labels)
    }
}
