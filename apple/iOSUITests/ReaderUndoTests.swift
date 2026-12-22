import XCTest

/// The reader's Undo and Redo (ReaderUndo.swift): on the iPad two buttons in the bar, on the iPhone
/// "Undo …" / "Redo …" at the top of the ⋯ menu. A highlight deleted in its editor (a sheet, which
/// didn't have the reader's undo manager before) comes back with Undo and goes again with Redo.
/// Run alone: xcodebuild test … -only-testing:LuntaiOSUITests/ReaderUndoTests
final class ReaderUndoTests: XCTestCase {
    var app: XCUIApplication!
    var pad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    func testUndoAndRedoADeletedHighlight() throws {
        try openReader(extra: [])
        try deleteFirstHighlightAndCheckUndoRedo()
    }

    /// Shaking the device (or the three-finger swipe) undoes through the first responder's undo manager.
    /// There is no shake in the simulators here, so the app's `-shakeProbe` (DEBUG) reports what the
    /// first responder's undo manager has: after a highlight is deleted, a shake must find it to undo
    /// (and, after Undo, to redo).
    func testShakeReachesTheReadersUndo() throws {
        try openReader(extra: ["-shakeProbe"])
        let probe = app.descendants(matching: .any)["reader.shakeProbe"].firstMatch
        XCTAssertTrue(probe.waitForExistence(timeout: 10), "no shake probe")
        func state(_ want: String, _ why: String) {
            let ok = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label BEGINSWITH %@", want), object: probe)
            XCTAssertEqual(XCTWaiter().wait(for: [ok], timeout: 6), .completed, "\(why): a shake would reach “\(probe.label)”, not “\(want)”")
        }
        // (nothing to undo: no first responder yet, or one with an empty history)
        state("shake:none", "in a reader just opened")
        let text = app.webViews.firstMatch
        text.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45)).doubleTap()
        Thread.sleep(forTimeInterval: 1)
        text.coordinate(withNormalizedOffset: CGVector(dx: 0.45, dy: 0.6)).press(forDuration: 1.5)
        Thread.sleep(forTimeInterval: 1)
        // a highlight deleted from the editor leaves something to undo; a long press on a word then gives the
        // text the focus (WebKit's web view is the first responder: on a device, maybe its content view)
        openHighlights()
        app.buttons["annotation-edit"].firstMatch.tap()
        deleteButton().tap()
        Thread.sleep(forTimeInterval: 1.5)
        // (the first press can be taken by the closing sheet: press again until the web view has it)
        for _ in 0..<3 {
            text.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.45)).doubleTap()
            Thread.sleep(forTimeInterval: 1)
            text.coordinate(withNormalizedOffset: CGVector(dx: 0.45, dy: 0.6)).press(forDuration: 1.5)
            Thread.sleep(forTimeInterval: 1.5)
            if probe.label.contains("WebView") || probe.label.contains("WKContent") { break }
        }
        print("SHAKEPROBE after delete and long press:", probe.label)
        XCTAssertTrue(probe.label.contains("WebView") || probe.label.contains("WKContent"),
                      "the web view isn't the first responder, so this isn't testing it: “\(probe.label)”")
        state("shake:undo", "with the web view first responder, after a highlight is deleted")
        XCTAssertTrue(probe.label.hasSuffix(":reader"), "a shake reaches another undo manager than the reader's: “\(probe.label)”")
    }

    /// The editor's Delete Highlight, scrolled to: on the iPad the note's field is tall (room to write by
    /// hand), so it can start below the sheet's bottom edge.
    func deleteButton() -> XCUIElement {
        let delete = app.buttons["Delete Highlight"].firstMatch
        let copy = app.buttons["Copy Quote"].firstMatch
        _ = copy.waitForExistence(timeout: 5)
        for _ in 0..<4 where !(delete.exists && delete.isHittable) {
            (copy.exists ? copy : app.collectionViews.firstMatch).swipeUp()
            Thread.sleep(forTimeInterval: 0.6)
        }
        return delete
    }

    func openReader(extra: [String]) throws {
        if pad { XCUIDevice.shared.orientation = .landscapeLeft }
        let fixture = Bundle(for: ReaderUndoTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", "NO",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US", "-openPaper", "fx:reading"] + extra
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        let more = app.buttons["reader.more"].firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 30), "the reader didn't open")
        // the reading view is there (its Figures button) and has drawn itself (as LayoutCheckTests waits):
        // until then the ⋯ menu has no Highlights & Notes
        XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"),
                                             object: app.descendants(matching: .any)["reader.opening"].firstMatch)
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 25), .completed, "the reading view's page didn't draw itself")
        Thread.sleep(forTimeInterval: 2)
    }

    func deleteFirstHighlightAndCheckUndoRedo() throws {
        let more = app.buttons["reader.more"].firstMatch
        // nothing to undo in a reader just opened
        if pad {
            XCTAssertFalse(undoButton.isEnabled, "Undo isn't dimmed in a reader just opened")
            XCTAssertFalse(redoButton.isEnabled, "Redo isn't dimmed in a reader just opened")
        } else {
            more.tap()
            XCTAssertFalse(menuItem("Undo").waitForExistence(timeout: 2), "the ⋯ menu offers Undo in a reader just opened")
            dismissMenu()
        }

        let before = highlightCount()
        XCTAssertGreaterThan(before, 0, "the fixture paper has no highlights")

        // delete the first one in its editor
        openHighlights()
        app.buttons["annotation-edit"].firstMatch.tap()
        let delete = deleteButton()
        XCTAssertTrue(delete.exists, "no Delete Highlight in the editor")
        delete.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(highlightCount(), before - 1, "the highlight wasn't deleted")

        undo()
        XCTAssertEqual(highlightCount(), before, "Undo didn't bring the highlight back")
        redo()
        XCTAssertEqual(highlightCount(), before - 1, "Redo didn't delete it again")
    }

    // MARK: helpers

    var undoButton: XCUIElement { app.navigationBars.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Undo'")).firstMatch }
    var redoButton: XCUIElement { app.navigationBars.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Redo'")).firstMatch }

    func menuItem(_ prefix: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
    }

    func dismissMenu() {
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08)).tap()
        Thread.sleep(forTimeInterval: 0.6)
    }

    func undo() { press("Undo", pad ? undoButton : nil) }
    func redo() { press("Redo", pad ? redoButton : nil) }

    /// iPad: the bar's button; iPhone: the ⋯ menu's item ("Undo Highlight").
    func press(_ what: String, _ barButton: XCUIElement?) {
        if let b = barButton {
            XCTAssertTrue(b.waitForExistence(timeout: 5), "no \(what) button in the reader's bar")
            XCTAssertTrue(b.isEnabled, "\(what) is dimmed")
            XCTAssertTrue(b.label.count > what.count, "\(what) doesn't say what it undoes: “\(b.label)”")
            b.tap()
        } else {
            app.buttons["reader.more"].firstMatch.tap()
            let item = menuItem(what)
            XCTAssertTrue(item.waitForExistence(timeout: 3), "no \(what) in the ⋯ menu")
            XCTAssertTrue(item.label.count > what.count, "\(what) doesn't say what it undoes: “\(item.label)”")
            item.tap()
        }
        Thread.sleep(forTimeInterval: 1.5)
    }

    func openHighlights() {
        app.buttons["reader.more"].firstMatch.tap()
        let item = app.buttons["Highlights & Notes"].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 3), "no Highlights & Notes in the ⋯ menu")
        item.tap()
        _ = app.buttons["annotation-edit"].firstMatch.waitForExistence(timeout: 5)
    }

    /// The highlights listed in Highlights & Notes (its sheet opened and closed again).
    func highlightCount() -> Int {
        openHighlights()
        // the whole list: the sheet opens at half height
        let sheetTitle = app.navigationBars["Highlights & Notes"].firstMatch
        if sheetTitle.exists { sheetTitle.swipeUp() }
        Thread.sleep(forTimeInterval: 0.8)
        let n = app.buttons.matching(identifier: "annotation-edit").count
        let done = app.buttons["Done"].firstMatch
        if done.exists { done.tap() }
        Thread.sleep(forTimeInterval: 0.8)
        return n
    }
}
