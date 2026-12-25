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

    /// A finger, without the Pencil stand-in. Hold long enough for one turn and leave
    /// the finger there well into the next rest before lifting it.
    func testSelectionRestsAtEdge() throws {
        let f = try openParagraph(opening: "Cells in the developing cortex", paged: true, pencil: false)
        let page = app.webViews.firstMatch
        let label = page.staticTexts.matching(NSPredicate(format: "label MATCHES %@", "[0-9]+(–[0-9]+)? of [0-9]+")).firstMatch
        XCTAssertTrue(label.waitForExistence(timeout: 5))
        let before = label.label
        let first = try XCTUnwrap(Int(before.prefix(while: { $0.isNumber })))
        let next = first + (before.contains("–") ? 2 : 1)
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let word = origin.withOffset(CGVector(dx: f.minX + 10, dy: f.minY + 10))
        let edge = origin.withOffset(CGVector(dx: page.frame.maxX - 10, dy: f.minY + 50))
        word.press(forDuration: 1, thenDragTo: edge, withVelocity: .slow, thenHoldForDuration: 1.8)
        XCTAssertTrue(app.staticTexts["Tap where the highlight should end"].firstMatch.waitForExistence(timeout: 4))
        // (the turn can still be sliding when the finger lifts, later on a busy machine: let it settle)
        let shown = { Int(label.label.prefix(while: { $0.isNumber })) }
        for _ in 0..<10 where shown() != next { Thread.sleep(forTimeInterval: 0.5) }
        XCTAssertEqual(shown(), next, "the page didn't turn once (from \(before) to \(label.label))")
    }

    /// In pages, a Pencil stroke rested at the screen's right edge turns the page and carries on:
    /// lifted there, the words it covered on the page before are one highlight.
    func testPencilRestsAtEdge() throws {
        let f = try openParagraph(opening: "Cells in the developing cortex", paged: true, pencil: true)
        let page = app.webViews.firstMatch
        let label = page.staticTexts.matching(NSPredicate(format: "label MATCHES %@", "[0-9]+(–[0-9]+)? of [0-9]+")).firstMatch
        XCTAssertTrue(label.waitForExistence(timeout: 5))
        let before = label.label, had = quotes()
        let first = try XCTUnwrap(Int(before.prefix(while: { $0.isNumber })))
        let next = first + (before.contains("–") ? 2 : 1)
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let y = f.minY + min(10, f.height / 2)
        let word = origin.withOffset(CGVector(dx: f.minX + 4, dy: y))
        let edge = origin.withOffset(CGVector(dx: page.frame.maxX - 8, dy: y))
        word.press(forDuration: 0.05, thenDragTo: edge, withVelocity: .slow, thenHoldForDuration: 2.2)
        let shown = { Int(label.label.prefix(while: { $0.isNumber })) }
        for _ in 0..<10 where shown() != next { Thread.sleep(forTimeInterval: 0.5) }
        XCTAssertEqual(shown(), next, "the page didn't turn once (from \(before) to \(label.label))")
        Thread.sleep(forTimeInterval: 1.5)
        let added = quotes().subtracting(had)
        XCTAssertEqual(added.count, 1, "the stroke rested at the edge didn't save one highlight: \(added)")
        XCTAssertTrue((added.first ?? "").hasPrefix("Cells in"), "it highlighted “\(added.first ?? "")” instead")
    }

    /// In pages, strokes over several paragraphs: both columns, two pages on, each stroke along a
    /// paragraph's first line. A user saw the Pencil highlight the wrong lines in pages only.
    /// Each highlight must start with the paragraph's first words.
    func testStrokesAcrossPages() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "the Pencil in the reading view is iPad only")
        XCUIDevice.shared.orientation = .portrait
        let fixture = Bundle(for: PencilReadingTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", "YES", "-readerFontScale", "1",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US",
                               "-openPaper", "fx:reading", "-pencilAnyInput"]
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        try XCTSkipIf(app.windows.firstMatch.frame.width < 1000, "needs a full-width iPad (an iPad mini is narrower)")
        XCTAssertTrue(app.buttons["Figures"].firstMatch.waitForExistence(timeout: 40), "the reading view didn't open")
        Thread.sleep(forTimeInterval: 5)
        let page = app.webViews.firstMatch.frame
        let origin = app.coordinate(withNormalizedOffset: .zero)
        var report: [String] = [], wrong: [String] = []
        for turn in 0..<3 {
            origin.withOffset(CGVector(dx: page.maxX - 30, dy: page.midY)).tap()
            Thread.sleep(forTimeInterval: 2)
            let screen = page.insetBy(dx: 10, dy: 70)
            let paras = app.webViews.firstMatch.staticTexts.allElementsBoundByIndex
                // whole paragraphs (a text that starts with a capital: one that starts after a link starts
                // mid-line, and its frame's corner isn't its first word)
                .filter { $0.label.count > 80 && screen.contains(CGPoint(x: $0.frame.minX + 4, y: $0.frame.minY + 4))
                          && $0.frame.width > 200 && ($0.label.first?.isUppercase ?? false) }
            // one in each column (left and right half), the lowest on the page in each
            // body text only: not a figure's card (its caption, or its thin label)
            let body = paras.filter { $0.frame.height >= 20 && !$0.label.hasPrefix("Figure") && !$0.label.hasPrefix("Timing") }
            var picked: [XCUIElement] = []
            for half in [page.minX..<page.midX, page.midX..<page.maxX] {
                let inHalf = body.filter { half.contains($0.frame.minX) }
                if let p = inHalf.max(by: { $0.frame.minY < $1.frame.minY }) { picked.append(p) }
                if let p = inHalf.min(by: { $0.frame.minY < $1.frame.minY }), !picked.contains(p) { picked.append(p) }
            }
            for p in picked {
                let f = p.frame, label = p.label
                let before = quoteList()
                let y = f.minY + min(10, f.height / 2)
                origin.withOffset(CGVector(dx: f.minX + 4, dy: y))
                    .press(forDuration: 0.05, thenDragTo: origin.withOffset(CGVector(dx: f.minX + min(110, f.width - 4), dy: y)))
                Thread.sleep(forTimeInterval: 2)
                // (the fixture repeats a paragraph, so the same quote can be saved twice: counted, not set apart)
                var after = quoteList()
                for b in before { if let i = after.firstIndex(of: b) { after.remove(at: i) } }
                let q = after.first ?? "(nothing)"
                let first = String(label.prefix(6))
                let line = "page+\(turn + 1) \(f): expected “\(label.prefix(40))…” got “\(q.prefix(60))”"
                report.append(line)
                if !q.hasPrefix(first) { wrong.append(line); shot("wrong \(turn) \(first)") }
            }
        }
        let r = XCTAttachment(string: report.joined(separator: "\n")); r.name = "strokes"; r.lifetime = .keepAlways; add(r)
        print("STROKES\n" + report.joined(separator: "\n"))
        XCTAssertTrue(wrong.isEmpty, "wrong highlights:\n" + wrong.joined(separator: "\n"))
        XCTAssertGreaterThan(report.count, 3, "too few paragraphs stroked")
    }

    /// A double-tap on the Pencil set to "Switch between current tool and eraser": a stroke then rubs out
    /// the highlight it crosses, Undo gives it back, and another double-tap brings the highlighter back.
    /// (The simulator has no Pencil: a Darwin notification stands in for the double-tap, and
    /// `-pencilTapAction` for the setting.)
    func testDoubleTapEraser() throws {
        let f = try openParagraph(opening: "Cells in the developing cortex", paged: false, pencil: true,
                                  extra: ["-pencilTapAction", "switchEraser"])
        let before = quotes()
        let y = f.minY + min(10, f.height / 2)
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let a = origin.withOffset(CGVector(dx: f.minX + 4, dy: y)), b = origin.withOffset(CGVector(dx: f.minX + min(110, f.width - 4), dy: y))
        a.press(forDuration: 0.05, thenDragTo: b)
        Thread.sleep(forTimeInterval: 2)
        let added = quotes().subtracting(before)
        XCTAssertEqual(added.count, 1, "the stroke didn't highlight: \(added)")

        pencilDoubleTap("Cells in the developing cortex")   // the eraser
        Thread.sleep(forTimeInterval: 1)
        a.press(forDuration: 0.05, thenDragTo: b)
        Thread.sleep(forTimeInterval: 2)
        XCTAssertEqual(quotes().subtracting(before), [], "the eraser's stroke didn't rub the highlight out")

        let undo = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Undo Highlight")).firstMatch
        XCTAssertTrue(undo.waitForExistence(timeout: 3), "no Undo for the erased highlight")
        undo.tap()
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(quotes().subtracting(before), added, "Undo didn't bring the erased highlight back")

        // the highlighter again: a stroke along another line highlights
        pencilDoubleTap("Cells in the developing cortex")
        Thread.sleep(forTimeInterval: 1)
        let y2 = y + 24
        origin.withOffset(CGVector(dx: f.minX + 4, dy: y2)).press(forDuration: 0.05, thenDragTo: origin.withOffset(CGVector(dx: f.minX + min(110, f.width - 4), dy: y2)))
        Thread.sleep(forTimeInterval: 2)
        XCTAssertEqual(quotes().subtracting(before).count, 2, "the highlighter didn't come back")
    }

    /// A double-tap set to "Show color palette": the palette at the Pencil, its Add Note opening the note
    /// editor with the note field ready for handwriting; and a long press does the same.
    func testPaletteAndNoteForHandwriting() throws {
        let f = try openParagraph(opening: "Cells in the developing cortex", paged: false, pencil: true,
                                  extra: ["-pencilTapAction", "showColorPalette"])
        let origin = app.coordinate(withNormalizedOffset: .zero)
        let p = origin.withOffset(CGVector(dx: f.midX, dy: f.minY + min(10, f.height / 2)))
        pencilDoubleTap("Cells in the developing cortex")
        // (an edit menu's items: buttons or menu items, depending on the system)
        let item = { (name: String) in self.app.descendants(matching: .any).matching(identifier: name).firstMatch }
        let addNote = item("Add Note")
        shot("palette")
        XCTAssertTrue(addNote.waitForExistence(timeout: 6), "no palette:\n\(app.debugDescription.prefix(4000))")
        XCTAssertTrue(item("Eraser").exists, "no Eraser in the palette")
        item("Green").tap()
        Thread.sleep(forTimeInterval: 0.5)

        p.press(forDuration: 0.8)
        try assertNoteReadyForHandwriting("long press")
    }

    /// The stand-in for a double-tap on the Pencil (the simulator has none): a Darwin notification the
    /// app's debug build takes for one (PencilReader.testTapped). Hovering is unknown there, so the
    /// palette shows at the Pencil's last point, or the page's middle.
    private func pencilDoubleTap(_ opening: String) {
        CFNotificationCenterPostNotification(CFNotificationCenterGetDarwinNotifyCenter(),
                                             CFNotificationName("com.lunta.test.pencilTap" as CFString), nil, nil, true)
        Thread.sleep(forTimeInterval: 1)
    }

    private func assertNoteReadyForHandwriting(_ how: String) throws {
        // (a new note is a draft until Save: "New Note")
        let nav = app.navigationBars.matching(NSPredicate(format: "identifier IN %@", ["New Note", "Highlight"])).firstMatch
        XCTAssertTrue(nav.waitForExistence(timeout: 5), "\(how): the note editor didn't open")
        Thread.sleep(forTimeInterval: 1.5)
        let field = app.descendants(matching: .any).matching(NSPredicate(format: "placeholderValue == %@", "Add a note")).firstMatch
        XCTAssertTrue(field.exists, "\(how): no note field")
        let focused = (field.value(forKey: "hasKeyboardFocus") as? Bool) ?? false
        shot("note editor (\(how))")
        XCTAssertTrue(focused, "\(how): the note field isn't ready for handwriting")
        app.buttons["Cancel"].firstMatch.tap()
    }

    // MARK: -

    private enum TestError: Error { case offscreen }

    private func openParagraph(opening: String, find: String? = nil, paged: Bool, pencil: Bool, extra: [String] = []) throws -> CGRect {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "the Pencil in the reading view is iPad only")
        // portrait: the reader has the whole width, and the abstract is on screen as the paper opens
        XCUIDevice.shared.orientation = .portrait
        let fixture = Bundle(for: PencilReadingTests.self).url(forResource: "Fixture", withExtension: nil)!.path
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture, "-libraryStorage", "device", "-noNotificationPrompt",
                               "-highlightMode", "NO", "-readerPaged", paged ? "YES" : "NO", "-readerFontScale", "1",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US",
                               "-openPaper", "fx:reading"]
        if pencil { app.launchArguments.append("-pencilAnyInput") }
        app.launchArguments += extra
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
            shot("not on screen"); XCTFail("“\(opening)…” isn't on screen: \(f)"); throw TestError.offscreen
        }
        return f
    }

    func stroke(opening: String, expect: String, find: String? = nil, paged: Bool = false) throws {
        let f = try openParagraph(opening: opening, find: find, paged: paged, pencil: true)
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

    func quoteList() -> [String] {
        app.buttons["reader.more"].firstMatch.tap()
        let item = app.buttons["Highlights & Notes"].firstMatch
        guard item.waitForExistence(timeout: 5) else { XCTFail("no Highlights & Notes"); return [] }
        item.tap()
        _ = app.navigationBars["Highlights & Notes"].firstMatch.waitForExistence(timeout: 5)
        Thread.sleep(forTimeInterval: 1)
        let list = app.collectionViews.containing(.button, identifier: "annotation-edit").firstMatch
        let labels = list.descendants(matching: .any).allElementsBoundByIndex.map(\.label)
            .filter { $0.count > 8 && !$0.contains("scroll bar") }
        app.buttons["Done"].firstMatch.tap()
        Thread.sleep(forTimeInterval: 1)
        return labels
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
