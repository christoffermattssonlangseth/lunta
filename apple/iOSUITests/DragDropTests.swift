import XCTest

/// Drag and drop in the library, and the Annotated PDF in Share:
/// - PDFs dropped from another app are copied while the drop lasts and added, each one's result
///   shown (a test can't drag from another app: `-dropTestItems` drops a PDF given as a file, one
///   given only as data and a text, through the same code as a real drop);
/// - a paper row dragged onto a folder in the sidebar is put in it;
/// - a stroke drawn on the PDF is in the annotated copy Share offers.
/// Run alone:
///   xcodebuild test … -only-testing:LuntaiOSUITests/DragDropTests
final class DragDropTests: XCTestCase {
    var app: XCUIApplication!

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    private func launch(_ extra: [String]) {
        XCUIDevice.shared.orientation = .landscapeLeft
        let fixture = Bundle(for: DragDropTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", "NO",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US"] + extra
        // the core's HTTP client through a closed port: nothing goes online
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
    }

    func testDroppedPDFsAreAddedWithEachOnesResult() throws {
        launch(["-dropTestItems", "-allColumns"])
        let headline = app.staticTexts["2 added, 1 couldn't be added"]
        XCTAssertTrue(headline.waitForExistence(timeout: 90), "no results card for the drop: \(app.staticTexts.allElementsBoundByIndex.map(\.label).prefix(40))")
        let rows = app.descendants(matching: .any).matching(identifier: "added-pdf")
        XCTAssertEqual(rows.count, 3, "a result for each dropped item")
        XCTAssertTrue(app.staticTexts["Not a PDF"].exists, "the text dropped isn't reported as not a PDF")
        // both PDFs are in the library now
        XCTAssertTrue(app.staticTexts["Dropped one"].firstMatch.exists, "the PDF given as a file isn't in the list")
        XCTAssertTrue(app.staticTexts["Dropped two"].firstMatch.exists, "the PDF given as data isn't in the list")
    }

    func testDraggingAPaperOntoAFolder() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "the sidebar beside the list is the iPad's")
        launch(["-allColumns"])
        let folder = app.staticTexts["Reading group"].firstMatch
        XCTAssertTrue(folder.waitForExistence(timeout: 30), "no Reading group folder in the sidebar")
        // a paper that isn't in the folder (one of the last added: at the top of the list)
        let name = "Cellpose: a generalist algorithm for cellular segmentation"
        let title = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
        XCTAssertTrue(title.waitForExistence(timeout: 10), "no row “\(name)”: \(app.staticTexts.allElementsBoundByIndex.prefix(30).map(\.label))")
        title.press(forDuration: 1.0, thenDragTo: folder)
        Thread.sleep(forTimeInterval: 2)
        XCTAssertEqual(app.state, .runningForeground, "Lunta quit on the drop (a crash)")
        // the folder lists it (once the list is the folder's: a paper not in it gone)
        folder.tap()
        let other = app.staticTexts["Training Compute-Optimal Large Language Models"].firstMatch
        XCTAssertTrue(other.waitForNonExistence(timeout: 10), "the list didn't change to the folder")
        let moved = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
        XCTAssertTrue(moved.waitForExistence(timeout: 10), "“\(name)” isn't in the folder it was dropped on")
    }

    func testAStrokeIsInTheAnnotatedPDF() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "drawing on PDFs is iPad only")
        launch(["-openPaper", "fx:reading", "-pdfMode", "-inkMarkup", "-inkAnyInput"])
        let markup = app.buttons["Markup on"]
        XCTAssertTrue(markup.waitForExistence(timeout: 30), "Markup didn't come on in the PDF")
        let page = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 1 of the fixture PDF'")).firstMatch
        XCTAssertTrue(page.waitForExistence(timeout: 10), "page 1 of the PDF isn't on screen")
        let f = page.frame
        let origin = app.coordinate(withNormalizedOffset: .zero)
        origin.withOffset(CGVector(dx: f.minX + f.width * 0.15, dy: f.minY + f.height * 0.2))
            .press(forDuration: 0.1, thenDragTo: origin.withOffset(CGVector(dx: f.minX + f.width * 0.85, dy: f.minY + f.height * 0.23)))
        Thread.sleep(forTimeInterval: 0.3)
        XCTAssertEqual(markup.value as? String, "1 strokes on page 1", "the stroke didn't land on the page")

        // at once (the stroke may not be in its file yet): Share › Annotated PDF has it
        app.buttons["reader.more"].firstMatch.tap()
        let share = app.buttons["Share…"].firstMatch
        XCTAssertTrue(share.waitForExistence(timeout: 5), "no Share… in the reader's menu")
        share.tap()
        let annotated = app.descendants(matching: .any).matching(identifier: "share-annotated-pdf").firstMatch
        XCTAssertTrue(annotated.waitForExistence(timeout: 30), "Share has no Annotated PDF")
        XCTAssertTrue(annotated.label.contains("ink on 1 page"), "the annotated PDF hasn't the stroke: \(annotated.label)")
    }
}
