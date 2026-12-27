import XCTest

/// iPad: the menu bar's commands and keys (iOS/SceneCommands.swift) go to the part of the window
/// being worked in, and papers picked for an action stay apart from the paper being read.
/// - ⌘F finds in the paper on screen; ⌥⌘F (or ⌘F with no paper on screen) searches the library.
///   With Discover showing (the reader gone, its paper still the one read), ⌘F used to do nothing.
/// - ⌘Z undoes what was done last in the part being worked in: the list's Mark as Read and Star, or
///   the reader's deleted highlight, each in its own history.
/// - Select ticks papers by touch; its bar marks them all read at once, ⌘Z unmarks them, and the
///   paper in the reader stays as it was.
/// - A paper only passed on the way down the list isn't marked read.
/// The app's DEBUG `-sceneProbe` reports the window's state: SceneCommandsTestProbe. Run alone:
///   xcodebuild test … -only-testing:LuntaiOSUITests/KeyboardCommandsTests
final class KeyboardCommandsTests: XCTestCase {
    var app: XCUIApplication!

    override func setUpWithError() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "the iPad's library")
        continueAfterFailure = false
    }

    override func tearDown() { app?.terminate(); XCUIDevice.shared.orientation = .portrait }

    /// A failure keeps a screenshot and what the probe said.
    override func record(_ issue: XCTIssue) {
        var i = issue
        if let app, app.state == .runningForeground {
            let shot = XCTAttachment(screenshot: app.screenshot()); shot.lifetime = .keepAlways
            i.add(shot)
        }
        super.record(i)
    }

    private func launch(_ extra: [String] = ["-openPaper", "fx:reading"]) {
        XCUIDevice.shared.orientation = .landscapeLeft
        let fixture = Bundle(for: KeyboardCommandsTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", "NO", "-sceneProbe",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US"] + extra
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        // (the simulator's first key can be lost to its keyboard coming on: one that does nothing here)
        Thread.sleep(forTimeInterval: 2)
        app.typeKey(XCUIKeyboardKey.escape.rawValue, modifierFlags: [])
    }

    /// The reading view is open and has drawn itself.
    private func waitForReader() {
        XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"),
                                             object: app.descendants(matching: .any)["reader.opening"].firstMatch)
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 25), .completed, "the reading view's page didn't draw itself")
        Thread.sleep(forTimeInterval: 1.5)
    }

    private var probe: XCUIElement { app.descendants(matching: .any)["scene.probe"].firstMatch }

    /// The probe's field (`part`, `sel`, `read`, `starred`, `reader=`) as it reads now.
    private func field(_ name: String) -> String {
        let parts = probe.label.components(separatedBy: ":")
        if name == "part" { return parts.count > 1 ? parts[1] : "" }
        if name == "undo" { return parts.count > 2 ? parts[2] : "" }
        // (last: a title can hold a colon)
        if name == "reader=" { return probe.label.components(separatedBy: ":reader=").last ?? "" }
        return parts.dropFirst(3).first { $0.hasPrefix(name) }.map { String($0.dropFirst(name.count)) } ?? ""
    }

    /// Waits until the probe's `name` is `value`.
    private func expect(_ name: String, _ value: String, _ why: String, timeout: TimeInterval = 6) {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end, field(name) != value { Thread.sleep(forTimeInterval: 0.3) }
        XCTAssertEqual(field(name), value, "\(why) (probe: “\(probe.label)”)")
    }

    /// (in view: the list keeps the paper being read in view, so the ones beside the fixture's reading paper)
    private func row(_ title: String) -> XCUIElement {
        app.cells.containing(.staticText, identifier: title).firstMatch
    }

    /// A long press, once more if a busy simulator took the first for a tap.
    private func openMenu(_ r: XCUIElement, _ item: XCUIElement) {
        r.press(forDuration: 2)
        if !item.waitForExistence(timeout: 3) { r.press(forDuration: 2) }
    }

    /// A tap in the sidebar (on the place shown already): the library is the part worked in.
    private func workInLibrary() {
        app.staticTexts["All Papers"].firstMatch.tap()
        expect("part", "library", "a tap in the sidebar isn't the library being worked in")
    }

    /// A key, again if the app shows no sign of having had it (the probe's numbered `cmd`): the
    /// simulator drops a key now and then under load, and then nothing in the app sees it.
    private func key(_ k: String, _ flags: XCUIElement.KeyModifierFlags) {
        let before = field("cmd")
        app.typeKey(k, modifierFlags: flags)
        let end = Date().addingTimeInterval(3)
        while Date() < end, field("cmd") == before { Thread.sleep(forTimeInterval: 0.2) }
        if field("cmd") == before {
            print("KEYS: the app didn't have \(k) (\(flags.rawValue)); again. Probe: \(probe.label)")
            app.typeKey(k, modifierFlags: flags)
        }
    }

    private func hasFocus(_ e: XCUIElement) -> Bool { (e.value(forKey: "hasKeyboardFocus") as? Bool) == true }

    // MARK: -

    func testFindGoesToThePaperOnScreenOrTheLibrary() throws {
        launch()
        waitForReader()
        XCTAssertTrue(probe.waitForExistence(timeout: 5), "no scene probe")

        // ⌘F with the paper on screen: Find in Paper
        key("f", .command)
        let find = app.textFields["Find in Paper"].firstMatch
        XCTAssertTrue(find.waitForExistence(timeout: 5), "⌘F didn't open Find in Paper (probe: “\(probe.label)”)")

        // ⌥⌘F: the library's search
        key("f", [.command, .option])
        let search = app.searchFields.firstMatch
        XCTAssertTrue(search.waitForExistence(timeout: 5), "no search field")
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: search)
        XCTAssertEqual(XCTWaiter().wait(for: [focused], timeout: 5), .completed, "⌥⌘F didn't go to the library's search")
        app.typeKey(XCUIKeyboardKey.escape.rawValue, modifierFlags: [])
        Thread.sleep(forTimeInterval: 1)

        // Discover: the reader goes (its paper is still the one read); ⌘F is Discover's search now
        let discover = app.staticTexts["Discover New Papers"].firstMatch
        XCTAssertTrue(discover.waitForExistence(timeout: 5), "no Discover in the sidebar")
        discover.tap()
        expect("reader=", "none", "the reader is still on screen with Discover showing")
        key("f", .command)
        let discoverSearch = app.searchFields.firstMatch
        XCTAssertTrue(discoverSearch.waitForExistence(timeout: 5), "no search field in Discover")
        let focused2 = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: discoverSearch)
        XCTAssertEqual(XCTWaiter().wait(for: [focused2], timeout: 5), .completed,
                       "⌘F did nothing with Discover showing (it went to a reader that isn't there)")
    }

    func testUndoGoesToThePartTheEditWasMadeIn() throws {
        launch()
        waitForReader()
        XCTAssertTrue(probe.waitForExistence(timeout: 5), "no scene probe")
        // (the paper opened counts as read once its page is touched)
        let before0 = Int(field("read")) ?? -1
        app.webViews.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        expect("read", "\(before0 + 1)", "a touch on the page didn't mark the paper being read read")
        let read = Int(field("read")) ?? -1, starred = Int(field("starred")) ?? -1
        XCTAssertGreaterThanOrEqual(read, 0, "the probe doesn't count papers read: “\(probe.label)”")

        // the library (a tap in the sidebar): the Paper menu's ⇧⌘U on the paper selected in the list
        // (the one being read, read already: Mark as Unread), then ⌘Z marks it read again
        workInLibrary()
        key("u", [.command, .shift])
        expect("read", "\(read - 1)", "⇧⌘U in the library didn't mark the paper selected unread")
        expect("undo", "Undo Mark as Unread", "⌘Z wouldn't undo Mark as Unread")
        key("z", .command)
        expect("read", "\(read)", "⌘Z didn't take back Mark as Unread")

        // the reader: a highlight deleted is the reader's to undo
        let before = highlightCount()
        XCTAssertGreaterThan(before, 0, "the fixture paper has no highlights")
        openHighlights()
        app.buttons["annotation-edit"].firstMatch.tap()
        deleteButton().tap()
        Thread.sleep(forTimeInterval: 1.5)
        expect("part", "reader", "deleting a highlight didn't make the reader the part worked in")
        XCTAssertTrue(field("undo").hasPrefix("Undo"), "nothing for ⌘Z to undo in the reader: “\(probe.label)”")
        let done = app.buttons["Done"].firstMatch
        if done.exists { done.tap(); Thread.sleep(forTimeInterval: 0.8) }

        // back in the library: ⇧⌘L unstars the paper (starred in the fixture); ⌘Z stars it again and
        // leaves the reader's deleted highlight deleted
        workInLibrary()
        key("l", [.command, .shift])
        expect("starred", "\(starred - 1)", "⇧⌘L in the library didn't unstar the paper selected")
        expect("undo", "Undo Unstar", "⌘Z wouldn't undo Unstar")
        key("z", .command)
        expect("starred", "\(starred)", "⌘Z didn't take back Unstar")
        XCTAssertEqual(highlightCount(), before - 1, "⌘Z in the library brought back the reader's highlight")

        // a tap on the page: the reader is worked in again, and ⌘Z brings the highlight back
        app.webViews.firstMatch.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
        expect("part", "reader", "a tap on the page didn't make the reader the part worked in")
        key("z", .command)
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(highlightCount(), before, "⌘Z in the reader didn't bring the highlight back")
        expect("starred", "\(starred)", "⌘Z in the reader changed the list's stars")
    }

    func testSelectPicksPapersWithoutChangingTheReader() throws {
        launch()
        waitForReader()
        XCTAssertTrue(probe.waitForExistence(timeout: 5), "no scene probe")
        let reader = field("reader=")
        XCTAssertNotEqual(reader, "none", "no paper in the reader")
        let read = Int(field("read")) ?? -1

        // Select Papers, in the list's ⋯ menu
        let more = app.buttons["library.more"].firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 5), "no ⋯ in the list's bar")
        more.tap()
        let select = app.buttons["library.select.start"].firstMatch
        XCTAssertTrue(select.waitForExistence(timeout: 5), "no Select Papers in the list's ⋯ menu")
        select.tap()
        Thread.sleep(forTimeInterval: 1)
        // two unread papers
        row("A paper with many tags").tap()
        row("Untitled working notes on segmentation").tap()
        expect("sel", "2", "two papers ticked aren't two selected")
        XCTAssertEqual(app.staticTexts["library.selectCount"].firstMatch.label, "2 Papers", "Select's bar doesn't count the papers ticked")
        expect("reader=", reader, "ticking papers changed the paper in the reader")

        app.buttons["library.select.read"].firstMatch.tap()
        expect("read", "\(read + 2)", "Select's Mark as Read didn't mark both")
        expect("undo", "Undo Mark 2 Papers as Read", "⌘Z wouldn't undo marking both")
        key("z", .command)
        expect("read", "\(read)", "⌘Z didn't unmark both")
        expect("reader=", reader, "the paper in the reader changed")

        app.buttons["library.select"].firstMatch.tap()   // Done
        Thread.sleep(forTimeInterval: 1)
        expect("sel", "1", "Done didn't go back to the paper being read selected")
    }

    /// (a paper counts as read once its page is touched)
    func testAPaperPassedOnTheWayDownTheListStaysUnread() throws {
        launch([])
        XCTAssertTrue(probe.waitForExistence(timeout: 30), "no scene probe")
        // (the fixture's unread paper with a PDF, and one with nothing to read: opened only as its details)
        let pdf = "Cell Segmentation in Spatial Transcriptomics.", bare = "Cell segmentation in spatial transcriptomics"
        XCTAssertTrue(row(pdf).waitForExistence(timeout: 20), "no list")
        // opened and left: still unread
        row(pdf).tap()
        Thread.sleep(forTimeInterval: 3)
        row(bare).tap()
        expect("reader=", "Cell segmentatio", "the second paper isn't in the reader")
        menuOffers(pdf, "Mark as Read", "the paper only passed on the way was marked read")
        // opened and touched (read): read
        // (once more if the tap only closed the menu just used: the paper must be the one in the reader)
        row(pdf).tap()
        if field("reader=") != "Cell Segmentatio" { Thread.sleep(forTimeInterval: 1.5); if field("reader=") != "Cell Segmentatio" { row(pdf).tap() } }
        expect("reader=", "Cell Segmentatio", "the first paper isn't in the reader again")
        Thread.sleep(forTimeInterval: 3)
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.6)).tap()
        expect("part", "reader", "a tap on the PDF isn't in the reader")
        Thread.sleep(forTimeInterval: 1)
        menuOffers(pdf, "Mark as Unread", "the paper touched in the reader wasn't marked read")
    }

    /// The paper's menu has `item` (then closed again).
    private func menuOffers(_ title: String, _ item: String, _ why: String) {
        openMenu(row(title), app.buttons[item].firstMatch)
        XCTAssertTrue(app.buttons[item].firstMatch.waitForExistence(timeout: 5), why)
        app.typeKey(XCUIKeyboardKey.escape.rawValue, modifierFlags: [])
        Thread.sleep(forTimeInterval: 0.8)
        if app.buttons[item].firstMatch.exists { app.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.5)).tap(); Thread.sleep(forTimeInterval: 0.8) }
    }

    // MARK: the reader's highlights (as ReaderUndoTests)

    /// (⌥⌘4, the menu bar's Highlights & Notes: the reader's ⋯ is past the window's edge here)
    private func openHighlights() {
        key("4", [.command, .option])
        XCTAssertTrue(app.navigationBars["Highlights & Notes"].firstMatch.waitForExistence(timeout: 5),
                      "⌥⌘4 didn't open Highlights & Notes (probe: “\(probe.label)”)")
        _ = app.buttons["annotation-edit"].firstMatch.waitForExistence(timeout: 5)
    }

    private func highlightCount() -> Int {
        openHighlights()
        let sheetTitle = app.navigationBars["Highlights & Notes"].firstMatch
        if sheetTitle.exists { sheetTitle.swipeUp() }
        Thread.sleep(forTimeInterval: 0.8)
        let n = app.buttons.matching(identifier: "annotation-edit").count
        let done = app.buttons["Done"].firstMatch
        if done.exists { done.tap() }
        Thread.sleep(forTimeInterval: 0.8)
        return n
    }

    private func deleteButton() -> XCUIElement {
        let delete = app.buttons["Delete Highlight"].firstMatch
        let copy = app.buttons["Copy Quote"].firstMatch
        _ = copy.waitForExistence(timeout: 5)
        for _ in 0..<4 where !(delete.exists && delete.isHittable) {
            (copy.exists ? copy : app.collectionViews.firstMatch).swipeUp()
            Thread.sleep(forTimeInterval: 0.6)
        }
        return delete
    }
}
