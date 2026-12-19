import XCTest

/// iPad: strokes on a PDF page through PencilKit's canvas, as the Pencil makes them (with
/// `-inkAnyInput` the canvas takes a finger, which is all the simulator has). Lunta 1.3 crashed
/// on a stroke's first touch: the canvas was its own delegate, and PencilKit's
/// `_canvasViewWillBeginDrawing:` called itself until the stack ran out. Run alone:
///   xcodebuild test … -only-testing:LuntaiOSUITests/InkStrokeTests
final class InkStrokeTests: XCTestCase {
    /// Also the reader's Undo and Redo buttons, for strokes (they go to the window's undo manager).
    func testStrokesOnAPDFPage() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "drawing on PDFs is iPad only")
        // landscape: the list beside the PDF (in portrait an iPad mini's list lies over it)
        XCUIDevice.shared.orientation = .landscapeLeft
        let fixture = Bundle(for: InkStrokeTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        let app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US",
                               "-openPaper", "fx:reading", "-pdfMode", "-inkMarkup", "-inkAnyInput"]
        // the core's HTTP client through a closed port: nothing goes online
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        defer { app.terminate(); XCUIDevice.shared.orientation = .portrait }

        let markup = app.buttons["Markup on"]
        XCTAssertTrue(markup.waitForExistence(timeout: 20), "Markup didn't come on in the PDF")
        // PDFKit's element for page 1 (the fixture's PDF says "Page 1 of the fixture PDF." over and over)
        let page = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 1 of the fixture PDF'")).firstMatch
        XCTAssertTrue(page.waitForExistence(timeout: 10), "page 1 of the PDF isn't on screen")
        let f = page.frame
        XCTAssertGreaterThan(f.width, 100, "page 1 is too small to draw on: \(f)")
        XCTAssertEqual(markup.value as? String, "0 strokes on page 1")

        // two strokes across page 1's text (the window's coordinates)
        let origin = app.coordinate(withNormalizedOffset: .zero)
        for (k, y) in [0.15, 0.3].enumerated() {
            let a = origin.withOffset(CGVector(dx: f.minX + f.width * 0.15, dy: f.minY + f.height * y))
            let b = origin.withOffset(CGVector(dx: f.minX + f.width * 0.85, dy: f.minY + f.height * (y + 0.03)))
            a.press(forDuration: 0.1, thenDragTo: b)
            Thread.sleep(forTimeInterval: 1.5)
            XCTAssertEqual(app.state, .runningForeground, "Lunta quit after stroke \(k + 1) (a crash)")
            guard app.state == .runningForeground else { return }
            XCTAssertEqual(markup.value as? String, "\(k + 1) strokes on page 1", "the stroke didn't land on the page")
        }

        // the bar's Undo takes the last stroke away, Redo puts it back (the drawing is saved each time)
        let undo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch
        let redo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Redo'")).firstMatch
        XCTAssertTrue(undo.waitForExistence(timeout: 5), "no Undo button in the reader's bar")
        XCTAssertTrue(undo.isEnabled, "Undo is dimmed after two strokes")
        undo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(markup.value as? String, "1 strokes on page 1", "Undo didn't take the last stroke away")
        XCTAssertTrue(redo.isEnabled, "Redo is dimmed after an undo")
        redo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(markup.value as? String, "2 strokes on page 1", "Redo didn't put the stroke back")
    }
}
