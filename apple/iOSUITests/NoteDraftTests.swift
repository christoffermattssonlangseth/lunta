import XCTest

/// iPad: a new note is a draft until its editor's Save (HighlightDraft, Highlights.swift). A note made
/// with the Pencil (a long press on a paragraph, with a finger standing in: `-pencilAnyInput`) on the
/// fixture's abstract takes in the yellow highlight there; Cancel must leave that highlight as it was
/// and leave nothing to undo, and Save must be one change that one Undo takes away. Editing a note
/// is undone too. In the PDF, a short selection over a page break is drawn on both pages, and still
/// after the PDF is opened again (Annotation.spans).
///   xcodebuild test … -only-testing:LuntaiOSUITests/NoteDraftTests
final class NoteDraftTests: XCTestCase {
    var app: XCUIApplication!

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    func testCancelLeavesTheHighlightUnderTheNoteAsItWas() throws {
        try openReader()
        let before = quoteList()
        XCTAssertTrue(before.contains { $0.contains("switch on layer-specific") }, "the fixture's abstract highlight isn't listed: \(before)")
        XCTAssertFalse(undoButton.isEnabled, "Undo isn't dimmed in a reader just opened")

        try noteOnTheAbstract()
        // the editor shows the passage with the highlight it joins
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'switch on layer-specific'")).firstMatch.exists,
                      "the new note's passage doesn't take in the highlight there")
        app.navigationBars["New Note"].buttons["Cancel"].tap()
        Thread.sleep(forTimeInterval: 1.5)

        XCTAssertEqual(quoteList(), before, "Cancel changed the highlights")
        XCTAssertFalse(undoButton.isEnabled, "after Cancel there is something to undo: “\(undoButton.label)”")
    }

    func testSavingANoteIsOneUndo() throws {
        try openReader()
        let before = quoteList()
        try noteOnTheAbstract()
        let field = noteField
        XCTAssertTrue(field.waitForExistence(timeout: 5), "no note field")
        field.tap()
        field.typeText(" Drafted in a test.")
        app.navigationBars["New Note"].buttons["Save"].tap()
        Thread.sleep(forTimeInterval: 1.5)

        let after = quoteList()
        XCTAssertNotEqual(after, before, "Save didn't save the note")
        XCTAssertTrue(after.contains { $0.contains("Drafted in a test.") }, "the note isn't listed: \(after)")
        XCTAssertTrue(undoButton.isEnabled, "nothing to undo after Save")
        undoButton.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(quoteList(), before, "one Undo didn't put the highlights back as they were")
        XCTAssertFalse(undoButton.isEnabled, "the note took more than one Undo")
    }

    func testEditingANoteIsUndone() throws {
        try openReader()
        let before = quoteList()
        openHighlights()
        app.buttons["annotation-edit"].firstMatch.tap()
        let field = noteField
        XCTAssertTrue(field.waitForExistence(timeout: 5), "no note field")
        field.tap()
        field.typeText(" Changed in a test.")
        app.buttons["Save"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertTrue(quoteList().contains { $0.contains("Changed in a test.") }, "the edited note wasn't saved")
        XCTAssertTrue(undoButton.isEnabled, "editing a note left nothing to undo")
        undoButton.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(quoteList(), before, "Undo didn't give the note back as it was")
    }

    /// A selection from the end of the PDF's first page to the start of its second (made by the app:
    /// `-pdfSelectAcrossPages`), highlighted from the bar: drawn on both pages, and again after the
    /// reader shows the reading view and then the PDF anew. Before, its quote was looked for on one
    /// page at a time, so it was saved and never drawn.
    func testShortSelectionOverAPageBreakIsDrawnOnBothPages() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "iPad")
        XCUIDevice.shared.orientation = .landscapeLeft
        launch(["-openPaper", "fx:reading", "-pdfMode", "-pdfSelectAcrossPages", "-pdfMarksProbe"])
        let probe = app.descendants(matching: .any)["pdf.marksProbe"].firstMatch
        XCTAssertTrue(probe.waitForExistence(timeout: 30), "no marks probe: the PDF didn't open")
        let green = app.buttons["Highlight Green"].firstMatch
        XCTAssertTrue(green.waitForExistence(timeout: 10), "no highlight bar for the selection over the page break")
        let before = drawn(probe)
        green.tap()
        Thread.sleep(forTimeInterval: 1.5)
        let added = drawn(probe).filter { before[$0.key] == nil }
        XCTAssertEqual(added.count, 1, "the highlight isn't drawn: \(probe.label)")
        XCTAssertEqual(added.first?.value, [0, 1], "the highlight isn't drawn on both pages: \(probe.label)")

        // the PDF made again: the highlight placed from what was saved
        app.buttons["Reading"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
        Thread.sleep(forTimeInterval: 2)
        app.buttons["PDF"].firstMatch.tap()
        XCTAssertTrue(probe.waitForExistence(timeout: 20), "the PDF didn't open again")
        let shown = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label CONTAINS %@", added.first?.key ?? "?"), object: probe)
        XCTAssertEqual(XCTWaiter().wait(for: [shown], timeout: 10), .completed, "not drawn after the PDF opened again: \(probe.label)")
        XCTAssertEqual(drawn(probe)[added.first?.key ?? ""], [0, 1], "not on both pages after the PDF opened again: \(probe.label)")
        // listed, and not as not found in the PDF: every highlight listed is either drawn or marked not found
        // (the fixture's own were made in the reading view, in text this PDF doesn't have)
        let (rows, lost) = listedAndNotFound()
        XCTAssertEqual(lost + drawn(probe).count, rows, "\(lost) of \(rows) listed as not found in the PDF, \(drawn(probe).count) drawn: \(probe.label)")
    }

    /// The highlights Highlights & Notes lists, and how many of them as not found in the PDF.
    func listedAndNotFound() -> (Int, Int) {
        openHighlights()
        let sheetTitle = app.navigationBars["Highlights & Notes"].firstMatch
        if sheetTitle.exists { sheetTitle.swipeUp() }
        Thread.sleep(forTimeInterval: 0.8)
        let rows = app.buttons.matching(identifier: "annotation-edit").count
        let lost = app.staticTexts.matching(NSPredicate(format: "label == 'Not found in the PDF'")).count
        app.buttons["Done"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 1)
        return (rows, lost)
    }

    // MARK: -

    func launch(_ extra: [String]) {
        let fixture = Bundle(for: NoteDraftTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", "NO", "-readerFontScale", "1",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US"] + extra
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
    }

    func openReader() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "the Pencil in the reading view is iPad only")
        // portrait: the reader has the whole width, and the abstract is on screen as the paper opens
        XCUIDevice.shared.orientation = .portrait
        launch(["-openPaper", "fx:reading", "-pencilAnyInput"])
        try XCTSkipIf(app.windows.firstMatch.frame.width < 1000, "needs a full-width iPad (an iPad mini is narrower)")
        XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"),
                                             object: app.descendants(matching: .any)["reader.opening"].firstMatch)
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 25), .completed, "the reading view's page didn't draw itself")
        Thread.sleep(forTimeInterval: 4)
    }

    /// A long press (the Pencil's) on the abstract: the note editor on a new note there.
    func noteOnTheAbstract() throws {
        let para = app.webViews.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Cells in the developing cortex")).firstMatch
        XCTAssertTrue(para.waitForExistence(timeout: 10), "the abstract isn't in the reading view")
        let f = para.frame
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: f.minX + 40, dy: f.minY + 10)).press(forDuration: 0.9)
        let editor = app.navigationBars["New Note"].firstMatch
        if !editor.waitForExistence(timeout: 6) {
            let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot()); a.name = "no editor"; a.lifetime = .keepAlways; add(a)
            XCTFail("a long press on the abstract didn't open the note editor"); throw XCTSkip("no editor")
        }
        Thread.sleep(forTimeInterval: 1)
    }

    var undoButton: XCUIElement { app.navigationBars.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch }

    var noteField: XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "(elementType == %d OR elementType == %d)",
                                                             XCUIElement.ElementType.textField.rawValue,
                                                             XCUIElement.ElementType.textView.rawValue)).firstMatch
    }

    func openHighlights() {
        app.buttons["reader.more"].firstMatch.tap()
        let item = app.buttons["Highlights & Notes"].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 5), "no Highlights & Notes in the ⋯ menu")
        item.tap()
        _ = app.navigationBars["Highlights & Notes"].firstMatch.waitForExistence(timeout: 5)
        Thread.sleep(forTimeInterval: 1)
    }

    /// Everything Highlights & Notes lists (quotes, notes), in order (its sheet opened, read, closed).
    func quoteList() -> [String] {
        openHighlights()
        let sheetTitle = app.navigationBars["Highlights & Notes"].firstMatch
        if sheetTitle.exists { sheetTitle.swipeUp() }   // the whole list: the sheet opens at half height
        Thread.sleep(forTimeInterval: 0.8)
        let list = app.collectionViews.containing(.button, identifier: "annotation-edit").firstMatch
        let labels = list.descendants(matching: .any).allElementsBoundByIndex.map(\.label)
            .filter { $0.count > 8 && !$0.contains("scroll bar") }
        app.buttons["Done"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 1)
        return labels
    }

    /// The probe's "marks:<id>=0,1;<id>=2": each highlight drawn, and its pages.
    func drawn(_ probe: XCUIElement) -> [String: [Int]] {
        var out: [String: [Int]] = [:]
        for e in probe.label.dropFirst("marks:".count).split(separator: ";") {
            let kv = e.split(separator: "=")
            guard kv.count == 2 else { continue }
            out[String(kv[0])] = kv[1].split(separator: ",").compactMap { Int($0) }
        }
        return out
    }
}
