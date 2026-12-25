import XCTest

/// iPad: strokes on a PDF page through PencilKit's canvas, as the Pencil makes them (with
/// `-inkAnyInput` the canvas takes a finger, which is all the simulator has). Lunta 1.3 crashed
/// on a stroke's first touch: the canvas was its own delegate, and PencilKit's
/// `_canvasViewWillBeginDrawing:` called itself until the stack ran out. Run alone:
///   xcodebuild test … -only-testing:LuntaiOSUITests/InkStrokeTests
final class InkStrokeTests: XCTestCase {
    /// The Markup button's stroke count, without the test notes after it ("[…]").
    private func strokes(_ e: XCUIElement) -> String {
        let v = (e.value as? String) ?? ""
        return v.components(separatedBy: " [").first ?? v
    }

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
        XCTAssertEqual(strokes(markup), "0 strokes on page 1")

        // two strokes across page 1's text (the window's coordinates)
        let origin = app.coordinate(withNormalizedOffset: .zero)
        for (k, y) in [0.15, 0.3].enumerated() {
            let a = origin.withOffset(CGVector(dx: f.minX + f.width * 0.15, dy: f.minY + f.height * y))
            let b = origin.withOffset(CGVector(dx: f.minX + f.width * 0.85, dy: f.minY + f.height * (y + 0.03)))
            a.press(forDuration: 0.1, thenDragTo: b)
            Thread.sleep(forTimeInterval: 1.5)
            XCTAssertEqual(app.state, .runningForeground, "Lunta quit after stroke \(k + 1) (a crash)")
            guard app.state == .runningForeground else { return }
            XCTAssertEqual(strokes(markup), "\(k + 1) strokes on page 1", "the stroke didn't land on the page")
        }

        // the bar's Undo takes the last stroke away, Redo puts it back (the drawing is saved each time)
        let undo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch
        let redo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Redo'")).firstMatch
        XCTAssertTrue(undo.waitForExistence(timeout: 5), "no Undo button in the reader's bar")
        XCTAssertTrue(undo.isEnabled, "Undo is dimmed after two strokes")
        undo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(strokes(markup), "1 strokes on page 1", "Undo didn't take the last stroke away")
        XCTAssertTrue(redo.isEnabled, "Redo is dimmed after an undo")
        redo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(strokes(markup), "2 strokes on page 1", "Redo didn't put the stroke back")
    }

    /// A stroke from the bottom of page 1 over the break onto page 2 is drawn on both pages (each
    /// page has its own canvas: it was cut off where page 1 ended). From a user's screen recording.
    func testAStrokeOverThePageBreak() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "drawing on PDFs is iPad only")
        XCUIDevice.shared.orientation = .portrait
        let fixture = Bundle(for: InkStrokeTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        let app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US",
                               "-openPaper", "fx:reading", "-pdfMode", "-inkMarkup", "-inkAnyInput"]
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        defer { app.terminate() }
        let markup = app.buttons["Markup on"]
        XCTAssertTrue(markup.waitForExistence(timeout: 20), "Markup didn't come on in the PDF")
        let page2 = app.otherElements.matching(NSPredicate(format: "label BEGINSWITH 'Page 2 of the fixture PDF'")).firstMatch
        let window = app.windows.firstMatch.frame
        // page 1's foot and page 2's top on the screen together: scrolled with a finger (a finger
        // draws too with -inkAnyInput, so Markup goes off for the scroll and on again)
        markup.tap()
        XCTAssertTrue(app.buttons["Markup off"].waitForExistence(timeout: 5))
        var tries = 0
        while !(page2.exists && page2.frame.minY < window.maxY - 250 && page2.frame.minY > window.minY + 350), tries < 12 {
            if page2.exists && page2.frame.minY < window.minY + 350 { app.swipeDown(velocity: .slow) } else { app.swipeUp(velocity: .slow) }
            Thread.sleep(forTimeInterval: 1); tries += 1
        }
        app.buttons["Markup off"].tap()
        XCTAssertTrue(markup.waitForExistence(timeout: 5))
        // page 2's text starts 60 points below its top (UITestFixture.pdf), 475 points wide
        let t = page2.frame, scale = t.width / 475, top = t.minY - 60 * scale
        XCTAssertGreaterThan(top, window.minY + 150, "page 2's top isn't on the screen with page 1 above it: \(t)")
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let a = origin.withOffset(CGVector(dx: t.minX + t.width * 0.3, dy: top - 90 * scale))
        let b = origin.withOffset(CGVector(dx: t.minX + t.width * 0.5, dy: top + 40 * scale))
        a.press(forDuration: 0.1, thenDragTo: b)
        Thread.sleep(forTimeInterval: 2)
        let drawn = (markup.value as? String) ?? ""
        XCTAssertTrue(drawn.hasPrefix("1 strokes on page 1, 1 on page 2"), "the stroke over the break wasn't drawn on both pages: \(drawn)")
        // one Undo takes the whole stroke away, from both pages
        let undo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch
        XCTAssertTrue(undo.waitForExistence(timeout: 5) && undo.isEnabled, "no Undo after the stroke")
        undo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertTrue(((markup.value as? String) ?? "").hasPrefix("0 strokes on page 1") && !((markup.value as? String) ?? "").contains("on page 2"),
                      "one Undo didn't take the stroke away from both pages: \(markup.value ?? "")")
        // and one Redo puts it back on both
        let redo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Redo'")).firstMatch
        XCTAssertTrue(redo.isEnabled, "Redo is dimmed after the undo")
        redo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(strokes(markup), "1 strokes on page 1, 1 on page 2", "one Redo didn't put the stroke back on both pages")
    }
}
