import XCTest

/// iPad: a window made narrow (Split View, Stage Manager) and wide again keeps the paper being read
/// as it was: the same reader, with its Pencil strokes' Undo, its Find, its view (PDF or reading
/// view). Lunta used to swap the iPad's library for the iPhone's screens at compact width, which
/// made a new reader each time. A test can't resize the simulator's window, so the app's DEBUG ⌃⌥⌘C
/// makes the window compact width (as a narrow window is) and back. Run alone:
///   xcodebuild test … -only-testing:LuntaiOSUITests/ResizeTests
final class ResizeTests: XCTestCase {
    var app: XCUIApplication!

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    private func launch(_ extra: [String]) {
        XCUIDevice.shared.orientation = .landscapeLeft
        let fixture = Bundle(for: ResizeTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", "NO",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-openPaper", "fx:reading"] + extra
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
    }

    /// The window compact width, or regular again.
    private func toggleNarrow(_ why: String) {
        app.typeKey("c", modifierFlags: [.command, .option, .control])
        Thread.sleep(forTimeInterval: 2.5)
        XCTAssertEqual(app.state, .runningForeground, "Lunta quit when the window was made \(why) (a crash)")
    }

    private func undoInMenu() -> XCUIElement {
        app.buttons["reader.more"].firstMatch.tap()
        return app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch
    }

    func testPDFStrokesAndUndoSurviveANarrowWindow() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "iPad windows only")
        launch(["-pdfMode", "-inkMarkup", "-inkAnyInput"])
        let markup = app.buttons["Markup on"]
        XCTAssertTrue(markup.waitForExistence(timeout: 30), "Markup didn't come on in the PDF")
        let page = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 1 of the fixture PDF'")).firstMatch
        XCTAssertTrue(page.waitForExistence(timeout: 10), "page 1 of the PDF isn't on screen")
        let f = page.frame
        let origin = app.coordinate(withNormalizedOffset: .zero)
        origin.withOffset(CGVector(dx: f.minX + f.width * 0.15, dy: f.minY + f.height * 0.2))
            .press(forDuration: 0.1, thenDragTo: origin.withOffset(CGVector(dx: f.minX + f.width * 0.85, dy: f.minY + f.height * 0.23)))
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(markup.value as? String, "1 strokes on page 1", "the stroke didn't land on the page")

        toggleNarrow("narrow")
        // the same reader: still the PDF, Markup still on, the stroke there, and it can still be undone
        // (in a narrow window Undo is in the ⋯ menu)
        XCTAssertTrue(markup.waitForExistence(timeout: 5), "the PDF's Markup is gone in a narrow window (a new reader?)")
        XCTAssertEqual(markup.value as? String, "1 strokes on page 1", "the stroke is gone in a narrow window")
        XCTAssertFalse(app.buttons["Show Library"].exists || app.buttons["Read Full Screen"].exists,
                       "a narrow window shows one column: no Read Full Screen")
        // (the simulated narrow window keeps its full width, so Undo may still be in the bar; in a
        // narrower reader it is in the ⋯ menu)
        let undo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch
        if undo.waitForExistence(timeout: 3) {
            XCTAssertTrue(undo.isEnabled, "Undo is dimmed in a narrow window: the reader's Undo history was lost")
        } else {
            let item = undoInMenu()
            XCTAssertTrue(item.waitForExistence(timeout: 5), "nothing to undo in a narrow window: the reader's Undo history was lost")
            app.typeKey(XCUIKeyboardKey.escape.rawValue, modifierFlags: [])
            if item.exists { app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.95)).tap() }
            Thread.sleep(forTimeInterval: 1)
        }

        toggleNarrow("wide again")
        XCTAssertTrue(markup.waitForExistence(timeout: 5), "the PDF's Markup is gone when the window is wide again")
        XCTAssertEqual(markup.value as? String, "1 strokes on page 1", "the stroke is gone when the window is wide again")
        let barUndo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch
        XCTAssertTrue(barUndo.waitForExistence(timeout: 5), "no Undo in the bar of a wide window")
        XCTAssertTrue(barUndo.isEnabled, "Undo is dimmed after the window was narrow: the history was lost")
        barUndo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(markup.value as? String, "0 strokes on page 1", "Undo didn't take the stroke away")
    }

    func testFindSurvivesANarrowWindow() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "iPad windows only")
        launch([])
        XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"),
                                             object: app.descendants(matching: .any)["reader.opening"].firstMatch)
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 25), .completed, "the reading view's page didn't draw itself")
        app.buttons["Find in Paper"].firstMatch.tap()
        let field = app.textFields["Find in Paper"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5), "no find field")
        field.typeText("the")
        Thread.sleep(forTimeInterval: 1.5)

        toggleNarrow("narrow")
        XCTAssertTrue(field.waitForExistence(timeout: 5), "Find closed in a narrow window (a new reader?)")
        XCTAssertEqual(field.value as? String, "the", "Find lost its words in a narrow window")
        toggleNarrow("wide again")
        XCTAssertTrue(field.waitForExistence(timeout: 5), "Find closed when the window was wide again")
        XCTAssertEqual(field.value as? String, "the", "Find lost its words when the window was wide again")
        XCTAssertTrue(app.buttons["Figures"].firstMatch.exists, "not the reading view any more")
    }
}
