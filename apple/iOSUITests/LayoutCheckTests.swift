import XCTest
import UIKit

/// Screenshots of every main screen with the layout checks of LayoutChecker, on the fixture library
/// (iOS/UITestFixture.swift), offline. Run by scripts/ui-check.sh, which picks the simulator, its
/// appearance and the text size, and passes (as TEST_RUNNER_ variables):
///   LUNTA_UI_CONFIG  the configuration's name ("se-light-default"): screenshots are named "<config>__<screen>"
///   LUNTA_UI_TEXT    default | xxxl | axl (the Dynamic Type size)
///   LUNTA_UI_ONLY    optional: only the screens whose names contain this
/// Each screen is attached to the result bundle as a screenshot and its findings as JSON.
final class LayoutCheckTests: XCTestCase {
    var app: XCUIApplication!
    let env = ProcessInfo.processInfo.environment
    var config: String { env["LUNTA_UI_CONFIG"] ?? "local" }
    var phone: Bool { UIDevice.current.userInterfaceIdiom == .phone }

    var contentSize: UIContentSizeCategory {
        switch env["LUNTA_UI_TEXT"] ?? "default" {
        case "xxxl": return .extraExtraExtraLarge
        case "axl": return .accessibilityExtraLarge
        default: return .large
        }
    }

    override func setUp() {
        continueAfterFailure = true
        XCUIDevice.shared.orientation = .portrait
    }

    override func tearDown() {
        app?.terminate()
        XCUIDevice.shared.orientation = .portrait
    }

    // MARK: - launching

    var fixture: String {
        Bundle(for: LayoutCheckTests.self).url(forResource: "Fixture", withExtension: nil)!.path
    }

    /// The last launch's own arguments (to open the app again the same way).
    var lastExtra: [String] = []

    func launch(_ extra: [String] = [], waitFor text: String? = "Training Compute-Optimal Large Language Models") {
        lastExtra = extra
        app = XCUIApplication()
        app.launchArguments = ["-uiTestFixture", fixture,
                               "-libraryStorage", "device", "-appAppearance", "system",
                               "-readerPaged", "NO", "-readerTheme", "automatic", "-readerFontScale", "1",
                               "-highlightMode", "NO", "-readerSummaries", "YES", "-noNotificationPrompt",
                               "-AppleLanguages", "(en)", "-AppleLocale", "en_US",
                               "-UIPreferredContentSizeCategoryName", contentSize.rawValue] + extra
        // the core's HTTP client (ureq) through a closed port: nothing goes online
        for k in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
            app.launchEnvironment[k] = "http://127.0.0.1:9"
        }
        app.launch()
        if let text { _ = app.staticTexts[text].firstMatch.waitForExistence(timeout: 20) }
    }

    func wants(_ screen: String) -> Bool {
        guard let only = env["LUNTA_UI_ONLY"], !only.isEmpty else { return true }
        return only.split(separator: ",").contains { screen.contains($0) }
    }

    /// Screenshot, attached with the checks' findings; overflow fails the test.
    func shot(_ screen: String, settle: Double = 1.2) {
        Thread.sleep(forTimeInterval: settle)
        let name = "\(config)__\(screen)"
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
        let findings = LayoutChecker.check(app, screen: screen, phone: phone, contentSize: contentSize)
        let enc = JSONEncoder(); enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        let j = XCTAttachment(data: (try? enc.encode(findings)) ?? Data("[]".utf8), uniformTypeIdentifier: "public.json")
        j.name = name + ".findings"
        j.lifetime = .keepAlways
        add(j)
        for f in findings where f.severity == "failure" {
            XCTFail("[\(config) \(screen)] \(f.kind): \(f.element) \(f.detail)")
        }
    }

    // MARK: - helpers

    @discardableResult
    func tap(_ e: XCUIElement, timeout: Double = 6) -> Bool {
        guard e.waitForExistence(timeout: timeout) else { return false }
        if !e.isHittable { Thread.sleep(forTimeInterval: 0.5) }
        e.tap()
        return true
    }

    func button(_ label: String) -> XCUIElement { app.buttons[label].firstMatch }

    /// The reader's ⋯ menu (by its identifier: the published-version banner has a More too), then
    /// one of its items, scrolling the menu to it: at the largest text sizes the menu is taller than
    /// the screen and its lower items aren't there (not even in the accessibility tree) until scrolled to.
    @discardableResult
    func readerMenu(_ item: String) -> Bool {
        let more = element("reader.more")
        let target = button(item)
        let items = ["Show PDF", "Show Reading View", "Ask about this Paper", "Contents", "References", "Viewer Options…",
                     "Listen", "Go to Page…", "Highlights & Notes", "Folders & Tags…", "Edit Details…", "Share…",
                     "Outline from Highlights…", "Paper Info"]
        let menu = app.collectionViews.containing(NSPredicate(format: "label IN %@", items)).firstMatch
        // (iPad in portrait: the first tap may only close the paper list lying over the reader)
        for _ in 0..<2 where !menu.exists {
            guard tap(more.waitForExistence(timeout: 6) ? more : button("More")) else { return false }
            _ = menu.waitForExistence(timeout: 3)
        }
        guard menu.exists else { return false }
        for _ in 0..<6 where !(target.exists && target.isHittable) {
            // an item not there yet is further down
            let up = !target.exists || target.frame.minY > menu.frame.midY
            up ? menu.swipeUp() : menu.swipeDown()
            Thread.sleep(forTimeInterval: 0.5)
        }
        return tap(target, timeout: 2)
    }

    func dismissSheet() {
        for l in ["Done", "Close", "Cancel"] where button(l).exists { button(l).tap(); return }
        app.swipeDown(velocity: .fast)
    }

    func scroll(_ times: Int = 1) {
        for _ in 0..<times { app.swipeUp(velocity: .slow) }
    }

    /// Scrolls the column at `x` (0–1 of the window's width): the iPad's sidebar is on the left.
    func scroll(atX x: CGFloat) {
        let from = app.coordinate(withNormalizedOffset: CGVector(dx: x, dy: 0.75))
        from.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: x, dy: 0.3)))
    }

    /// Waits for the reading view, laid out (and in pages) once it has listed its figures. Queries
    /// wait until the app has settled: at the largest text sizes the first layout of the reader kept
    /// the app busy long enough for an early query to time out ("Timed out while evaluating UI query").
    /// If it isn't there, the app is opened once more with the same arguments.
    func waitForReader() {
        for attempt in 0..<2 {
            Thread.sleep(forTimeInterval: 3)
            if button("Figures").waitForExistence(timeout: 30) { break }
            if attempt == 0 { app.terminate(); launch(lastExtra, waitFor: nil) }
        }
        // the page has drawn itself: "Opening…" (PageOpeningView) is gone, and no empty page was left
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: element("reader.opening"))
        if XCTWaiter().wait(for: [gone], timeout: 25) != .completed {
            XCTFail("[\(config)] the reading view's page didn't draw itself: \"Opening…\" stayed")
        }
        Thread.sleep(forTimeInterval: 2)   // the summary card, figures' images
    }

    /// Back to the top of the reading view, where its bars show again.
    func readerTop() {
        for _ in 0..<4 { app.webViews.firstMatch.swipeDown(velocity: .fast) }
        Thread.sleep(forTimeInterval: 0.8)
    }

    // MARK: - the library

    func test01Library() {
        launch()
        if wants("library-list") {
            shot("library-list")
            scroll(2); shot("library-list-scrolled")
        }
        if phone {
            // back to the places (All Papers, folders, tags, Library Storage…)
            app.navigationBars.buttons.element(boundBy: 0).tap()
            if wants("library-home") {
                shot("library-home")
                scroll(2); shot("library-home-scrolled")
            }
        }
    }

    func test02LibraryIPadColumns() throws {
        try XCTSkipIf(phone, "iPad only")
        launch(["-allColumns"])
        shot("library-columns")
        XCUIDevice.shared.orientation = .landscapeLeft
        shot("library-columns-landscape", settle: 2)
    }

    func test03Search() {
        guard wants("search") else { return }
        launch()
        let field = app.searchFields.firstMatch
        if !field.waitForExistence(timeout: 3) { app.swipeDown() }
        guard tap(field) else { XCTFail("no search field"); return }
        field.typeText("segmentation")
        shot("search", settle: 2)
        // without the keyboard: the results' snippets
        app.keyboards.buttons["search"].firstMatch.tapIfThere()
        shot("search-results", settle: 1.5)
    }

    func test04AddPaper() {
        guard wants("add") else { return }
        launch()
        guard tap(button("Add")) else { XCTFail("no Add button"); return }
        shot("add-menu")
        if tap(button("Add Paper by DOI or Link…")) { shot("add-paper") }
    }

    func test05LibraryHomeSheets() throws {
        try XCTSkipUnless(wants("storage") || wants("clean-up"))
        launch(phone ? [] : ["-allColumns"])
        if phone { app.navigationBars.buttons.element(boundBy: 0).tap() }
        // iPad in portrait: the places are in the sidebar, which lies over the list when shown
        func showSidebar() {
            let all = app.staticTexts["All Papers"].firstMatch
            guard !phone, !(all.exists && all.isHittable) else { return }
            if tap(button("Show Sidebar"), timeout: 3) { Thread.sleep(forTimeInterval: 1) }
        }
        showSidebar()
        if wants("storage") {
            let storage = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Library Storage'")).firstMatch
            for _ in 0..<14 where !(storage.exists && storage.isHittable) { phone ? scroll() : scroll(atX: 0.12) }
            if tap(storage) {
                shot("library-storage")
                scroll(); shot("library-storage-2")
                // "Using Lunta on more devices?": the device question again, then the move it suggests
                let devices = element("storage.devices")
                for _ in 0..<4 where !(devices.exists && devices.isHittable) { scroll() }
                if tap(devices) {
                    shot("storage-devices")
                    if tap(element("device.android")), tap(button("Continue")) {
                        shot("storage-devices-plan")
                        scroll(); shot("storage-devices-plan-2")
                    } else { XCTFail("[\(config)] no device chips in Library Storage's helper") }
                    dismissSheet()
                    Thread.sleep(forTimeInterval: 1)
                } else { XCTFail("[\(config)] no Choose Devices… in Library Storage") }
                dismissSheet()
            } else { XCTFail("no Library Storage button") }
            Thread.sleep(forTimeInterval: 1)
            showSidebar()
        }
        if wants("clean-up") {
            let clean = button("Clean Up Library…")
            for _ in 0..<14 where !(clean.exists && clean.isHittable) { phone ? scroll() : scroll(atX: 0.12) }
            if tap(clean) {
                shot("clean-up", settle: 3)
                scroll(); shot("clean-up-2")
                dismissSheet()
            } else { XCTFail("no Clean Up Library button") }
        }
    }

    // MARK: - paper info

    /// The fixture's stress papers: long journal names and titles, 60 authors, none, many tags, CJK, RTL.
    static let infoPapers: [(key: String, text: String)] = [
        ("neurips", "Training Compute-Optimal Large Language Models"),
        ("pnas", "A randomised, double-blind"),
        ("longwords", "Pneumonoultramicroscopicsilicovolcanoconiosis"),
        ("sixty", "A consortium-scale atlas of human brain cell types"),
        ("anonymous", "Untitled working notes on segmentation"),
        ("tags", "A paper with many tags"),
        ("abstracturl", "Data and code for the cortex atlas"),
        ("cjk", "单细胞空间转录组学"),
        ("rtl", "خرائط الخلايا"),
        ("retracted", "A retracted study of everything"),
    ]

    func test06PaperInfo() {
        for (key, text) in Self.infoPapers where wants("info-\(key)") {
            // iPhone: the info page; iPad: a paper without files shows its info in the reader's column
            launch(phone ? ["-openInfo", "fx:\(key)"] : ["-openPaper", "fx:\(key)", "-fullScreen"], waitFor: nil)
            _ = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", text)).firstMatch.waitForExistence(timeout: 15)
            shot("info-\(key)")
            if ["neurips", "tags", "sixty", "abstracturl"].contains(key) { scroll(); shot("info-\(key)-2") }
            app.terminate()
        }
    }

    func test07CiteSheet() {
        guard wants("share") else { return }
        launch(phone ? ["-openInfo", "fx:neurips"] : ["-openPaper", "fx:neurips", "-fullScreen"], waitFor: nil)
        Thread.sleep(forTimeInterval: 2)
        guard tap(button("Share")) else { XCTFail("no Share button"); return }
        shot("share-sheet", settle: 2.5)
        scroll(); shot("share-sheet-2")
    }

    // MARK: - the reader

    func test08ReaderScroll() {
        guard ["reader-scroll", "citation-card", "figures", "figure-viewer", "highlights", "export-comments", "reader-contents", "reader-info"].contains(where: wants) else { return }
        launch(["-openPaper", "fx:reading"], waitFor: nil)
        waitForReader()
        if wants("reader-scroll") {
            _ = app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Made on device'")).firstMatch.waitForExistence(timeout: 6)
            shot("reader-scroll")   // the published-version banner and the summary card on top
            scroll(2); shot("reader-scroll-2")
            scroll(3); shot("reader-scroll-3")
        }
        readerTop()
        if wants("figure") {
            if tap(button("Figures")) {
                shot("figures", settle: 2)
                let first = app.images.matching(NSPredicate(format: "label CONTAINS 'Figure'")).firstMatch
                if first.exists, first.isHittable { first.tap(); shot("figure-viewer", settle: 2) }
                dismissSheet()
            } else { XCTFail("no Figures button") }
        }
        if wants("highlights") {
            if readerMenu("Highlights & Notes") {
                shot("highlights", settle: 2)
                dismissSheet()
            } else { XCTFail("no Highlights & Notes") }
        }
        // Export Comments… (from Highlights & Notes): the options, the preview and the share buttons
        if wants("export-comments") {
            if readerMenu("Highlights & Notes") {
                let export = app.buttons["export-comments"].firstMatch
                // at the largest text sizes the button is below the highlights: scroll the list to it
                // (an iPad's sheet at AXL takes more than six slow swipes, each note's row taller with its
                // edit button)
                // (swiped on the list itself: the iPad's half-height sheet has its title bar at the
                // screen's middle, where app.swipeUp() lands, and the list never moved)
                let list = app.collectionViews.containing(.button, identifier: "annotation-edit").firstMatch
                for _ in 0..<14 where !(export.exists && export.isHittable) {
                    if list.exists { list.swipeUp() } else { app.swipeUp() }
                    _ = export.waitForExistence(timeout: 1)
                }
                if tap(export) {
                    _ = app.descendants(matching: .any)["comments-preview"].firstMatch.waitForExistence(timeout: 8)
                    shot("export-comments", settle: 2)
                    dismissSheet()
                } else { XCTFail("no Export Comments…") }
                dismissSheet()
            } else { XCTFail("no Highlights & Notes") }
        }
        if wants("reader-contents") {
            if readerMenu("Contents") { shot("reader-contents"); dismissSheet() }
        }
        if wants("reader-info") {
            if readerMenu("Paper Info") { shot("reader-info"); dismissSheet() }
        }
        // last: tapping the page to close the card also hides the bars
        if wants("citation") {
            let cite = app.webViews.links["1"].firstMatch
            if !cite.exists { app.swipeDown(velocity: .fast); app.swipeDown(velocity: .fast) }
            if tap(cite, timeout: 4) {
                shot("citation-card", settle: 2)
            } else { XCTFail("no citation link") }
        }
    }

    func test09ReaderPages() {
        guard ["reader-page", "reader-landscape"].contains(where: wants) else { return }
        launch(["-openPaper", "fx:reading", "-readerPaged", "YES"], waitFor: nil)
        waitForReader()
        if wants("reader-page") {
            shot("reader-page")
            app.swipeLeft(); shot("reader-page-2", settle: 1.5)
            app.swipeLeft(); shot("reader-page-3", settle: 1.5)
        }
        if wants("reader-landscape") {
            XCUIDevice.shared.orientation = .landscapeLeft
            shot("reader-landscape-page", settle: 3)
            app.terminate()
            launch(["-openPaper", "fx:reading"], waitFor: nil)
            waitForReader()
            shot("reader-landscape-scroll", settle: 2)
            scroll(2); shot("reader-landscape-scroll-2")
        }
    }

    /// iPad in landscape, read full screen: the figure panel beside the text follows the reading (the
    /// fixture mentions Figure 1, then Figure 2, further down), pins its figure, and opens it.
    func test09bReaderFigurePanel() {
        guard !phone, ["reader-figure-panel"].contains(where: wants) else { return }
        XCUIDevice.shared.orientation = .landscapeLeft
        launch(["-openPaper", "fx:reading", "-fullScreen", "-readerFigurePanel", "YES"], waitFor: nil)
        waitForReader()
        let panel = element("reader.figurePanel"), label = element("figurePanel.label")
        if !panel.waitForExistence(timeout: 3) { tap(button("Read Full Screen")) }
        guard panel.waitForExistence(timeout: 10), label.waitForExistence(timeout: 10) else {
            XCTFail("[\(config)] no figure panel beside the text (iPad, landscape, full screen)"); return
        }
        shot("reader-figure-panel", settle: 2)
        // scrolling the text (left of the panel) down to Figure 2's paragraph
        var seen = [label.label]
        for _ in 0..<12 where !label.label.contains("Figure 2") {
            scroll(atX: 0.3)
            Thread.sleep(forTimeInterval: 1.2)   // (sent once scrolling pauses)
            if seen.last != label.label { seen.append(label.label) }
        }
        print("[\(config)] figure panel showed: \(seen)")
        XCTAssertTrue(seen.contains { $0.contains("Figure 1") }, "[\(config)] the panel never showed Figure 1: \(seen)")
        XCTAssertTrue(label.label.contains("Figure 2"), "[\(config)] the panel didn't follow the text to Figure 2: \(seen)")
        shot("reader-figure-panel-2")
        // pinned: it stays while the text goes back to Figure 1
        if tap(element("figurePanel.pin")) {
            XCTAssertTrue(button("Unpin Figure").waitForExistence(timeout: 4), "[\(config)] the figure wasn't pinned")
            for _ in 0..<3 { app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.3))
                .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.75))) }
            Thread.sleep(forTimeInterval: 1.5)
            XCTAssertTrue(label.label.contains("Figure 2"), "[\(config)] the pinned figure changed: \(label.label)")
            shot("reader-figure-panel-pinned")
            tap(button("Unpin Figure"))
            Thread.sleep(forTimeInterval: 1.5)
            print("[\(config)] figure panel after unpinning: \(label.label)")
        } else { XCTFail("[\(config)] no pin button") }
        // the panel's image opens the figure viewer
        if tap(element("figurePanel.image")) {
            XCTAssertTrue(button("Close").waitForExistence(timeout: 5), "[\(config)] the figure viewer didn't open")
            shot("reader-figure-panel-viewer", settle: 1.5)
        } else { XCTFail("[\(config)] no figure image in the panel") }
    }

    // MARK: - New for You

    func test10ForYou() {
        guard wants("foryou") else { return }
        launch(["-openForYou"], waitFor: "Your papers")
        shot("foryou")
        // the digest cites the papers by their numbers in the list below (fixture: ↗ links, one of them
        // to the second paper), and a preprint server is named as it calls itself
        // (a row is one button, its label the row's texts; rows load as they scroll in)
        func labels() -> [String] { (app.staticTexts.allElementsBoundByIndex + app.buttons.allElementsBoundByIndex).map(\.label) }
        var texts = labels()
        let digest = texts.first { $0.hasPrefix("Segmentation dominates today") } ?? ""
        XCTAssertTrue(digest.contains("in organoids (1), a human study") && digest.contains("boundary analysis (2, 3, 4) rounds"), "[\(config)] digest: \(digest)")
        XCTAssertFalse(digest.contains("↗") || digest.contains("( "), "[\(config)] digest: \(digest)")
        scroll(2); shot("foryou-2")
        texts += labels()
        XCTAssertTrue(texts.contains { t in ["1. SpaCut", "2. Layer-specific", "3. Pneumono", "4. Benchmarking"].contains { t.hasPrefix($0) } }, "[\(config)] the day's papers are numbered")
        XCTAssertFalse(texts.contains { $0.contains("Cold Spring Harbor") }, "[\(config)] bioRxiv's host in a byline")
        scroll(2); shot("foryou-3")
        scroll(3); shot("foryou-4")
        app.terminate()
        launch(["-openForYou", "-uiTestForYouProblem",
                "Couldn’t reach OpenAlex: api.openalex.org answered HTTP 429 (Too Many Requests) after 3 tries. Add your own OpenAlex API key in New for You’s settings, or try again later."],
               waitFor: "Your papers")
        shot("foryou-problem")
        XCTAssertFalse(app.staticTexts["Couldn’t reach OpenAlex"].exists, "[\(config)] no alarm above papers")
        app.terminate()
        // OpenAlex's daily allowance used up, papers found: a grey line under the header, no Retry
        launch(["-openForYou", "-uiTestForYouAllowance"], waitFor: "Your papers")
        shot("foryou-allowance")
        let line = labels().first { $0.hasPrefix("Some papers may be missing today: OpenAlex’s daily limit was reached.") }
        XCTAssertNotNil(line, "[\(config)] the allowance's grey line")
        XCTAssertFalse(app.buttons["Retry"].exists, "[\(config)] no Retry before the allowance renews")
        XCTAssertFalse(app.staticTexts["Some sources couldn’t be reached"].exists, "[\(config)] no orange box above papers")
        app.terminate()
        // and with nothing to show: a calm word on when Lunta looks again
        launch(["-openForYou", "-uiTestVariant", "empty", "-uiTestForYouAllowance"], waitFor: "OpenAlex’s daily limit was reached")
        shot("foryou-allowance-empty", settle: 1)
        XCTAssertFalse(app.buttons["Retry"].exists, "[\(config)] no Retry before the allowance renews")
        app.terminate()
        launch(["-openForYou", "-uiTestVariant", "empty"], waitFor: nil)
        shot("foryou-empty", settle: 2.5)
    }

    func test11EmptyLibrary() {
        guard wants("empty") else { return }
        launch(["-uiTestVariant", "empty"], waitFor: nil)
        shot("library-empty", settle: 2.5)
    }

    /// The Home Screen widget's sizes, drawn in the app (iOS/WidgetPreviewScreen.swift): a widget
    /// runs on the real Home Screen, where a UI test can't reach it.
    func test11bPaperWidget() {
        guard wants("widget") else { return }
        launch(["-widgetPreview"], waitFor: nil)
        shot("widget", settle: 2.5)
        scroll(2); shot("widget-2")
        scroll(3); shot("widget-3")
    }

    func test12Onboarding() {
        guard wants("onboarding") else { return }
        launch(["-uiTestOnboarding"], waitFor: nil)
        // which devices? (this one on and fixed)
        shot("onboarding", settle: 2)
        XCTAssertTrue(element("device.iphone").exists, "[\(config)] no device chips")
        // with Android: Google Drive on every device
        guard tap(element("device.android")), tap(button("Continue")) else { XCTFail("[\(config)] no Continue"); return }
        shot("onboarding-drive")
        scroll(); shot("onboarding-drive-2")
        // back, Apple only: iCloud Drive
        app.swipeDown(velocity: .slow)
        guard tap(button("Back to devices")), tap(element("device.android")), tap(element("device.mac")), tap(button("Continue")) else {
            XCTFail("[\(config)] couldn't go back to the devices"); return
        }
        shot("onboarding-icloud")
        // chosen: the library opens, and says what to do on the Mac
        guard tap(element("plan.go")) else { XCTFail("[\(config)] no Use iCloud Drive"); return }
        _ = app.staticTexts["On your other devices"].firstMatch.waitForExistence(timeout: 20)
        shot("onboarding-other-devices", settle: 2)
    }

    // MARK: - adding on a slow connection

    func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }

    /// What the stubbed add (`-uiTestSlowAdd`, UITestFixture.installSlowAdd) took to show the paper,
    /// in the test's log and the result bundle.
    func note(_ what: String, _ seconds: TimeInterval) {
        let line = String(format: "[%@] %@: %.2f s", config, what, seconds)
        print(line)
        let a = XCTAttachment(string: line)
        a.name = "\(config)__timing-\(what)"
        a.lifetime = .keepAlways
        add(a)
    }

    /// Add Paper by DOI on a slow connection (details 4 s, PDF 2 s later, reading view 5 s after
    /// that): the paper is in the list at once, its page says what is being done and fills in, its
    /// PDF can be read as soon as it's in, and the reading view is then offered, not forced.
    func test13AddPaperSlowly() {
        guard wants("adding") else { return }
        launch(["-uiTestSlowAdd"])
        guard tap(button("Add")), tap(button("Add Paper by DOI or Link…")) else { XCTFail("[\(config)] no Add Paper"); return }
        let field = app.alerts.textFields.firstMatch
        guard field.waitForExistence(timeout: 4) else { XCTFail("[\(config)] no DOI field"); return }
        field.typeText("10.5555/ui-test.slow")
        let t0 = Date()
        app.alerts.buttons["Add"].firstMatch.tap()
        // in the list (iPad: open beside it) under its DOI, before anything is looked up
        let placeholder = app.staticTexts["10.5555/ui-test.slow"].firstMatch
        // (its DOI as its title: shown before the details, which take 4 s, came; the time includes the
        // UI test's own queries, slow on a simulator: the app's log has its own, "Lunta: add …")
        XCTAssertTrue(placeholder.waitForExistence(timeout: 3.5), "[\(config)] the paper isn't shown at once")
        note("add-to-shown", Date().timeIntervalSince(t0))
        if phone { placeholder.tap() }
        XCTAssertTrue(element("adding.progress").waitForExistence(timeout: 2), "[\(config)] its page says nothing of what is being done")
        note("add-to-page", Date().timeIntervalSince(t0))
        shot("adding-details", settle: 0.3)
        // the details fill in where it is
        XCTAssertTrue(app.staticTexts["A slowly added paper about spatial transcriptomics"].firstMatch.waitForExistence(timeout: 10), "[\(config)] the details didn't fill in")
        note("add-to-details", Date().timeIntervalSince(t0))
        // its PDF: Read (iPhone's info page), or shown in the reader (iPad)
        if phone {
            XCTAssertTrue(tap(button("Read"), timeout: 8), "[\(config)] no Read once the PDF is in")
        }
        note("add-to-pdf", Date().timeIntervalSince(t0))
        // the reading view made while the PDF is read: offered, not switched to
        let ready = element("reader.readingViewReady")
        XCTAssertTrue(ready.waitForExistence(timeout: 12), "[\(config)] the reading view wasn't offered")
        note("add-to-reading-view", Date().timeIntervalSince(t0))
        XCTAssertFalse(app.webViews.firstMatch.exists, "[\(config)] switched to the reading view without asking")
        shot("adding-ready", settle: 0.5)
        if tap(button("Switch")) {
            XCTAssertTrue(app.webViews.firstMatch.waitForExistence(timeout: 10), "[\(config)] Switch didn't open the reading view")
        }
    }

    /// New for You's Add on a slow connection: Read at once, and the paper opens at once with what
    /// the feed knew, saying what is being done.
    func test14ForYouAddSlowly() {
        guard wants("adding") else { return }
        launch(["-openForYou", "-uiTestSlowAdd"], waitFor: "Your papers")
        // a row's Add (not the toolbar's Add menu)
        let add = app.collectionViews.buttons.matching(NSPredicate(format: "label == 'Add'")).firstMatch
        for _ in 0..<6 where !(add.exists && add.isHittable) { scroll() }
        guard add.exists else { XCTFail("[\(config)] no Add in New for You"); return }
        let t0 = Date()
        add.tap()
        let read = app.buttons.matching(NSPredicate(format: "label == 'Read'")).firstMatch
        XCTAssertTrue(read.waitForExistence(timeout: 3), "[\(config)] no Read at once after Add")
        note("foryou-add-to-read", Date().timeIntervalSince(t0))
        read.tap()
        // (the reader at once; a row's page with Read Paper only if that's what opened: waiting 2 s for
        // Read Paper first left the add finished, the PDF in, before the reader was looked at)
        let progress = element("adding.progress")
        if !progress.waitForExistence(timeout: 2), button("Read Paper").exists { button("Read Paper").tap() }
        XCTAssertTrue(progress.waitForExistence(timeout: 2), "[\(config)] the opened paper says nothing of what is being done")
        note("foryou-add-to-open", Date().timeIntervalSince(t0))
        shot("foryou-adding", settle: 0.3)
        XCTAssertTrue(element("reader.readingViewReady").waitForExistence(timeout: 16), "[\(config)] the PDF wasn't shown, or the reading view not offered")
        note("foryou-add-to-reading-view", Date().timeIntervalSince(t0))
    }

    /// Add to Lunta on citation cards in the reader, on a slow connection (each reference's DOI
    /// looked up in 1 s, its details 4 s after that): the card says "Added" before the details are
    /// in, the card is closed and another reference added meanwhile, the reader is left, and both
    /// papers fill in in the library.
    func test15CitationAddSlowly() {
        guard wants("cite-add") else { return }
        // iPad: landscape, the library beside the reader (in portrait an iPad mini's list lies over
        // the paper when it opens at launch), so both the citations and the library are in view
        if !phone { XCUIDevice.shared.orientation = .landscapeLeft }
        launch(["-openPaper", "fx:reading", "-uiTestSlowAdd"], waitFor: nil)
        waitForReader()
        let web = app.webViews.firstMatch
        let added = web.descendants(matching: .any).matching(NSPredicate(format: "label == 'Added to your library'")).firstMatch
        var t0 = Date()
        for (n, number) in ["1", "2"].enumerated() {
            let cite = web.links[number].firstMatch
            if !cite.exists { app.swipeDown(velocity: .fast); app.swipeDown(velocity: .fast) }
            guard tap(cite, timeout: 4) else { XCTFail("[\(config)] no citation \(number)"); return }
            guard tap(web.links["Add to Lunta"].firstMatch, timeout: 4) else { XCTFail("[\(config)] no Add to Lunta on citation \(number)'s card"); return }
            if n == 0 { t0 = Date() }
            // (its DOI in 1 s; the details 4 s later)
            XCTAssertTrue(added.waitForExistence(timeout: 3.5), "[\(config)] the card waited for the whole add")
            note("cite-add-\(number)-to-added", Date().timeIntervalSince(t0))
            if n == 0 { shot("cite-added", settle: 0.2) }
            // closed: tapping the page above the citation (the card is below it)
            cite.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 120, dy: -50)).tap()
            Thread.sleep(forTimeInterval: 0.5)
        }
        // out of the reader while the details are still being looked up
        if phone {
            readerTop()
            let back = app.navigationBars.buttons.firstMatch
            if !back.exists { web.tap() }
            guard tap(back, timeout: 4) else { XCTFail("[\(config)] no way back from the reader"); return }
        }
        // iPad: the list beside the reader is scrolled to the open paper and the new ones are at its
        // top, so it is swiped toward the top while waiting (on the list itself: the app's normalized
        // coordinates stay in portrait in landscape)
        // (the papers' column: the collection view that isn't the sidebar, bound by index so that it
        // stays found whichever rows are in view)
        let list = phone ? app.collectionViews.firstMatch
            : app.collectionViews.allElementsBoundByIndex.first { !$0.staticTexts["Starred"].exists } ?? app.collectionViews.firstMatch
        let filled = app.staticTexts.matching(NSPredicate(format: "label == 'A slowly added paper about spatial transcriptomics'"))
        // (5 s each as stubbed; a busy simulator takes several times that: the time is noted below)
        let deadline = Date().addingTimeInterval(60)
        while filled.count < 2 && Date() < deadline {
            if !phone && list.exists { list.swipeDown(velocity: .fast) } else { Thread.sleep(forTimeInterval: 1) }
        }
        XCTAssertGreaterThanOrEqual(filled.count, 2, "[\(config)] the two papers added from the cards didn't both fill in")
        note("cite-add-to-details", Date().timeIntervalSince(t0))
        shot("cite-added-library", settle: 0.5)
    }

    // MARK: - new in 1.4.4

    /// iPad: what 1.4.4 added, where the fixture library reaches it offline (screens "new144-…").
    /// The fixture has old highlights (Review), two highlights linked as findings, an AI agent's
    /// changes, an abbreviation defined in brackets, a table and APA-style statistics. What isn't
    /// found is logged and the test goes on.
    func test30NewIn144() throws {
        try XCTSkipIf(phone, "iPad only")
        guard wants("new144") else { return }
        func missing(_ what: String) { print("[\(config)] new144: not found: \(what)") }
        func label(_ prefix: String) -> XCUIElement {
            app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
        }
        func showSidebar() {
            let all = app.staticTexts["All Papers"].firstMatch
            guard !(all.exists && all.isHittable) else { return }
            if tap(button("Show Sidebar"), timeout: 3) { Thread.sleep(forTimeInterval: 1) }
        }
        /// A place or button in the sidebar, scrolled to.
        @discardableResult
        func sidebar(_ e: XCUIElement) -> Bool {
            showSidebar()
            for _ in 0..<12 where !(e.exists && e.isHittable) { scroll(atX: 0.12) }
            return tap(e, timeout: 2)
        }
        /// A paper's row: long-pressed for its menu.
        func rowMenu(_ title: String) -> Bool {
            let row = app.staticTexts[title].firstMatch
            guard row.waitForExistence(timeout: 6) else { return false }
            row.press(forDuration: 1.2)
            return button("Folders & Tags…").waitForExistence(timeout: 4)
        }

        // the library: a paper's menu (Keep Away from AI), Delete Paper… into Recently Deleted
        launch(["-allColumns"])
        if rowMenu("Squidpy: a scalable framework for spatial omics analysis") {
            shot("new144-paper-menu")
            if !tap(button("Keep Away from AI"), timeout: 2) { missing("Keep Away from AI in a paper's menu"); dismissSheet() }
            Thread.sleep(forTimeInterval: 1)
            shot("new144-away-from-ai")
        } else { missing("a paper's menu") }
        if rowMenu("Attention is all you need") {
            if tap(button("Delete Paper…"), timeout: 2) {
                shot("new144-delete-confirm")
                if !tap(button("Delete Paper"), timeout: 3) { missing("Delete Paper in the confirmation") }
            } else { missing("Delete Paper… in a paper's menu") }
        }
        Thread.sleep(forTimeInterval: 1)
        if sidebar(app.staticTexts["Recently Deleted"].firstMatch) {
            shot("new144-recently-deleted", settle: 2)
        } else { missing("Recently Deleted in the sidebar") }
        // Review: older highlights to read again
        if sidebar(app.staticTexts["Review"].firstMatch) {
            shot("new144-review", settle: 2)
        } else { missing("Review in the sidebar") }
        // what an agent changed, with Undo
        if sidebar(button("Agent Changes…")) {
            shot("new144-agent-changes", settle: 2)
            dismissSheet()
            Thread.sleep(forTimeInterval: 1)
        } else { missing("Agent Changes…") }
        // the weekly retraction check's own setting
        if sidebar(button("Retraction Checks…")) {
            shot("new144-retraction-checks", settle: 2)
            dismissSheet()
        } else { missing("Retraction Checks…") }
        app.terminate()

        // a paper without a PDF: Read It Through Your Library…, Citations & Similar Papers
        launch(["-openPaper", "fx:pnas", "-fullScreen"], waitFor: nil)
        _ = label("A randomised, double-blind").waitForExistence(timeout: 15)
        let access = button("Read It Through Your Library…")
        for _ in 0..<4 where !(access.exists && access.isHittable) { scroll() }
        shot("new144-info-no-pdf")
        if tap(access, timeout: 2) {
            shot("new144-library-access")
            dismissSheet()
        } else { missing("Read It Through Your Library…") }
        let cited = button("Cited By")
        for _ in 0..<4 where !(cited.exists && cited.isHittable) { scroll() }
        if cited.exists { shot("new144-info-connected") } else { missing("the Citations & Similar Papers card") }
        app.terminate()

        // the reading view
        launch(["-openPaper", "fx:reading", "-fullScreen"], waitFor: nil)
        waitForReader()
        let web = app.webViews.firstMatch
        // an abbreviation: what it stands for (a table cell has one alone: tapped there)
        let abbr = web.staticTexts["MERFISH"].firstMatch
        for _ in 0..<8 where !(abbr.exists && abbr.isHittable) { scroll() }
        if tap(abbr, timeout: 2) {
            shot("new144-abbreviation", settle: 1.5)
            web.staticTexts["Age"].firstMatch.tapIfThere()   // closes it
        } else { missing("MERFISH in the reading view") }
        // Copy Table: a table's cell tapped
        let cell = web.staticTexts["E16.5"].firstMatch
        for _ in 0..<4 where !(cell.exists && cell.isHittable) { scroll() }
        if tap(cell, timeout: 2) {
            // (the first tap may only close the abbreviation's card)
            let copy = web.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'Copy'")).firstMatch
            if !copy.waitForExistence(timeout: 2) { cell.tap() }
            if !copy.waitForExistence(timeout: 2) { _ = tap(web.staticTexts["Platform"].firstMatch, timeout: 1) }
            if !copy.waitForExistence(timeout: 2) { missing("Copy Table above the table") }
            shot("new144-copy-table", settle: 1)
        } else { missing("a table cell") }
        readerTop()
        // the abbreviations the paper defines, all of them
        if readerMenu("Abbreviations") {
            shot("new144-abbreviations", settle: 1.5)
            _ = tap(web.buttons["Done"].firstMatch, timeout: 2)
        } else { missing("Abbreviations in the reader's menu") }
        // the p-values recomputed
        if readerMenu("Check Statistics") {
            _ = element("statcheck-row-0").waitForExistence(timeout: 6)
            shot("new144-check-statistics", settle: 1.5)
            if tap(element("statcheck-row-1"), timeout: 2) {
                shot("new144-check-statistics-found", settle: 2)
                _ = tap(button("Done"), timeout: 2)   // the find bar
            } else { dismissSheet() }
        } else { missing("Check Statistics in the reader's menu") }
        readerTop()
        // Cited By, References, Similar (offline: OpenAlex can't be reached)
        if readerMenu("Citations & Similar Papers…") {
            shot("new144-citations-similar", settle: 3)
            dismissSheet()
        } else { missing("Citations & Similar Papers…") }
        // Paper Info: the highlight linked as a finding to one in another paper
        if readerMenu("Paper Info") {
            let linked = app.staticTexts.matching(NSPredicate(format: "label ==[c] 'Linked Findings'")).firstMatch
            for _ in 0..<10 where !(linked.exists && linked.isHittable) { scroll() }
            if linked.exists { shot("new144-linked-findings") } else { missing("Linked Findings in Paper Info") }
            dismissSheet()
        }
        // Keep Away from AI on the paper being read
        Thread.sleep(forTimeInterval: 1)
        if readerMenu("Keep Away from AI") {
            readerTop()
            shot("new144-reader-away-from-ai", settle: 2)
        } else { missing("Keep Away from AI in the reader's menu") }
    }
}

extension XCUIElement {
    func tapIfThere() { if exists && isHittable { tap() } }
}
