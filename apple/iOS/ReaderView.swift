import SwiftUI
import Combine
import WebKit
import PDFKit
import LuntaCore

/// Full-screen reader: the continuous reading view (reflowed text) or the original PDF.
struct ReaderView: View {
    @EnvironmentObject var model: LibraryModel
    /// The reader's own undo history: highlights, notes, explanations, figure marks and Pencil
    /// strokes register here (the page and the PDF hand it to the responder chain, for ⌘Z and a
    /// shake). Its own rather than SwiftUI's environment one, which can be another object once the
    /// window is made narrow and its columns fold into one: what was done before couldn't be
    /// undone after. Each reader its own, so another paper's highlight can't be undone from this one.
    @State private var undoManager: UndoManager? = UndoManager()
    /// Undo and Redo in the bar (iPad) or the ⋯ menu (iPhone): ReaderUndo.swift
    @StateObject private var undoButtons = ReaderUndo()
    /// This paper's reader has started its undo history (not again when it comes back from a figure).
    @State private var undoStarted = false
    let paperID: String
    /// On screen now (onAppear / onDisappear): a reader that went off screen and came back at once
    /// (its window's columns folded or unfolded) isn't closed.
    @State private var shown = Shown()
    final class Shown { var on = false }
    /// This reader, among the paper's readers (`LibraryModel.readerOpened`: two windows can show a paper).
    @State private var readerID = UUID()
    @State private var mode: Mode = .reading
    /// This window's view of the paper it shows (WindowReaderView), kept by iPadOS with the window.
    @SceneStorage("reader.view") private var savedView = ""
    @State private var book: EpubBook?
    /// A book read chapter by chapter (too big for one page: ChapterReader.swift); nil for a paper.
    @State private var chapters: ChapterReader?
    @State private var bookFind: BookFind?
    @State private var pdfURL: URL?
    /// The PDF is being opened (downloaded from iCloud or Google Drive, say) after a switch to it.
    @State private var fetchingPDF = false
    @State private var loading = true
    @State private var message: String?
    /// The paper's file couldn't be downloaded (offline, say): why, with Try Again.
    @State private var downloadProblem: String?
    @State private var showContents = false
    @State private var showReferences = false
    @StateObject private var references = ReferencesModel()
    @State private var showAppearance = false
    @State private var showInfo = false
    /// Outline from Highlights of this paper (shown over the reader: the library's sheet is behind it).
    @State private var outline: OutlineRequest?
    /// Check Statistics (⋯): the reported p-values recomputed (CheckStatistics.swift).
    @State private var checkingStatistics = false
    @State private var connected = false
    @State private var mapping = false   // Citation Map… (CitationMap.swift)
    @State private var importingMarks = false
    @AppStorage("readerFontScale") private var fontScale = 1.0
    @AppStorage("readerPaged") private var paged = false
    @AppStorage("readerTheme") private var themeRaw = ReaderTheme.automatic.rawValue
    private var theme: ReaderTheme { ReaderTheme(rawValue: themeRaw) ?? .automatic }
    @AppStorage("highlightMode") private var highlightMode = false
    @AppStorage("highlightModeColor") private var highlightModeColor = HighlightColor.yellow.rawValue
    @State private var autoHighlighter = AutoHighlighter()
    @State private var figure: ReaderFigure?
    @State private var showFigures = false
    /// The figure panel beside the text (FigurePanel.swift), when the reader is wide enough.
    @AppStorage(FigurePanelSetting.key) private var figurePanel = true
    /// The reader's width (the panel needs room beside the text).
    @State private var readerWidth: CGFloat = 0
    /// iPad, a wide reader: the navigator beside the paper (its contents, or the PDF's pages), and
    /// Highlights & Notes or References beside the text (ReaderPanels.swift). Each window its own.
    @SceneStorage("reader.navigator") private var navigatorOn = false
    @SceneStorage("reader.navigatorTab") private var navigatorTab = PDFNavigatorTab.pages.rawValue
    @SceneStorage("reader.sidePanel") private var sidePanelRaw = ""
    /// The PDF's pages two by two, when the reader is wide enough.
    @SceneStorage("reader.pdfSpread") private var pdfSpread = false
    /// The system's text size (Settings › Display & Text Size): the reading view's text follows it,
    /// times the reader's own size.
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var multipleWindows
    @State private var sharing = false
    @State private var organizing = false
    @State private var editing = false
    @State private var chromeHidden = false
    /// The published-version / retraction banner's height (the pages start below it in page mode).
    @State private var bannerHeight: CGFloat = 0
    @State private var editingAnnotation: Annotation?
    /// A new note being written: saved only by the editor's Save (HighlightDraft).
    @State private var noteDraft: HighlightDraft?
    /// The note just made with the Pencil (its draft's id): its editor opens ready for handwriting.
    @State private var handwriting: String?
    /// Extend… / Highlight to… : waiting for the tap that ends the passage.
    @State private var extending: Extending?
    struct Extending: Equatable {
        /// The highlight being extended; nil: a new one from the selection (Highlight to…).
        var id: String?
        var color: HighlightColor
        /// The bars as they were (in pages they make way for the hint).
        var chromeWasHidden: Bool
    }
    @StateObject private var pdfHighlights = PDFHighlighter()
    @StateObject private var find = PaperFind()
    @State private var goToPage = 0
    @State private var pdfFinder = PDFFinder()
    @State private var showHighlights = false
    @State private var current: String?
    @State private var scrollRequest = ScrollRequest()
    @StateObject private var narrator = Narrator()
    @ObservedObject private var nowPlaying = NowPlaying.shared
    /// the Agent item comes and goes with the Styrman pairing (AgentAvailability)
    @ObservedObject private var styrman = StyrmanClient.shared
    @StateObject private var controller = ReaderController()
    @StateObject private var position = PositionKeeper()
    @StateObject private var summary = SummaryMaker()
    @AppStorage(SummaryMaker.key) private var summariesOn = true
    @Environment(\.scenePhase) private var phase
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// The window's menu bar commands (SceneCommands.swift): this reader's Find, pages, Undo….
    @Environment(\.sceneCommands) private var commands
    /// iPad library: the paper is marked read once it is touched, clicked or written on
    /// (readerMarksReadOnTouch); otherwise at once, as it opens.
    @Environment(\.readerMarksReadOnTouch) private var marksReadOnTouch
    /// What had the keys before Find, Go to Page or a sheet (SceneCommands.swift).
    @State private var keysReturn = KeysReturn()
    /// Waiting for a touch to mark the paper read (marksReadOnTouch).
    @State private var readPending = false
    @State private var listening = false
    @State private var asking = false
    /// The Agent panel: Claude or Codex on the owner's Mac, through Styrman (AgentPanel.swift)
    @State private var agentShown = false
    @StateObject private var ask: AskEngine
    /// Remake Reading View…: waiting for Remake; while it runs, what it is doing; then how it went.
    @State private var remakeRequest: RemakeRequest?
    @State private var remaking: String?
    @State private var remakeNote: String?
    /// The PDF is a scanned image (no text layer) and there is no reading view: Recognize Text is offered.
    @State private var scannedPDF = false
    /// The reading view was made while the PDF was being read (a paper just added): offered, the
    /// PDF stays where it is until Switch.
    @State private var readingViewReady = false

    init(paperID: String) {
        self.paperID = paperID
        _ask = StateObject(wrappedValue: AskEngine(scope: .paper(paperID)))
        // this paper is being read aloud (its reader was left): take the narration over
        let playing = NowPlaying.shared.narrator(for: paperID)
        _narrator = StateObject(wrappedValue: playing ?? Narrator())
        _listening = State(initialValue: playing != nil)
    }

    enum Mode: String, CaseIterable { case reading = "Reading", pdf = "PDF" }

    var body: some View {
        let paper = model.paper(paperID)
        HStack(spacing: 0) {
            // iPad, wide: the paper's contents or the PDF's pages, beside it
            if showsNavigator {
                navigator
                    .frame(width: navigatorWidth)
                    .motionTransition(.move(edge: .leading))
                Divider().ignoresSafeArea(edges: .bottom)
            }
            Group {
                if loading {
                    ProgressView(message ?? "Opening…")
                } else if mode == .reading, controller.pageGone {
                    PageGoneView(hasPDF: model.paper(paperID)?.hasPdf == true, retry: { controller.retryPage() }, showPDF: { mode = .pdf })
                } else if mode == .reading, let book {
                    HStack(spacing: 0) {
                        EpubWebViewIOS(url: chapters?.url ?? URL(fileURLWithPath: book.combined), readAccess: URL(fileURLWithPath: book.dir),
                                       fontScale: textScale, theme: theme, paged: paged, findBar: find.shown, banner: mode == .reading ? bannerHeight : 0,
                                       pageTitle: model.paper(paperID)?.meta.title ?? "", chromeShown: !chromeHidden,
                                       scrollRequest: scrollRequest, controller: controller,
                                       onPinch: { step in fontScale = ReaderTextSize.step(fontScale, by: step) },
                                       onToggleChrome: {
                                           withMotion(.easeInOut(duration: 0.22)) { chromeHidden.toggle() }
                                       },
                                       onChrome: { hide in
                                           guard hide != chromeHidden, !(hide && listening), !find.shown else { return }
                                           withMotion(.easeInOut(duration: 0.22)) { chromeHidden = hide }
                                       }) { current = $0 }
                            .readerTranslation(controller)   // Translate in the selection menu (Translate.swift)
                            // pages stay put when the bars come and go: the view always fills the screen
                            .ignoresSafeArea(edges: paged ? (bottomBar ? .top : .all) : (bottomBar ? [] : .bottom))
                            // "Opening…" until the page has drawn itself (not an empty, black page meanwhile)
                            .overlay {
                                PageOpeningView(controller: controller, background: theme.page ?? Color(uiColor: .systemBackground),
                                                hasPDF: model.paper(paperID)?.hasPdf == true, showPDF: { mode = .pdf })
                                    .ignoresSafeArea()
                            }
                            .safeAreaInset(edge: .bottom) {
                                if listening { NarrationBar(narrator: narrator) { stopListening() } }
                                else { NowPlayingBar() }   // another paper being read aloud
                            }
                            .overlay(alignment: .top) {
                                VStack(spacing: 0) {
                                    if extending != nil { ExtendHint { cancelExtend() } }
                                    ResumeNote(text: position.note).animation(.easeOut, value: position.note)
                                    ExplainingBanner(controller: controller, ask: ask)   // Explain.swift
                                }
                                .animation(.easeOut(duration: 0.2), value: extending)
                            }
                        // iPad, wide: the figure the text is about, beside it
                        if showsFigurePanel {
                            FigurePanel(controller: controller, theme: theme)
                                .frame(width: FigurePanelSetting.width(textWidth))
                                .motionTransition(.move(edge: .trailing))
                        }
                    }
                    .motionAnimation(.easeInOut(duration: 0.25), value: showsFigurePanel)
                } else if mode == .pdf, let pdfURL {
                    PDFReader(url: pdfURL, paperID: paperID, highlighter: pdfHighlights, onEdit: { a in editingAnnotation = a },
                              onNote: { d in noteDraft = d }, spread: showsSpread)
                        .ignoresSafeArea(edges: .bottom)
                        // a paper being read aloud (this one too: its player is in the reading view); not
                        // while text is selected: the highlight colours take that place (they were under it)
                        .overlay(alignment: .bottom) {
                            if !pdfHighlights.hasSelection { NowPlayingBar(style: .capsule).padding(.horizontal, 12).padding(.bottom, 12) }
                        }
                } else if mode == .pdf, fetchingPDF {
                    // (not Paper Info, as it showed while the PDF was downloaded after Show PDF)
                    ProgressView(message ?? "Opening the PDF…")
                } else if let downloadProblem {
                    ContentUnavailableView {
                        Label("Not Downloaded", systemImage: "icloud.slash")
                    } description: {
                        Text(downloadProblem)
                    } actions: {
                        Button("Try Again") { Task { await retryDownload() } }.buttonStyle(.borderedProminent).tint(.luntaTealFill)
                        Button("Paper Info") { showInfo = true }
                    }
                } else {
                    PaperInfoView(paperID: paperID, embedded: true)
                }
            }
            .frame(maxWidth: .infinity)
            // iPad, wide: Highlights & Notes or References beside the text, not over it
            if let p = shownSidePanel {
                Divider().ignoresSafeArea(edges: .bottom)
                sidePanelView(p)
                    .frame(width: sideWidth)
                    .motionTransition(.move(edge: .trailing))
            }
        }
        .motionAnimation(.easeInOut(duration: 0.25), value: showsNavigator)
        .motionAnimation(.easeInOut(duration: 0.25), value: shownSidePanel)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { readerWidth = $0 }
        .onChange(of: showsFigurePanel, initial: true) { _, on in controller.setFigurePanel(on) }
        // find in paper: over the page, so the page keeps its size (and its pages), and below the
        // banner, not over it
        .modifier(FindOverlay(find: find, theme: mode == .reading ? theme : nil))
        // retracted, corrected, or a preprint since published (Checks.swift)
        // Its own space, never over the text: the scrolled page starts below it; in page mode (the page
        // fills the screen) the pages start below it, and while the bars are hidden it keeps its room
        // unseen, so the pages don't reflow with each tap (they do once, when it is closed). Kept in
        // the view while hidden, so its × holds.
        .safeAreaInset(edge: .top, spacing: 0) {
            UpdatesBanner(paperID: paperID)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { bannerHeight = $0 }
                .opacity(chromeHidden ? 0 : 1).allowsHitTesting(!chromeHidden)
                .accessibilityHidden(chromeHidden)
                .frame(height: chromeHidden && !paged ? 0 : nil, alignment: .top).clipped()
        }
        // Remake Reading View…: asks first, shows progress, then how it went; the new view when it's made
        .modifier(RemakeProgress(paperID: paperID, request: $remakeRequest, text: remaking ?? remakeNote, busy: remaking != nil,
                                 remake: remake, made: readingViewMade))
        // a paper just added: its PDF shows as soon as it's in (its info page meanwhile), the reading view is offered
        .modifier(AddedPaperReader(paperID: paperID, offered: $readingViewReady, inPDF: mode == .pdf, bottom: 16,
                                   switchNow: reloadBook, pdfArrived: pdfArrived))
        .modifier(goToPageModifier)
        // ⌘F, ⌘G, ⇧⌘G, ⌥⌘G, the pages, ⌘Z: the menu bar's commands (SceneCommands.swift), given
        // what this reader can do while it is on screen
        .onChange(of: menuState) { if shown.on { commands?.readerShown(menuActions) } }
        .navigationBarTitleDisplayMode(.inline)
        .toolbarVisibility(chromeHidden && mode == .reading ? .hidden : .visible, for: .navigationBar)
        .statusBarHidden(chromeHidden && mode == .reading)
        .onChange(of: listening) { _, on in if on { chromeHidden = false } }
        .toolbar {
            // iPad, wide: the navigator beside the paper (its contents, the PDF's pages)
            if navigatorAvailable {
                ToolbarItem(placement: .topBarLeading) {
                    Button { toggleNavigator() } label: {
                        Label(navigatorLabel, systemImage: "sidebar.squares.leading")
                    }
                    .accessibilityIdentifier("reader.navigatorButton")
                }
            }
            // iPad: the Reading/PDF switch in the bar. iPhone: in the ⋯ menu, so the buttons fit (with the
            // switch, iOS folded them into one control and every button took two taps)
            if canSwitchView && roomyBar {
                ToolbarItem(placement: .principal) {
                    Picker("View", selection: $mode) { ForEach(Mode.allCases, id: \.self) { Text($0.rawValue) } }
                        .pickerStyle(.segmented).frame(width: 170)
                }
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                // iPad: Undo and Redo first (highlights, notes, explanations, Pencil strokes)
                if roomyBar, (mode == .reading && book != nil) || (mode == .pdf && pdfURL != nil) {
                    ReaderUndoButtons(undo: undoButtons)
                }
                // iPad: draw on the PDF's pages with Apple Pencil (PencilInk.swift)
                if mode == .pdf, pdfURL != nil, UIDevice.current.userInterfaceIdiom == .pad {
                    // the Pencil's two modes: Lunta's highlights (PDFPencil.swift; shown in both views)
                    // or Apple's drawing tools (Markup). Tap to choose; hold for the colour.
                    PDFPencilHighlightButton(ink: pdfHighlights.ink, color: $highlightModeColor)
                    PDFMarkupButton(ink: pdfHighlights.ink)
                }
                if mode == .reading, book != nil {
                    // figures up front; listening is in the … menu (the narration bar has its stop button)
                    FiguresButton(controller: controller) { showFigures = true }
                }
                // find in the paper: one tap (reading view and PDF)
                if (mode == .reading && book != nil) || (mode == .pdf && pdfURL != nil) {
                    Button { openFind() } label: { Image(systemName: "magnifyingglass") }
                        .accessibilityLabel("Find in Paper")
                }
                if mode == .reading, book != nil {
                    // highlight mode: tap to turn on/off; hold for the colour
                    Menu {
                        Toggle(isOn: $highlightMode) { Label("Highlight Mode", systemImage: "highlighter") }
                        Picker("Color", selection: $highlightModeColor) {
                            ForEach(HighlightColor.allCases) { c in
                                Label { Text(c.name) } icon: { Image(systemName: "circle.fill").foregroundStyle(c.color) }.tag(c.rawValue)
                            }
                        }
                    } label: {
                        Image(systemName: "highlighter")
                            .foregroundStyle(highlightMode ? (HighlightColor(rawValue: highlightModeColor) ?? .yellow).color : Color.accentColor)
                            .padding(4)
                            .background(highlightMode ? (HighlightColor(rawValue: highlightModeColor) ?? .yellow).color.opacity(0.22) : .clear, in: Circle())
                    } primaryAction: { highlightMode.toggle() }
                    .accessibilityLabel(highlightMode ? "Highlight mode on" : "Highlight mode off")
                    // iPad: Ask in the bar; iPhone: in the ⋯ menu (iOS fits four buttons; a fifth went into
                    // its own overflow menu, and the ⋯ menu took two taps)
                    if roomyBar {
                        Button { asking = true } label: { Image(systemName: "sparkles") }.accessibilityLabel("Ask about this Paper")
                    }
                }
                Menu {
                    // iPhone: Undo / Redo (the bar has no room for them)
                    if !roomyBar { ReaderUndoMenuItems(undo: undoButtons) }
                    // every item works with one tap (appearance and layout settings are in Viewer Options)
                    if canSwitchView && !roomyBar { ViewSwitchButton(mode: $mode) }
                    if mode == .reading, book != nil, !roomyBar {
                        Button { asking = true } label: { Label("Ask about this Paper", systemImage: "sparkles") }
                    }
                    // Claude or Codex on the Mac, with Lunta's tools (next to Ask)
                    if AgentAvailability.available {
                        Button { agentShown = true } label: { Label("Agent", systemImage: "terminal") }
                    }
                    if mode == .reading, book != nil {
                        Button { showContentsTapped() } label: {
                            Label(showsNavigator ? "Hide Contents" : "Contents", systemImage: "list.bullet")
                        }
                        Button { sidePanelTapped(.references) } label: {
                            Label(shownSidePanel == .references ? "Hide References" : "References", systemImage: "text.book.closed")
                        }
                        // the abbreviations the paper defines (Glossary.swift); tapping one in the text shows it too
                        Button { controller.webView?.evaluateJavaScript("window.luntaShowGlossary && luntaShowGlossary()") } label: {
                            Label("Abbreviations", systemImage: "character.book.closed")
                        }
                        Button { showAppearance = true } label: { Label("Viewer Options…", systemImage: "textformat.size") }
                        if figurePanelFits {
                            Button { figurePanel.toggle() } label: {
                                Label(figurePanel ? "Hide Figure Panel" : "Show Figure Panel", systemImage: "sidebar.right")
                            }
                        }
                        Button { listening ? stopListening() : startListening() } label: {
                            Label(listening ? "Stop Listening" : "Listen", systemImage: listening ? "stop.circle" : "headphones")
                        }
                        Divider()
                    }
                    if mode == .pdf, pdfURL != nil, spreadFits {
                        // iPad, wide: two pages side by side
                        Toggle(isOn: $pdfSpread) { Label("Two Pages Side by Side", systemImage: "book.pages") }
                    }
                    if canGoToPage { GoToPageButton(request: $goToPage) }
                    if (mode == .reading && book != nil) || mode == .pdf {
                        Button { sidePanelTapped(.highlights) } label: {
                            Label(shownSidePanel == .highlights ? "Hide Highlights & Notes" : "Highlights & Notes", systemImage: "highlighter")
                        }
                    }
                    Button { organizing = true } label: { Label("Folders & Tags…", systemImage: "folder") }
                    // Cited By, References, Similar from OpenAlex (ConnectedPapers.swift)
                    if let p = model.paper(paperID), canConnect(p) {
                        Button { connected = true } label: { Label("Citations & Similar Papers…", systemImage: "point.3.connected.trianglepath.dotted") }
                        // the same connections as a map, grown by exploring (CitationMap.swift)
                        Button { mapping = true } label: { Label("Citation Map…", systemImage: "point.3.filled.connected.trianglepath.dotted") }
                            .disabled(p.noLookups)
                    }
                    Button { editing = true } label: { Label("Edit Details…", systemImage: "pencil") }
                    Button { sharing = true } label: { Label("Share…", systemImage: "square.and.arrow.up") }
                    if scannedPDF {
                        // a scanned PDF: its pages read on this device, then its reading view made from them
                        Button { recognizeText() } label: { Label("Recognize Text", systemImage: "text.viewfinder") }
                            .disabled(remaking != nil)
                    }
                    if let paper, paper.hasEpub || paper.hasPdf || !paper.meta.pmcid.isEmpty || !paper.meta.doi.isEmpty || !paper.meta.arxiv.isEmpty {
                        // "Remake Reading View…" asks first (it replaces the one there is)
                        Button { askRemake() } label: { Label(RemakeReadingView.title([paperID], model: model), systemImage: "wand.and.stars") }
                            .disabled(remaking != nil)
                    }
                    Button { outline = OutlineRequest(ids: [paperID], scope: "this paper", inReader: true) } label: { Label("Outline from Highlights…", systemImage: "list.bullet.indent") }
                    if paper?.hasPdf == true {
                        // highlights and notes made in another app that are in the PDF (PDFMarks.swift)
                        Button { importingMarks = true } label: { Label("Import Highlights from PDF…", systemImage: "highlighter") }
                    }
                    if paper?.hasEpub == true {
                        Button { checkingStatistics = true } label: { Label("Check Statistics", systemImage: "function") }
                    }
                    Button { showInfo = true } label: { Label("Paper Info", systemImage: "info.circle") }
                    // a confidential paper: no agent or cloud model sees it (LibraryModel.setKeepFromAI)
                    Toggle(isOn: Binding(get: { paper?.keepFromAi == true }, set: { model.setKeepFromAI([paperID], $0, undo: undoManager) })) {
                        Label("Keep Away from AI", systemImage: "lock")
                    }
                } label: { Label("More", systemImage: "ellipsis.circle").labelStyle(.iconOnly) }
                .accessibilityIdentifier("reader.more")
            }
        }
        .environment(\.highlightUndo, undoManager)
        // Folders & Tags…, Edit Details… done in the reader are undone in it (LibraryUndo.swift)
        .environment(\.libraryUndo, undoManager)
        #if DEBUG
        .modifier(ShakeProbe(reader: undoManager))
        #endif
        // the theme's light/dark (reading view only; the PDF keeps the system's)
        // (iPhone only: on iPad the reader shares the window with the library, so only the page changes)
        .preferredColorScheme(mode == .reading && UIDevice.current.userInterfaceIdiom == .phone ? theme.scheme : nil)
        .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerDidUndoChange)) { _ in refreshHighlights() }
        .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerDidRedoChange)) { _ in refreshHighlights() }
        .sheet(item: $editingAnnotation) { a in
            AnnotationEditor(annotation: a, onExtend: mode == .reading && a.location == "epub" ? { startExtend(a.id) } : nil,
                             handwrite: handwriting == a.id) { refreshHighlights() }
                .environmentObject(model)
                // a sheet doesn't get the reader's environment: Delete Highlight is undone from the reader
                .environment(\.highlightUndo, undoManager)
        }
        .sheet(item: $noteDraft, onDismiss: { handwriting = nil }) { d in
            AnnotationEditor(annotation: d.annotation, draft: d, handwrite: handwriting == d.id.uuidString) { refreshHighlights() }
                .environmentObject(model)
                .environment(\.highlightUndo, undoManager)
        }
        .sheet(isPresented: $showHighlights) {
            NavigationStack {
                AnnotationsList(paperID: paperID, missing: mode == .reading ? controller.missingAnnotations : pdfHighlights.missing, inPDF: mode == .pdf, onShow: { a in
                    showHighlights = false
                    Task {
                        try? await Task.sleep(for: .milliseconds(350))
                        if mode == .pdf { pdfHighlights.show(a) } else { controller.showAnnotation(a.id) }
                    }
                }, onEdit: { a in showHighlights = false; editingAnnotation = a })
                .navigationTitle("Highlights & Notes").navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showHighlights = false } } }
            }
            .environmentObject(model)
            .environment(\.highlightUndo, undoManager)   // (as for the editor: a swiped Delete is undone)
            .presentationDetents([.medium, .large])
        }
        .onChange(of: paper?.annotationCount) { refreshHighlights() }
        .task(id: "\(pdfURL?.path ?? "")|\(paper?.hasEpub == true)") {
            if let pdfURL, paper?.hasEpub != true { scannedPDF = await TextRecognition.isScanned(pdfURL) } else { scannedPDF = false }
        }
        .sheet(isPresented: $connected) { ConnectedSheet(paperID: paperID).environmentObject(model) }
        .citationMap(isPresented: $mapping, paperID: paperID, inReader: true)
        .sheet(isPresented: $organizing) { OrganizeView(ids: [paperID]).environmentObject(model).environment(\.libraryUndo, undoManager) }
        .sheet(isPresented: $editing) { MetadataEditor(paperID: paperID).environmentObject(model).environment(\.libraryUndo, undoManager) }
        .sheet(isPresented: $showContents) {
            if let book {
                ContentsSheet(book: book, current: current) { a in
                    current = a
                    // a book read chapter by chapter: in another chapter, that one opens there
                    if chapters?.show(anchor: a) != true { scrollRequest = ScrollRequest(anchor: a) }
                    showContents = false
                }
            }
        }
        .modifier(ReferencesSheet.Presenter(shown: $showReferences, refs: references, controller: controller))
        .sheet(isPresented: $asking) {
            AssistantPanel(engine: ask, onPassage: { id in
                asking = false
                mode = .reading
                Task { try? await Task.sleep(for: .milliseconds(350)); controller.flash(id) }
            })
            .environmentObject(model)
            .presentationDetents([.medium, .large])
            .presentationBackgroundInteraction(.enabled(upThrough: .medium))
        }
        .sheet(isPresented: $agentShown) {
            // a paper kept away from AI isn't named to the agent (its title can itself be confidential)
            AgentPanel(paper: paper?.keepFromAi == true ? nil : AgentPaper(id: paperID, title: paper?.meta.title ?? "")) { id, highlight in
                agentShown = false
                if id == paperID {
                    // this paper: the highlight shows here
                    if let highlight { Task { try? await Task.sleep(for: .milliseconds(350)); HighlightJump.request(paper: id, annotation: highlight) } }
                } else {
                    AgentPanel.openPaper(id, highlight: highlight)
                }
            }
            .presentationDetents([.medium, .large])
            .presentationBackgroundInteraction(.enabled(upThrough: .medium))
        }
        .figureOverlay($figure, controller: controller)
        .readerFigures(controller, browsing: $showFigures)
        .sheet(isPresented: $sharing) {
            ScrollView { SharePanel(ids: [paperID]) }.environmentObject(model).presentationDetents([.medium, .large])
        }
        .sheet(isPresented: $showAppearance) {
            ReaderAppearanceSheet(fontScale: $fontScale, paged: $paged, themeRaw: $themeRaw)
                .presentationDetents([.medium, .large])
                .presentationBackgroundInteraction(.enabled(upThrough: .medium))
        }
        .sheet(isPresented: $showInfo) { NavigationStack { PaperInfoView(paperID: paperID, embedded: false) } }
        .sheet(item: $outline) { r in OutlineView(request: r).environmentObject(model) }
        .sheet(isPresented: $importingMarks) { ImportPDFMarksSheet(paperID: paperID).environmentObject(model) }
        .sheet(isPresented: $checkingStatistics) {
            NavigationStack {
                CheckStatisticsList(paperID: paperID) { text, n in
                    checkingStatistics = false
                    Task {
                        try? await Task.sleep(for: .milliseconds(350))
                        find.use(findBackend)
                        find.show(text, occurrence: n)
                    }
                }
                .navigationTitle("Check Statistics").navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { checkingStatistics = false } } }
            }
            .environmentObject(model)
            .presentationDetents([.medium, .large])
        }
        .onChange(of: highlightMode) { _, on in controller.setHighlightMode(on, color: HighlightColor(rawValue: highlightModeColor) ?? .yellow) }
        .onChange(of: highlightModeColor) { controller.setHighlightMode(highlightMode, color: HighlightColor(rawValue: highlightModeColor) ?? .yellow) }
        .onChange(of: mode) { _, m in
            saveView()
            if extending != nil { cancelExtend() }
            if m == .pdf, pdfURL == nil { Task { await loadPDF(); find.use(findBackend) } }
            find.use(findBackend)
        }
        // finding: in pages the bar takes the navigation bar's place (the pages make room for it);
        // scrolling, the bars stay
        .onChange(of: find.shown) { _, shown in withMotion { chromeHidden = shown && paged && mode == .reading } }
        .modifier(ReturnsKeys(find: find.shown, sheet: sheetShown, goTo: goToPage, keys: keysReturn))
        // the paper is touched, clicked or written on: it is being read
        .onReceive(commands?.readerTouched.eraseToAnyPublisher() ?? Empty<Void, Never>().eraseToAnyPublisher()) { touchedToRead() }
        .task { await setUp() }
        // Handoff: the Mac or another iPhone or iPad can open this paper (PaperActivity.swift)
        .advertisesReading(paperID, title: paper?.meta.title ?? "", keptFromAI: paper?.keepFromAi == true)
        .onAppear {
            shown.on = true
            OpenReader.set(paperID); model.readerOpened(paperID, reader: readerID); position.resume(); NowPlaying.shared.readerAppeared()
            undoButtons.watch(undoManager)
            if !undoStarted { undoButtons.clear(); undoStarted = true }
            commands?.readerShown(menuActions)
            if readPending { markRead() }
        }
        .showsPendingHighlight(paperID) { pdfOnly, delay in if !pdfOnly || mode == .pdf { showPendingHighlight(after: delay) } }
        .onDisappear {
            shown.on = false
            commands?.readerGone(readerID)
            saveView()
            NowPlaying.shared.readerDisappeared()
            // a figure opened over the reader: it's still there, at the same place
            guard figure == nil else { model.readerClosed(paperID, reader: readerID); return }
            // Closed, or only moved: an iPad window made narrow or wide again folds the library's
            // columns into one (or back), and the same reader goes off screen and on again at once,
            // with its markup's Undo. Closed if it hasn't come back after a moment.
            let (shown, model, paperID, readerID, position, controller, summary, undoButtons) =
                (shown, model, paperID, readerID, position, controller, summary, undoButtons)
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(600))
                guard !shown.on else { return }
                model.readerClosed(paperID, reader: readerID)
                // listening goes on: the Now Playing bar shows it in the library (NowPlaying.swift)
                position.stop(paperID, model: model, controller: controller)
                summary.stop()
                OpenReader.clear(paperID)
                // what was done in this paper can't be undone from the library or another paper
                undoButtons.clear()
            }
        }
        .onChange(of: summariesOn) { _, on in summary.setEnabled(on) }
        // Reduce Motion turned on or off: the page scrolls and turns at once, or smoothly again
        .onChange(of: reduceMotion) { controller.webView?.evaluateJavaScript(Motion.pageJS) }
        // stopped from the Now Playing bar, or another paper is read aloud now
        .onReceive(NowPlaying.shared.settled) { if listening, Narrator.active !== narrator { closePlayer() } }
        // leaving the app: save the place now (iOS may close Lunta in the background to free memory)
        .onChange(of: phase) { _, p in if p != .active { position.saveNow(paperID, model: model, controller: controller); saveView() } }
    }

    /// Extend… (a highlight, `id`) or Highlight to… (the selection): the hint shows until the tap
    /// that ends the passage (Highlights.swift, luntaExtendStart).
    private func startExtend(_ id: String?) {
        let color = id.flatMap { i in model.annotations(paperID).first { $0.id == i } }.flatMap { HighlightColor(rawValue: $0.color) } ?? .yellow
        Task {
            // (the highlight's sheet closes first)
            if id != nil { try? await Task.sleep(for: .milliseconds(350)) }
            guard await controller.startExtend(id: id, color: color) else { return }
            extendStarted(id: id, color: color)
        }
    }

    /// The page is waiting for the tap that ends the passage: the hint shows.
    private func extendStarted(id: String?, color: HighlightColor) {
        let was = extending?.chromeWasHidden ?? chromeHidden
        withMotion(.easeInOut(duration: 0.22)) {
            extending = Extending(id: id, color: color, chromeWasHidden: was)
            // pages: the hint takes the bars' place, so it covers no text
            if paged { chromeHidden = true }
        }
    }

    private func endExtend() {
        guard let e = extending else { return }
        controller.endExtend()
        withMotion(.easeInOut(duration: 0.22)) {
            extending = nil
            if paged { chromeHidden = e.chromeWasHidden }
        }
    }

    private func cancelExtend() {
        endExtend()
        refreshHighlights()   // Highlight to…: the passage coloured meanwhile goes
    }

    /// A highlight Open in Paper asked for (a summary's citation, HighlightJump): shown once the page is ready.
    private func showPendingHighlight(after delay: Duration = .milliseconds(500)) {
        guard HighlightJump.has(paperID) else { return }
        Task { @MainActor in
            try? await Task.sleep(for: delay)
            // a figure (the figure grid): in the reading view (switched to first)
            if let f = HighlightJump.takeFigure(paperID) {
                guard book != nil else { return }
                if mode != .reading { mode = .reading; try? await Task.sleep(for: .milliseconds(800)) }
                controller.showFigure(f)
                return
            }
            guard let id = HighlightJump.take(paperID), let a = model.annotations(paperID).first(where: { $0.id == id }) else { return }
            if mode == .pdf { pdfHighlights.show(a) } else { controller.showAnnotation(a.id) }
        }
    }

    private func refreshHighlights() {
        controller.showAnnotations(model.annotations(paperID))
        controller.setLibraryIDs(model.libraryIDs())   // the citation card: "In library" for those
    }

    /// A highlight or a note on a passage, from the selection menu or the Pencil.
    private func annotate(_ action: ReaderMenuAction, _ sel: PageSelection, pencil: Bool = false) async {
        switch action {
        case .highlight(let c): _ = await model.addHighlightMerging(paperID, sel, color: c, controller: controller, undo: undoManager)
        case .note:
            // a draft: saved only by the editor's Save, so Cancel leaves the page as it was
            let d = await model.draftHighlightMerging(paperID, sel, controller: controller)
            handwriting = pencil ? d.id.uuidString : nil
            noteDraft = d
        case .explain: break
        }
        controller.clearSelection()
        refreshHighlights()
    }

    /// The reader's hooks into the page, the assistant and the voice (run once the view appears).
    private func setUp() async {
        controller.onFigure = { figure = $0 }
        // the figure viewer's caption: highlights made there are this reader's (FigureViewer.swift)
        controller.model = model; controller.paperID = paperID; controller.undo = undoManager
        controller.onPageReady = {
            if extending != nil { endExtend() }   // the page was loaded again: its passage is gone
            controller.webView?.evaluateJavaScript(Motion.pageJS)   // (Reduce Motion, as it is now)
            controller.setHighlightMode(highlightMode, color: HighlightColor(rawValue: highlightModeColor) ?? .yellow)
            refreshHighlights(); position.pageReady(paperID, model: model, controller: controller)
            showPendingHighlight()
            // (a book read chapter by chapter has no summary: one chapter isn't the paper)
            if let chapters { chapters.pageReady() } else { summary.pageReady(paperID, model: model, controller: controller) }
            resumeListening()
        }
        controller.onSelectionDone = { pageSel in
            guard highlightMode, mode == .reading else { return }
            Task {
                var sel = pageSel
                if sel == nil { sel = await controller.pageSelection() }
                guard let sel else { refreshHighlights(); return }
                await autoHighlighter.apply(sel, paper: paperID, color: HighlightColor(rawValue: highlightModeColor) ?? .yellow,
                                            model: model, controller: controller, undo: undoManager)
                controller.clearSelection()
                refreshHighlights()
            }
        }
        controller.onAnnotation = { id in editingAnnotation = model.annotations(paperID).first { $0.id == id } }
        controller.onHighlightTo = { startExtend(nil) }
        // a selection dragged over the page's edge: the page turned and waits for the end word
        controller.onExtendBegan = { color in extendStarted(id: nil, color: color) }
        controller.onExtendDone = { sel in
            guard let e = extending else { return }
            endExtend()
            Task {
                if let id = e.id { _ = await model.extendHighlight(paperID, id: id, to: sel, controller: controller, undo: undoManager) }
                else { _ = await model.addHighlightMerging(paperID, sel, color: e.color, controller: controller, undo: undoManager) }
                refreshHighlights()
            }
        }
        #if DEBUG
        controller.explainTest()
        #endif
        controller.onMenu = { action in
            if case .explain = action { print("EXPLAIN menu"); controller.explainSelection(with: ask); return }
            Task {
                guard let sel = await controller.pageSelection() else { return }
                await annotate(action, sel)
            }
        }
        // the Pencil's passage, as its stroke resolved it (PencilReader.swift)
        controller.onPencil = { action, sel in Task { await annotate(action, sel, pencil: true) } }
        if PhoneVoice.shared.downloaded { Task { _ = await PhoneVoice.shared.prepare() } }
        ask.model = model
        ask.passages = { [weak controller] in await controller?.narrationItems(includeCaptions: true) ?? [] }
        ask.selection = { [weak controller] in await controller?.selectedText() }
        wireAskToPaper(ask, controller, inReadingView: mode == .reading)
        pdfFinder.highlighter = pdfHighlights
        position.onSettled = { [weak find] in find?.pageSettled() }
        await load()
        find.use(findBackend)
        if mode == .pdf { try? await Task.sleep(for: .milliseconds(500)); find.pageSettled() }
        #if DEBUG
        Task { await shotHooks() }
        await positionTest()
        await controller.figureTest()
        await findTest()
        #endif
    }

    /// The bar has room for the iPad's tools (the Reading/PDF switch, Undo and Redo, Ask); otherwise
    /// they are in the ⋯ menu. From the reader's own width on the iPad, not the window's: beside the
    /// library's columns, or in a narrow window, the reader can be much narrower than the window.
    private var roomyBar: Bool {
        UIDevice.current.userInterfaceIdiom == .pad ? readerWidth >= 620 : sizeClass == .regular
    }

    /// The figure panel can be shown: an iPad reader wide enough (read full screen in landscape), a paper
    /// with figures. Not while Highlights & Notes or References are beside the text (they take its place).
    private var figurePanelFits: Bool {
        UIDevice.current.userInterfaceIdiom == .pad && sizeClass == .regular
            && textWidth >= FigurePanelSetting.minWidth && !controller.figures.isEmpty && shownSidePanel == nil
    }
    private var showsFigurePanel: Bool { figurePanel && figurePanelFits && mode == .reading && book != nil && !controller.pageGone }

    /// The reading view's text size: the reader's own (Viewer Options, a pinch) times the system's
    /// text size, so the text grows with Larger Text as the rest of the app does.
    private var textScale: Double { ReaderTextSize.scaled(fontScale, by: typeSize) }

    // MARK: the panels beside the paper (iPad, a wide reader: ReaderPanels.swift)

    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }
    /// The paper is on screen (the reading view or the PDF), not its info or a progress view.
    private var paperShown: Bool {
        !loading && ((mode == .reading && book != nil && !controller.pageGone) || (mode == .pdf && pdfURL != nil))
    }
    private var navigatorWidth: CGFloat { ReaderPanels.navigatorWidth(readerWidth) }
    private var sideWidth: CGFloat { ReaderPanels.sideWidth(readerWidth) }
    /// The navigator has something to show: the reading view's contents, or the PDF's pages.
    private var navigatorHasContent: Bool { mode == .pdf || !(book?.toc.isEmpty ?? true) }
    /// The navigator fits beside the paper (with room for the text).
    private var navigatorFits: Bool { isPad && readerWidth >= navigatorWidth + ReaderPanels.minText }
    /// Highlights & Notes or References fit beside the text; else they are sheets over it.
    private var sidePanelFits: Bool { isPad && readerWidth >= sideWidth + ReaderPanels.minText }
    /// Both panels fit at once.
    private var bothPanelsFit: Bool { readerWidth >= navigatorWidth + sideWidth + ReaderPanels.minText }
    /// The navigator's button is in the bar.
    private var navigatorAvailable: Bool { navigatorFits && paperShown && navigatorHasContent }
    private var sidePanel: ReaderSidePanel? { ReaderSidePanel(rawValue: sidePanelRaw) }
    /// The panel beside the text now (References only in the reading view: it is that view's list).
    private var shownSidePanel: ReaderSidePanel? {
        guard let p = sidePanel, sidePanelFits, paperShown, p != .references || mode == .reading else { return nil }
        return p
    }
    /// The navigator is shown: turned on, and room for it (beside the right-hand panel too, if that
    /// is open; it comes back when that closes or there is room again).
    private var showsNavigator: Bool {
        navigatorOn && navigatorAvailable && (shownSidePanel == nil || bothPanelsFit)
    }
    /// The width the text (or the PDF) has between the panels.
    private var textWidth: CGFloat {
        readerWidth - (showsNavigator ? navigatorWidth + 1 : 0) - (shownSidePanel != nil ? sideWidth + 1 : 0)
    }
    /// Two PDF pages side by side fit (the menu offers them), and are shown when chosen.
    private var spreadFits: Bool { isPad && textWidth >= ReaderPanels.spreadWidth }
    private var showsSpread: Bool { pdfSpread && spreadFits }
    private var navigatorLabel: String {
        let what = mode == .pdf ? "Pages" : "Contents"
        return showsNavigator ? "Hide \(what)" : "Show \(what)"
    }

    private func toggleNavigator() {
        if showsNavigator { navigatorOn = false; return }
        navigatorOn = true
        // no room for both: the one asked for now is shown
        if shownSidePanel != nil, !bothPanelsFit { sidePanelRaw = "" }
    }

    /// ⋯ › Contents: the navigator, when it fits; else the sheet.
    private func showContentsTapped() {
        if navigatorFits, navigatorHasContent, paperShown { toggleNavigator() } else { showContents = true }
    }

    /// ⋯ › Highlights & Notes or References: beside the text, when it fits (again: closed); else the sheet.
    private func sidePanelTapped(_ p: ReaderSidePanel) {
        guard sidePanelFits, paperShown else {
            if p == .highlights { showHighlights = true } else { showReferences = true }
            return
        }
        sidePanelRaw = shownSidePanel == p ? "" : p.rawValue
    }

    @ViewBuilder private var navigator: some View {
        if mode == .pdf {
            PDFNavigator(highlighter: pdfHighlights, tabRaw: $navigatorTab) { navigatorOn = false }
        } else if let book {
            ContentsNavigator(book: book, current: current, go: { a in
                current = a
                // a book read chapter by chapter: in another chapter, that one opens there
                if chapters?.show(anchor: a) != true { scrollRequest = ScrollRequest(anchor: a) }
            }, close: { navigatorOn = false })
        }
    }

    @ViewBuilder private func sidePanelView(_ p: ReaderSidePanel) -> some View {
        ReaderSidePanelView(panel: p, close: { sidePanelRaw = "" }) {
            switch p {
            case .highlights:
                // (the panel stays open: the highlight is shown in the text beside it)
                AnnotationsList(paperID: paperID, missing: mode == .reading ? controller.missingAnnotations : pdfHighlights.missing,
                                inPDF: mode == .pdf, onShow: { a in
                    if mode == .pdf { pdfHighlights.show(a) } else { controller.showAnnotation(a.id) }
                }, onEdit: { a in editingAnnotation = a })
                .listStyle(.plain)
            case .references:
                if let book {
                    ReferencesList(refs: references, onShow: { r in
                        controller.webView?.evaluateJavaScript("window.luntaShowReference && luntaShowReference(\(r.index))")
                    }, onOpen: { id in ReadPaper.post(id) },
                       onOpenBeside: PaperWindow.available(multipleWindows) ? { id in PaperWindow.open(id, openWindow) } : nil)
                    // (a book read chapter by chapter: again in each chapter, once it has the reference list's chapter)
                    .task(id: "\(book.combined)#\(controller.partLoads)") { await references.load(controller, model: model) }
                }
            }
        }
    }

    private var canSwitchView: Bool { book != nil && model.paper(paperID)?.hasPdf == true }
    private var canGoToPage: Bool { (mode == .reading && book != nil) || (mode == .pdf && pdfURL != nil) }
    private var goToPageModifier: GoToPageModifier {
        GoToPageModifier(request: goToPage, pdf: mode == .pdf, webView: { [controller] in controller.webView }, pdfView: { [pdfHighlights] in pdfHighlights.view },
                         closed: { [keysReturn] in keysReturn.giveBack() })
    }
    /// What the find bar searches: the reading view or the PDF.
    private var findBackend: FindBackend? { mode == .pdf ? (pdfURL != nil ? pdfFinder : nil) : (book != nil ? (bookFind as FindBackend?) ?? controller : nil) }

    private func openFind() {
        find.use(findBackend)
        find.open()
    }

    // MARK: - The menu bar, the keys and reading

    /// What the menu bar can do in this reader (SceneCommands.swift), given again when it changes (menuState).
    private var menuActions: ReaderActions {
        ReaderActions(id: readerID, paperID: paperID, undo: undoManager,
                      canFind: !loading && findBackend != nil, findShown: find.shown, canGoToPage: !loading && canGoToPage,
                      pdf: mode == .pdf, canSwitch: !loading && canSwitchView,
                      find: { openFind() }, findNext: { find.next() }, findPrevious: { find.previous() },
                      goToPage: { goToPage += 1 }, turnPage: { turnPage($0) },
                      switchView: { mode = mode == .pdf ? .reading : .pdf },
                      highlights: { showHighlights = true }, organize: { organizing = true },
                      editDetails: { editing = true }, share: { sharing = true })
    }

    private struct MenuState: Equatable { var mode: Mode, book: Bool, pdf: Bool, find: Bool, loading: Bool, canSwitch: Bool }
    private var menuState: MenuState {
        MenuState(mode: mode, book: book != nil, pdf: pdfURL != nil, find: find.shown, loading: loading, canSwitch: canSwitchView)
    }

    /// A sheet is open over the reader (the keys go back to where they were when it closes).
    private var sheetShown: Bool {
        editingAnnotation != nil || noteDraft != nil || showHighlights || organizing || editing || showContents
            || showReferences || asking || agentShown || sharing || showAppearance || showInfo || outline != nil || showFigures || connected || mapping
            || importingMarks || checkingStatistics
    }

    /// The next page (1) or the one before (-1): Go › Next Page / Previous Page. The reading view
    /// in pages turns one; scrolled, it moves by a screen.
    private func turnPage(_ d: Int) {
        if mode == .pdf {
            guard let v = pdfHighlights.view else { return }
            if d > 0 { v.goToNextPage(nil) } else { v.goToPreviousPage(nil) }
        } else {
            controller.webView?.evaluateJavaScript("""
            (function(d){ if (window.luntaPageInfo && luntaPageInfo()) { luntaTurn(d); }
              else { window.scrollBy({ top: d * window.innerHeight * 0.85, behavior: 'smooth' }); } })(\(d))
            """)
        }
    }

    /// Opening a paper marks it read. In the iPad's library (marksReadOnTouch) only once it is
    /// touched, so a paper passed on the way down the list, or only glanced at, stays unread.
    private func markRead() {
        guard let p = model.paper(paperID), !p.read else { readPending = false; return }
        guard marksReadOnTouch else { model.markOpened(p); return }
        readPending = true
    }

    /// The reader was touched: the paper is marked read a moment later, once the touch is done
    /// (marking it reloads the library, which at the touch's own moment lost the note editor a
    /// long press with the Pencil was opening).
    private func touchedToRead() {
        guard readPending else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.5))
            if readPending { markReadNow() }
        }
    }

    private func markReadNow() {
        readPending = false
        if let p = model.paper(paperID) { model.markOpened(p) }
    }

    #if DEBUG
    /// Screenshots: -pdfMode shows the PDF, -hideChrome hides the bars, -showAppearance opens Viewer Options, -readerJS <js> runs
    /// in the page after -readerJSDelay <seconds> (default 8).
    private func shotHooks() async {
        let args = ProcessInfo.processInfo.arguments
        if args.contains("-pdfMode") { mode = .pdf }
        if args.contains("-hideChrome") { try? await Task.sleep(for: .seconds(4)); chromeHidden = true }
        if args.contains("-showAppearance") { try? await Task.sleep(for: .seconds(5)); showAppearance = true }
        if let i = args.firstIndex(of: "-readerJS"), args.indices.contains(i + 1) {
            let delay = args.firstIndex(of: "-readerJSDelay").flatMap { args.indices.contains($0 + 1) ? Double(args[$0 + 1]) : nil } ?? 8
            try? await Task.sleep(for: .seconds(delay))
            let r = try? await controller.webView?.evaluateJavaScript(args[i + 1])
            print("SHOTJS", r.map { "\($0)" } ?? "nil"); fflush(stdout)
        }
    }

    /// -findTest <query> (see PaperFind.selfTest); -findPDF searches the PDF instead.
    private func findTest() async {
        let args = ProcessInfo.processInfo.arguments
        guard args.contains("-findTest") else { return }
        if args.contains("-findPDF") {
            mode = .pdf
            for _ in 0..<40 where pdfFinder.highlighter?.view?.document == nil { try? await Task.sleep(for: .milliseconds(250)) }
            find.use(findBackend)
        } else {
            // the page loaded and at its place (the restore holds it for a moment after)
            for _ in 0..<80 { if await controller.readingOffset() != nil { break }; try? await Task.sleep(for: .milliseconds(250)) }
        }
        await find.selfTest(reader: {
            if mode == .pdf {
                guard let v = pdfHighlights.view, let doc = v.document else { return "no pdf" }
                let page = v.currentPage.map { doc.index(for: $0) } ?? -1
                return "pdf page=\(page + 1)/\(doc.pageCount) highlighted=\(v.highlightedSelections?.count ?? 0) \(pdfFinder.currentMatchInfo)"
            }
            let sv = controller.webView?.scrollView
            let place = await controller.readingOffset() ?? -1
            let js = (try? await controller.webView?.evaluateJavaScript("JSON.stringify(luntaFindState())")) as? String ?? "-"
            return "paged=\(paged) x=\(Int(sv?.contentOffset.x ?? -1)) y=\(Int(sv?.contentOffset.y ?? -1)) place=\(place) \(js)"
        }, annotations: {
            let n = (try? await controller.webView?.evaluateJavaScript("document.querySelectorAll('mark.m-hl').length")) as? Int ?? -1
            return "annotationMarks=\(n) saved=\(model.annotations(paperID).count)"
        })
    }
    #endif

    #if DEBUG
    /// Simulator test of the saved place: -posTrace logs the place every second for a while after
    /// opening; -posScrollY <points> (scroll) or -posPage <n> (pages) then moves there 12 s in, as a
    /// finger would, and logs what was saved. Quit and relaunch with -posTrace to see the place restored.
    private func positionTest() async {
        let args = ProcessInfo.processInfo.arguments
        guard args.contains("-posTrace") else { return }
        func arg(_ k: String) -> Int? { args.firstIndex(of: k).flatMap { args.indices.contains($0 + 1) ? Int(args[$0 + 1]) : nil } }
        let t0 = Date()
        func log(_ s: String) { print(String(format: "POS %5.1fs ", Date().timeIntervalSince(t0)) + s); fflush(stdout) }
        func trace(_ label: String) async {
            let o = await controller.readingOffset() ?? -1
            let sv = controller.webView?.scrollView
            log("\(label) offset=\(o) x=\(Int(sv?.contentOffset.x ?? -1)) y=\(Int(sv?.contentOffset.y ?? -1)) h=\(Int(sv?.contentSize.height ?? -1)) w=\(Int(sv?.contentSize.width ?? -1))")
        }
        log("open paged=\(paged)")
        for i in 0..<12 { try? await Task.sleep(for: .seconds(1)); await trace("t\(i + 1)") }
        if let y = arg("-posScrollY"), let sv = controller.webView?.scrollView {
            sv.setContentOffset(CGPoint(x: 0, y: CGFloat(y)), animated: false)
            log("moved to y=\(y)")
        } else if let n = arg("-posPage"), let v = controller.webView {
            PageMessageHandler.show(page: n, in: v, animated: false)
            log("moved to page \(n)")
        } else { return }
        for i in 0..<8 { try? await Task.sleep(for: .seconds(1)); await trace("after\(i + 1)") }
        let file = model.libraryURL.appendingPathComponent("positions/\(LibraryModel.deviceID).json")
        log("saved \(ReadingPositions.read(file)[paperID].map { "\($0.offset)" } ?? "none")")
    }
    #endif

    private func startListening() {
        Task {
            let items = await controller.narrationItems()
            guard !items.isEmpty else { return }
            // natural (neural) narration when it has been rendered, otherwise the system voice
            let title = model.paper(paperID)?.meta.title ?? ""
            // the paper's language: not English, its own system voice (the natural voice is English);
            // English too when the device has no voice for it (with a note under the player)
            let language = await controller.pageLanguage()
            narrator.setLanguage(language)
            if narrator.language != "en" {
                narrator.load(items, title: title)
            // (a book read chapter by chapter is read one chapter at a time: a narration rendered on
            // the Mac for the whole book doesn't follow its pages)
            } else if chapters == nil, await model.loadNeuralNarration(paperID, into: narrator, pageItems: items) {
                // a full natural-voice narration was rendered on the Mac
            } else {
                // natural voice made on this iPhone, paragraph by paragraph as it plays
                narrator.loadLive(items, title: title) { item in
                    await PhoneVoice.shared.clip(Narrator.spoken(item), kind: item.kind)
                }
                if !PhoneVoice.shared.downloaded {
                    narrator.note = "Downloading the natural voice (one time only)…"
                    Task {
                        let ok = await PhoneVoice.shared.prepare()
                        narrator.note = ok ? nil : "Couldn't load the natural voice; using Apple's voice."
                        if !ok, listening {
                            let i = narrator.index
                            narrator.load(items, title: title)
                            narrator.onHighlight = { [weak controller] id in controller?.highlight(id) }
                            narrator.play(from: i)
                        }
                    }
                }
            }
            narrator.paperID = paperID
            narrator.onHighlight = { [weak controller] id in controller?.highlight(id) }
            narrator.onEnd = chapterEnd
            controller.onTapParagraph = { [weak narrator] id in narrator?.play(fromID: id) }
            controller.setListening(true)
            listening = true
            if let first = await controller.firstVisibleID(), let i = items.firstIndex(where: { $0.id == first }), i > 0 {
                narrator.play(from: i)
            } else {
                narrator.play(from: 0)
            }
        }
    }

    private func stopListening() {
        narrator.stop()
        closePlayer()
    }

    private func closePlayer() {
        controller.setListening(false)
        listening = false
    }

    /// Reopened while its narration plays on: the page follows the voice again, from the paragraph being read.
    private func resumeListening() {
        guard listening else { return }
        narrator.onHighlight = { [weak controller] id in controller?.highlight(id) }
        narrator.onEnd = chapterEnd
        controller.onTapParagraph = { [weak narrator] id in narrator?.play(fromID: id) }
        controller.setListening(true)
        if narrator.items.indices.contains(narrator.index) { controller.highlight(narrator.items[narrator.index].id) }
    }

    /// A book read chapter by chapter: at a chapter's end, Listen goes on into the next one (its
    /// page opens and its paragraphs are read, with the same voice).
    private var chapterEnd: (() -> Void)? {
        guard chapters != nil else { return nil }
        return { [weak chapters, weak controller, weak narrator] in
            guard let chapters, let controller, let narrator else { return }
            // the book's last chapter read: as at a paper's end (sleep timer, listening queue)
            guard chapters.current + 1 < chapters.parts.count else { NowPlaying.shared.paperEnded(narrator); return }
            Task {
                guard await chapters.open(chapters.current + 1, then: .top, hop: .read) else { return }
                let items = await controller.narrationItems()
                guard !items.isEmpty, Narrator.active == nil || Narrator.active === narrator else { return }
                let title = narrator.title
                if narrator.live {
                    narrator.loadLive(items, title: title) { item in await PhoneVoice.shared.clip(Narrator.spoken(item), kind: item.kind) }
                } else {
                    narrator.load(items, title: title)
                }
                controller.setListening(true)
                narrator.play(from: 0)
            }
        }
    }

    /// A player at the bottom of the reading view: this paper's, or the Now Playing bar of another.
    private var bottomBar: Bool { listening || (nowPlaying.narrator.map { $0 !== narrator } ?? false) }

    /// `restoring`: this window's saved view (PDF or Reading View, the PDF's page) applies. Not when
    /// the reading view was just asked for (Switch, a remade reading view): that would go back to the PDF.
    private func load(restoring: Bool = true) async {
        guard let p = model.paper(paperID) else { loading = false; return }
        downloadProblem = nil
        var problem: String?
        if p.hasEpub {
            message = model.needsDownload(paperID, .epub) ? "Downloading from \(model.downloadSource)…" : nil
            if model.inCloud, !model.needsDownload(paperID, .epub),
               CloudLibrary.isStale(URL(fileURLWithPath: model.lib.expectedFilePath(id: paperID, kind: .epub))) {
                message = "Getting the newest version from iCloud…"
            }
            switch await model.fetchFile(paperID, .epub) {
            case .ready:
                let lib = model.lib
                let id = paperID
                if let b = await Task.detached(operation: { try? lib.openEpub(id: id) }).value {
                    await openChapters(b)
                    book = b
                    mode = .reading
                }
            case .failed(let why): problem = why
            case .missing: break
            }
        }
        let restore = restoring ? WindowReaderView(savedView, paperID: paperID) : nil
        if book == nil, p.hasPdf {
            mode = .pdf
            await loadPDF()   // (a reading view that couldn't be downloaded: the PDF instead, if it can be)
        } else if book == nil {
            downloadProblem = problem
        } else if restore?.mode == .pdf, p.hasPdf {
            // this window was showing the PDF (iPadOS brought the window back): the PDF again
            await loadPDF()
            if pdfURL != nil { mode = .pdf }
        }
        if book != nil || pdfURL != nil { markRead() }
        loading = false
        saveView()
        if mode == .pdf, let page = restore?.page, page > 0 { Task { await showPDFPage(page) } }
    }

    /// This window's view of the paper (Reading View or PDF, and the PDF's page), kept for iPadOS
    /// to bring the window back as it was: each window its own.
    private func saveView() {
        guard !loading else { return }
        let page = mode == .pdf ? pdfHighlights.view.flatMap { v in v.currentPage.flatMap { v.document?.index(for: $0) } } : nil
        savedView = WindowReaderView(paperID: paperID, mode: mode, page: page ?? 0).stored
    }

    /// The PDF at this page (0 is the first), once it's on screen.
    private func showPDFPage(_ page: Int) async {
        for _ in 0..<30 {
            if let v = pdfHighlights.view, let d = v.document, d.pageCount > 0 {
                if let pg = d.page(at: min(page, d.pageCount - 1)) { v.go(to: pg) }
                return
            }
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    /// A big reading view (a book) is read chapter by chapter, from the chapter holding the place
    /// last read (on any device); a paper is shown as one page (`chapters` nil).
    private func openChapters(_ b: EpubBook) async {
        let lib = model.lib
        let id = paperID
        let info = await Task.detached(operation: { try? lib.readingParts(id: id) }).value
        guard let info, info.chaptered else { chapters = nil; bookFind = nil; controller.chapters = nil; return }
        let spot = await ReadingPositions.shared.latest(paperID, root: model.libraryURL)
        guard let ch = ChapterReader(book: b, parts: info, at: spot?.offset) else { return }
        ch.controller = controller
        ch.willOpen = { [weak position] offset, scroll in position?.partChanged(to: offset, scroll: scroll) }
        controller.chapters = ch
        controller.part = ch.current
        chapters = ch
        bookFind = BookFind(chapters: ch, controller: controller)
    }

    /// Make Reading View, or Remake Reading View… (asks first).
    private func askRemake() {
        let n = RemakeReadingView.existing([paperID], model: model)
        if n == 0 { remake() } else { remakeRequest = RemakeRequest(ids: [paperID], existing: n) }
    }

    /// Makes the reading view (again); the new one is shown when it's there (`luntaReadingViewMade`).
    private func remake() {
        let had = model.paper(paperID)?.hasEpub == true
        remakeNote = nil
        chromeHidden = false
        remaking = had ? "Remaking the reading view…" : "Making the reading view…"
        Task {
            let ok = await model.makeReadingView(paperID)
            model.reload()
            remaking = nil
            let note = ok ? (had ? "Reading view remade." : "Reading view ready.")
                : had ? "Couldn’t make the reading view again; the current one is kept."
                : scannedPDF ? "This PDF is a scanned image with no text. Choose Recognize Text in the ⋯ menu to read its pages on this iPhone or iPad."
                : "No open full text found for this paper."
            remakeNote = note
            try? await Task.sleep(for: .seconds(scannedPDF && !ok ? 10 : 6))
            if remakeNote == note { remakeNote = nil }
        }
    }

    /// Recognize Text: the scanned PDF's pages read on this device (Vision), page by page, then
    /// its reading view made from the text; it is shown when it's there (`luntaReadingViewMade`).
    private func recognizeText() {
        remakeNote = nil
        chromeHidden = false
        remaking = "Recognizing text…"
        Task {
            let ok = await model.recognizeText(paperID) { done, pages in
                remaking = done < pages ? "Recognizing text: page \(done) of \(pages)…" : "Making the reading view…"
            }
            model.reload()
            remaking = nil
            let note = ok ? "Reading view ready, made from the recognized text." : "Couldn’t recognize text in this PDF."
            remakeNote = note
            try? await Task.sleep(for: .seconds(6))
            if remakeNote == note { remakeNote = nil }
        }
    }

    /// A paper just added: its PDF came in. Shown, if there is nothing else to show.
    private func pdfArrived() {
        guard !loading, book == nil, pdfURL == nil, downloadProblem == nil else { return }
        mode = .pdf   // (opened by the switch to it: onChange(of: mode))
        markRead()
    }

    /// A reading view was made for this paper: shown, unless the PDF is being read (a paper just
    /// added, readable as its PDF first): then offered, so the page doesn't change under the reader.
    private func readingViewMade() {
        if mode == .pdf, pdfURL != nil, remaking == nil { readingViewReady = true; return }
        reloadBook()
    }

    /// Opens the paper's reading view again (it was remade), at the same place.
    private func reloadBook() {
        if listening { stopListening() }
        if extending != nil { cancelExtend() }
        book = nil
        chapters = nil; bookFind = nil; controller.chapters = nil
        message = "Opening the new reading view…"
        loading = true
        Task { await load(restoring: false) }
    }

    private func loadPDF() async {
        message = model.needsDownload(paperID, .pdf) ? "Downloading the PDF from \(model.downloadSource)…" : nil
        fetchingPDF = true
        defer { fetchingPDF = false }
        switch await model.fetchFile(paperID, .pdf) {
        case .ready(let u): pdfURL = u; downloadProblem = nil
        case .failed(let why): downloadProblem = why
        case .missing: break
        }
    }

    /// Try Again after a failed download: the whole opening again (reading view first).
    private func retryDownload() async {
        downloadProblem = nil
        if book == nil && pdfURL == nil {
            loading = true
            message = nil
            await load()
        } else if mode == .pdf, pdfURL == nil {
            await loadPDF()
        }
        find.use(findBackend)
    }
}

/// What a window's reader showed (ReaderView's scene storage): which paper, in which view, at
/// which PDF page. The reading view's place is the paper's own (ReadingPositions), on every device.
struct WindowReaderView {
    var paperID: String
    var mode: ReaderView.Mode
    var page: Int

    /// "<paper id>|<mode>|<page>"
    var stored: String { "\(paperID)|\(mode.rawValue)|\(page)" }

    init(paperID: String, mode: ReaderView.Mode, page: Int) { (self.paperID, self.mode, self.page) = (paperID, mode, page) }

    /// The stored view, if it was this paper's.
    init?(_ stored: String, paperID: String) {
        let parts = stored.split(separator: "|", omittingEmptySubsequences: false).map(String.init)
        guard parts.count == 3, parts[0] == paperID, let m = ReaderView.Mode(rawValue: parts[1]) else { return nil }
        self.init(paperID: paperID, mode: m, page: Int(parts[2]) ?? 0)
    }
}

struct ScrollRequest: Equatable {
    var anchor: String?
    var serial = UUID()
}

struct ContentsSheet: View {
    let book: EpubBook
    let current: String?
    let go: (String) -> Void

    var body: some View {
        NavigationStack {
            ContentsList(book: book, current: current, go: go)
                .navigationTitle("Contents")
                .navigationBarTitleDisplayMode(.inline)
        }
        .presentationDetents([.medium, .large])
    }
}

/// The paper's contents, the section being read marked: in the sheet, or beside the text (the
/// iPad's navigator, ReaderPanels.swift).
struct ContentsList: View {
    let book: EpubBook
    let current: String?
    let go: (String) -> Void

    var body: some View {
        List(Array(book.toc.enumerated()), id: \.offset) { _, t in
            let a = anchor(t)
            Button { go(a) } label: {
                Text(t.title)
                    .font(t.level <= 1 ? .body.weight(.semibold) : .subheadline)
                    .foregroundStyle(a == current ? Color.luntaTeal : (t.level <= 1 ? .primary : .secondary))
                    .padding(.leading, CGFloat(max(0, Int(t.level) - 1)) * 14)
            }
            .accessibilityAddTraits(a == current ? .isSelected : [])
        }
        .listStyle(.plain)
    }

    private func anchor(_ t: TocEntry) -> String {
        let parts = t.target.split(separator: "#", maxSplits: 1).map(String.init)
        if parts.count == 2 { return parts[1] }
        return "section-\(book.chapters.firstIndex { $0.path == parts[0] } ?? 0)"
    }
}

/// The paper's reference list (⋯ › References): jump to one, read it if it's in the library,
/// add it, or add all that are missing.
struct ReferencesSheet: View {
    @ObservedObject var refs: ReferencesModel
    let onShow: (PaperReference) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var multipleWindows

    var body: some View {
        NavigationStack {
            // a reference in the library: the sheet closes and that paper opens in the reader
            // (iPhone: on top of this one, Back returns; iPad: selected in the library)
            ReferencesList(refs: refs, onShow: onShow, onOpen: { id in
                dismiss()
                Task {
                    try? await Task.sleep(for: .milliseconds(350))
                    ReadPaper.post(id)
                }
            }, onOpenBeside: PaperWindow.available(multipleWindows) ? { id in PaperWindow.open(id, openWindow) } : nil)
                .navigationTitle("References")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }

    /// The sheet over the reader: tapping a reference closes it and jumps there.
    struct Presenter: ViewModifier {
        @EnvironmentObject var model: LibraryModel
        @Binding var shown: Bool
        let refs: ReferencesModel
        let controller: ReaderController

        func body(content: Content) -> some View {
            content.sheet(isPresented: $shown) {
                ReferencesSheet(refs: refs, onShow: { r in
                    shown = false
                    Task {
                        try? await Task.sleep(for: .milliseconds(350))
                        _ = try? await controller.webView?.evaluateJavaScript("window.luntaShowReference && luntaShowReference(\(r.index))")
                    }
                })
                .environmentObject(model)
                .task { await refs.load(controller, model: model) }
            }
        }
    }
}

struct EpubWebViewIOS: UIViewRepresentable {
    let url: URL
    let readAccess: URL
    let fontScale: Double
    var theme: ReaderTheme = .automatic
    var paged = false
    /// The find bar is over the page: pages start below it.
    var findBar = false
    /// The banner above the page (UpdatesBanner), in points: page mode's pages start below it.
    var banner: CGFloat = 0
    /// The paper's title, small at the top of each page on iPhone (as Apple Books shows the book's).
    var pageTitle = ""
    /// The bars are over the page: the title hides under them (they show the reader's own buttons).
    var chromeShown = true
    let scrollRequest: ScrollRequest
    let controller: ReaderController
    var onPinch: (Double) -> Void = { _ in }
    var onToggleChrome: () -> Void = {}
    var onChrome: (Bool) -> Void = { _ in }
    let onPosition: (String) -> Void

    func makeUIView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.onlyLuntasScripts()   // the paper's own scripts never run (ReaderLinks.swift)
        cfg.userContentController.addUserScript(WKUserScript(source: ReaderAssets.styleScript, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        cfg.userContentController.addUserScript(WKUserScript(source: ReaderAssets.trackingJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        cfg.userContentController.addUserScript(WKUserScript(source: ReaderAssets.narrationJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        cfg.userContentController.add(context.coordinator, name: "pos")
        let narr = NarrationMessageHandler()
        narr.controller = controller
        cfg.userContentController.add(narr, name: "narr")
        let fig = FigureMessageHandler()
        fig.controller = controller
        cfg.userContentController.add(fig, name: "fig")
        cfg.userContentController.addUserScript(WKUserScript(source: theme.js, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        context.coordinator.theme = theme
        cfg.addAnnotations(controller)
        cfg.addSummary(controller)
        // find in paper; a match counts as in view between the bars and the keyboard
        cfg.userContentController.addUserScript(WKUserScript(source: "window.luntaFindZone = [0.18, 0.55];" + ReaderAssets.findJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        // Reduce Motion: the page's scrolling and page turns at once (Motion.swift)
        cfg.userContentController.addUserScript(WKUserScript(source: Motion.setterJS + Motion.pageJS, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        // text size: the font scales, the page itself is never zoomed
        cfg.userContentController.addUserScript(WKUserScript(source: "document.documentElement.style.setProperty('--m-scale', '\(fontScale)');", injectionTime: .atDocumentStart, forMainFrameOnly: true))
        context.coordinator.textScale = fontScale
        let state = pagedState(nil)
        context.coordinator.paging = cfg.addPaging(state)
        context.coordinator.applied = state
        cfg.addDrawnSignal(controller)   // (last: after the other scripts)
        let v = ReaderWebView(frame: .zero, configuration: cfg)
        v.controller = controller
        // the pages' margins come from the window the reader is in, known once it's in one
        v.onWindow = { [weak coordinator = context.coordinator] v in coordinator?.reapply?(v) }
        controller.webView = v
        v.isOpaque = false
        // web links open in the browser, not in the reader; a book's other chapters open in it; a
        // web process that ended (out of memory) is reloaded, or the reader says so
        let nav = ReaderNavigation(controller: controller)
        context.coordinator.navigation = nav
        v.navigationDelegate = nav
        context.coordinator.paging?.onPartEdge = { [weak controller] d in controller?.chapters?.edge(d) }
        context.coordinator.paging?.onPartBack = { [weak controller] go in if go { controller?.chapters?.back() } else { controller?.chapters?.forgetBack() } }
        v.overrideUserInterfaceStyle = Self.style(theme)   // the page follows the theme (on iPad the window doesn't)
        v.backgroundColor = .clear
        v.scrollView.alwaysBounceHorizontal = false
        v.scrollView.showsHorizontalScrollIndicator = false
        controller.load(url, into: v, readAccess: readAccess)
        context.coordinator.loaded = url
        context.coordinator.onChrome = onChrome
        context.coordinator.watch(v.scrollView)
        configureScroll(v.scrollView)
        // pinching changes the text size (the text reflows) instead of magnifying the page
        v.scrollView.minimumZoomScale = 1
        v.scrollView.maximumZoomScale = 1
        let pinch = UIPinchGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.pinched(_:)))
        pinch.delegate = context.coordinator
        v.addGestureRecognizer(pinch)
        return v
    }

    /// Lunta for page mode, in CSS pixels: clear of the notch / Dynamic Island and the home bar,
    /// with room for the page number. Taken from the reader's own window so they don't change with
    /// the bars.
    private func pagedState(_ v: UIView?) -> PagedState {
        let inset = v.flatMap(Self.windowInsets) ?? UIEdgeInsets(top: 50, left: 0, bottom: 34, right: 0)
        // pages start below the toolbar (the back button and the tools, ~52 pt under the status bar),
        // which otherwise covered each page's first line while shown; the find bar takes its place
        // the published-version banner, below the toolbar, likewise.
        // iPhone, as Apple Books: the text starts just under the status bar, below the paper's title in
        // small type, and the bars lie over the page's top while shown (the text doesn't move when they
        // come and go). The find bar and the banner keep their own room.
        if paged, UIDevice.current.userInterfaceIdiom == .phone, !findBar, banner < 1 {
            return PagedState(on: true, top: inset.top + 14 + 22, bottom: max(inset.bottom, 12) + 22, native: true,
                              title: pageTitle)
        }
        return PagedState(on: paged, top: inset.top + 14 + (paged ? 52 + banner.rounded() : 0), bottom: max(inset.bottom, 12) + 22, native: true)
    }

    /// The safe-area insets of the reader's window (not the first window's: with several, each has
    /// its own; a Stage Manager window has none for the status bar). nil before it is in one.
    static func windowInsets(_ v: UIView) -> UIEdgeInsets? { v.window?.safeAreaInsets }

    private func configureScroll(_ sv: UIScrollView) {
        guard sv.isPagingEnabled != paged else { return }
        sv.isPagingEnabled = paged
        sv.contentInsetAdjustmentBehavior = paged ? .never : .automatic
        sv.alwaysBounceVertical = !paged
        sv.showsVerticalScrollIndicator = !paged
        sv.isDirectionalLockEnabled = paged
        // three fingers are iPadOS's undo and redo swipes: in pages a sideways one turned the page instead
        sv.panGestureRecognizer.maximumNumberOfTouches = paged ? 2 : Int.max
    }

    static func style(_ t: ReaderTheme) -> UIUserInterfaceStyle {
        switch t.scheme { case .some(.dark): return .dark; case .some(.light): return .light; default: return .unspecified }
    }

    func updateUIView(_ v: WKWebView, context: Context) {
        if context.coordinator.theme != theme {
            context.coordinator.theme = theme
            v.evaluateJavaScript(theme.js)
            v.overrideUserInterfaceStyle = Self.style(theme)
        }
        context.coordinator.onPosition = onPosition
        context.coordinator.onChrome = onChrome
        context.coordinator.paged = paged
        context.coordinator.paging?.onChrome = onToggleChrome
        context.coordinator.onPinch = onPinch
        configureScroll(v.scrollView)
        if v.scrollView.zoomScale != 1 { v.scrollView.setZoomScale(1, animated: false) }
        if context.coordinator.textScale != fontScale {
            context.coordinator.textScale = fontScale
            v.evaluateJavaScript("luntaSetTextScale(\(fontScale))")
        }
        let chromeJS = "document.documentElement.classList.toggle('m-bars-hidden', \(!chromeShown))"
        context.coordinator.reapply = { [weak coordinator = context.coordinator] v in
            coordinator?.apply(pagedState(v), to: v)
            v.evaluateJavaScript(chromeJS)
        }
        context.coordinator.apply(pagedState(v), to: v)
        // every update, not only on a change: a page that has just loaded starts without it
        if paged { v.evaluateJavaScript(chromeJS) }
        if context.coordinator.loaded != url {
            context.coordinator.loaded = url
            controller.load(url, into: v, readAccess: readAccess)
        }
        if scrollRequest != context.coordinator.lastScroll, let a = scrollRequest.anchor {
            context.coordinator.lastScroll = scrollRequest
            v.evaluateJavaScript(ReaderAssets.scrollJS(a))
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(onPosition: onPosition) }

    final class Coordinator: NSObject, WKScriptMessageHandler, UIGestureRecognizerDelegate {
        var theme: ReaderTheme = .automatic
        var loaded: URL?
        var lastScroll = ScrollRequest()
        var onPosition: (String) -> Void
        var onChrome: (Bool) -> Void = { _ in }
        var paging: PageMessageHandler?
        var navigation: ReaderNavigation?
        var applied: PagedState?
        /// Works the page mode's margins out again (the reader came into a window).
        var reapply: ((WKWebView) -> Void)?

        /// The page mode's margins, if they changed.
        func apply(_ state: PagedState, to v: WKWebView) {
            guard state != applied else { return }
            applied = state
            paging?.state = state
            v.evaluateJavaScript(state.call)
        }
        var paged = false
        var onPinch: (Double) -> Void = { _ in }
        var textScale: Double?
        private var pinchBase: CGFloat = 1

        /// One text-size step for every ~15% of pinch, so the text grows as you pinch.
        @objc func pinched(_ g: UIPinchGestureRecognizer) {
            switch g.state {
            case .began: pinchBase = 1
            case .changed:
                let r = g.scale / pinchBase
                if r > 1.15 { onPinch(1); pinchBase = g.scale }
                else if r < 0.87 { onPinch(-1); pinchBase = g.scale }
            default: break
            }
        }
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }

        private var observation: NSKeyValueObservation?
        private var lastY: CGFloat = 0
        private var quietUntil = Date.distantPast
        init(onPosition: @escaping (String) -> Void) { self.onPosition = onPosition }

        /// Hides the bars while scrolling down through the text and brings them back on scrolling up.
        func watch(_ sv: UIScrollView) {
            observation = sv.observe(\.contentOffset, options: [.new]) { [weak self] sv, _ in
                MainActor.assumeIsolated { self?.scrolled(sv) }
            }
        }

        @MainActor private func scrolled(_ sv: UIScrollView) {
            let y = sv.contentOffset.y + sv.adjustedContentInset.top
            defer { lastY = y }
            if paged {
                // pages only move sideways (text-size changes can leave the page a bit taller)
                if sv.contentOffset.y != 0 { sv.contentOffset.y = 0 }
                return                        // the middle tap shows and hides the bars
            }
            guard sv.isTracking || sv.isDecelerating, Date() > quietUntil else { return }
            let dy = y - lastY
            var hide: Bool?
            if y < 40 { hide = false }
            else if dy > 6 { hide = true }
            else if dy < -10 { hide = false }
            if let hide {
                // the bar's own animation shifts the content: ignore that
                quietUntil = Date().addingTimeInterval(0.35)
                onChrome(hide)
            }
        }
        func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
            guard m.fromReaderPage else { return }   // never a frame inside the paper
            if let id = m.body as? String { onPosition(id) }
        }
    }
}



/// The paper open in the reader, so Lunta reopens it after iOS closed the app in the background
/// (going back to the list forgets it).
enum OpenReader {
    private static let key = "openReader"
    static func set(_ id: String) { UserDefaults.standard.set(["id": id, "at": Date().timeIntervalSince1970], forKey: key) }
    static func clear(_ id: String) {
        if (UserDefaults.standard.dictionary(forKey: key)?["id"] as? String) == id { UserDefaults.standard.removeObject(forKey: key) }
    }
    /// The paper to reopen: open within the last day.
    static var pending: String? {
        guard let d = UserDefaults.standard.dictionary(forKey: key), let id = d["id"] as? String,
              let at = d["at"] as? Double, Date().timeIntervalSince1970 - at < 24 * 3600 else { return nil }
        return id
    }
}

/// iPhone: Reading View ⇄ PDF, in the reader's ⋯ menu.
private struct ViewSwitchButton: View {
    @Binding var mode: ReaderView.Mode
    var body: some View {
        if mode == .pdf {
            Button { mode = .reading } label: { Label("Reading View", systemImage: "doc.plaintext") }
        } else {
            Button { mode = .pdf } label: { Label("Show PDF", systemImage: "doc.richtext") }
        }
    }
}

extension Notification.Name {
    /// Open this paper (object: its id) in the reader, from inside a reader (References › In library).
    static let luntaReadPaper = Notification.Name("luntaReadPaper")
}

/// Extend… / Highlight to… : what the next tap in the page does, and Cancel.
private struct ExtendHint: View {
    var onCancel: () -> Void
    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "hand.tap").foregroundStyle(.secondary)
            Text("Tap where the highlight should end").font(.footnote.weight(.medium))
            Spacer(minLength: 4)
            Button("Cancel", action: onCancel).font(.footnote.weight(.semibold))
        }
        .padding(.leading, 14).padding(.trailing, 6).padding(.vertical, 4)
        .frame(minHeight: 40)
        .background(.regularMaterial, in: Capsule())
        .padding(.horizontal, 12).padding(.top, 8)
        .frame(maxWidth: 520)
        .motionTransition(.move(edge: .top).combined(with: .opacity))
    }
}

/// The keys go back to where they were when Find, Go to Page or a sheet over the reader closes
/// (KeysReturn, SceneCommands.swift). (Go to Page says it has closed itself: goToPageModifier.)
private struct ReturnsKeys: ViewModifier {
    let find: Bool
    let sheet: Bool
    let goTo: Int
    let keys: KeysReturn

    func body(content: Content) -> some View {
        content
            .onChange(of: find) { _, shown in if shown { keys.remember() } else { keys.giveBack() } }
            .onChange(of: sheet) { was, now in
                if now && !was { keys.remember() }
                if was && !now { keys.giveBack() }
            }
            .onChange(of: goTo) { keys.remember() }
    }
}
