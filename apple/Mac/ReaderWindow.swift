import SwiftUI
import WebKit
import PDFKit
import LuntaCore

/// One paper, two views: the reflowable reading view (converted EPUB) and the original PDF.
struct ReaderWindow: View {
    @EnvironmentObject var model: LibraryModel
    /// the Agent item comes and goes with the Styrman pairing (AgentAvailability)
    @ObservedObject private var styrman = StyrmanClient.shared
    let paperID: String
    @State private var mode: Mode = .reading
    @State private var book: EpubBook?
    /// A book read chapter by chapter (too big for one page: ChapterReader.swift); nil for a paper.
    @State private var chapters: ChapterReader?
    @State private var bookFind: BookFind?
    @State private var current: String?          // anchor of the section being read
    @State private var scrollRequest = ScrollRequest()
    @AppStorage("readerFontScale") private var fontScale = 1.0
    @AppStorage("readerPagedMac") private var paged = false
    @AppStorage("readerTheme") private var themeRaw = ReaderTheme.automatic.rawValue
    private var theme: ReaderTheme { ReaderTheme(rawValue: themeRaw) ?? .automatic }
    @AppStorage("highlightMode") private var highlightMode = false
    @AppStorage("highlightModeColor") private var highlightModeColor = HighlightColor.yellow.rawValue
    @State private var autoHighlighter = AutoHighlighter()
    @State private var figure: ReaderFigure?
    @State private var showFigures = false
    /// The figure panel beside the text (FigurePanel.swift), when the window is wide enough.
    @AppStorage(FigurePanelSetting.key) private var figurePanel = true
    /// The reading view's width (the panel needs room beside the text).
    @State private var readerWidth: CGFloat = 0
    @State private var error: String?
    /// The PDF is in iCloud or Google Drive and couldn't be downloaded: why (with Try Again).
    @State private var pdfProblem: String?
    /// Bumped when the PDF has been downloaded, to show it.
    @State private var pdfArrived = 0
    @StateObject private var narrator = Narrator()
    @StateObject private var controller = ReaderController()
    @StateObject private var position = PositionKeeper()
    @StateObject private var summary = SummaryMaker()
    @AppStorage(SummaryMaker.key) private var summariesOn = true
    @State private var listening = false
    @State private var asking = false
    /// The Agent panel (Claude or Codex on this Mac, through Styrman) in the inspector instead of Ask
    @State private var agentShown = false
    @State private var editingAnnotation: Annotation?
    /// A new note being written: saved only by the editor's Save (HighlightDraft).
    @State private var noteDraft: HighlightDraft?
    @StateObject private var pdfHighlights = PDFHighlighter()
    @StateObject private var find = PaperFind()
    @State private var goToPage = 0
    @State private var exportingComments = false
    /// Check Statistics (⋯): the reported p-values recomputed (CheckStatistics.swift).
    @State private var checkingStatistics = false
    @State private var connected = false
    @State private var mapping = false   // Citation Map… (CitationMap.swift)
    @State private var importingMarks = false
    @State private var pdfFinder = PDFFinder()
    @State private var showHighlights = false
    @State private var sideTab: SideTab = .contents
    @StateObject private var references = ReferencesModel()
    @StateObject private var ask: AskEngine
    @Environment(\.openWindow) private var openWindow
    /// Undo for highlights and notes in this window (⌘Z / ⇧⌘Z, see ReaderUndoKeys).
    @State private var undo = UndoManager()
    /// The toolbar's Undo and Redo: they follow `undo`, as ⌘Z does (ReaderUndo.swift)
    @StateObject private var undoButtons = ReaderUndo()
    /// Remake Reading View…: waiting for Remake; while it runs, what it is doing; then how it went.
    @State private var remakeRequest: RemakeRequest?
    @State private var remaking: String?
    @State private var remakeNote: String?
    /// The PDF is a scanned image (no text layer) and there is no reading view: Recognize Text is offered.
    @State private var scannedPDF = false
    /// The reading view was made while the PDF was being read (a paper just added): offered, the
    /// PDF stays where it is until Switch.
    @State private var readingViewReady = false
    /// This reader, among the paper's readers (LibraryModel.readerOpened).
    @State private var readerID = UUID()

    init(paperID: String) {
        self.paperID = paperID
        _ask = StateObject(wrappedValue: AskEngine(scope: .paper(paperID)))
        // this paper is being read aloud (its window was closed): take the narration over
        let playing = NowPlaying.shared.narrator(for: paperID)
        _narrator = StateObject(wrappedValue: playing ?? Narrator())
        _listening = State(initialValue: playing != nil)
    }

    enum Mode: String, CaseIterable { case reading = "Reading", pdf = "PDF" }
    /// The reading view's sidebar: its contents, or its reference list.
    enum SideTab: String, CaseIterable { case contents = "Contents", references = "References" }

    /// The view a reader window should show when it opens (or switch to, if it's already open).
    static var requestedMode: [String: Mode] = [:]

    static func open(_ id: String, mode: Mode, _ openWindow: OpenWindowAction) {
        requestedMode[id] = mode
        NotificationCenter.default.post(name: .luntaReaderMode, object: id)
        openWindow(value: id)
    }

    var body: some View {
        let paper = model.paper(paperID)
        NavigationSplitView {
            if mode == .reading, let book {
                VStack(spacing: 0) {
                    Picker("", selection: $sideTab) { ForEach(SideTab.allCases, id: \.self) { Text($0.rawValue).tag($0) } }
                        .pickerStyle(.segmented).labelsHidden()
                        .padding(.horizontal, 12).padding(.vertical, 8)
                    switch sideTab {
                    case .contents:
                        List(selection: Binding(get: { current }, set: { id in
                            // (a book read chapter by chapter: in another chapter, that one opens there)
                            if let id { current = id; if chapters?.show(anchor: id) != true { scrollRequest = ScrollRequest(anchor: id) } }
                        })) {
                            ForEach(Array(book.toc.enumerated()), id: \.offset) { _, t in
                                Text(t.title).lineLimit(2)
                                    .padding(.leading, CGFloat(max(0, Int(t.level) - 1)) * 12)
                                    .font(t.level <= 1 ? .body.weight(.medium) : .callout)
                                    .foregroundStyle(t.level <= 1 ? .primary : .secondary)
                                    .tag(anchor(t, in: book))
                            }
                        }
                    case .references:
                        ReferencesList(refs: references,
                                       onShow: { r in controller.webView?.evaluateJavaScript("window.luntaShowReference && luntaShowReference(\(r.index))") },
                                       onOpen: { id in openWindow(value: id) })
                            // (a book read chapter by chapter: again in each chapter, once it has the reference list's chapter)
                            .task(id: "\(book.combined)#\(controller.partLoads)") { await references.load(controller, model: model) }
                    }
                }
                .navigationSplitViewColumnWidth(min: 180, ideal: 250)
            } else if mode == .pdf {
                PDFSidebar(paperID: paperID, highlighter: pdfHighlights) { a in editingAnnotation = a }
                    .navigationSplitViewColumnWidth(min: 180, ideal: 250)
            } else {
                Text(paper?.meta.title ?? "").padding().navigationSplitViewColumnWidth(min: 180, ideal: 250)
            }
        } detail: {
            Group {
                switch mode {
                case .reading:
                    if controller.pageGone {
                        PageGoneView(hasPDF: model.paper(paperID)?.hasPdf == true, retry: { controller.retryPage() }, showPDF: { mode = .pdf })
                    } else if let book {
                        HStack(spacing: 0) {
                            EpubWebView(url: chapters?.url ?? URL(fileURLWithPath: book.combined), readAccess: URL(fileURLWithPath: book.dir),
                                        fontScale: fontScale, theme: theme, paged: paged, findBar: find.shown, scrollRequest: scrollRequest, controller: controller) { id in current = id }
                                .readerTranslation(controller)   // Translate in the selection menu (Translate.swift)
                                .safeAreaInset(edge: .bottom) {
                                    if listening { NarrationBar(narrator: narrator) { stopListening() } }
                                }
                                .overlay(alignment: .top) {
                                    VStack(spacing: 0) {
                                        ResumeNote(text: position.note).animation(.easeOut, value: position.note)
                                        ExplainingBanner(controller: controller, ask: ask)   // Explain.swift
                                    }
                                }
                                // "Opening…" until the page has drawn itself (not an empty page meanwhile)
                                .overlay {
                                    PageOpeningView(controller: controller, background: theme.page ?? Color(nsColor: .textBackgroundColor),
                                                    hasPDF: model.paper(paperID)?.hasPdf == true, showPDF: { mode = .pdf })
                                }
                            // a wide window: the figure the text is about, beside it
                            if showsFigurePanel {
                                FigurePanel(controller: controller, theme: theme)
                                    .frame(width: FigurePanelSetting.width(readerWidth))
                                    .transition(.move(edge: .trailing))
                            }
                        }
                        .animation(.easeInOut(duration: 0.2), value: showsFigurePanel)
                        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { readerWidth = $0 }
                    } else if model.preparing[paperID] != nil || model.addProblems[paperID] != nil {
                        adding
                    } else if let error {
                        readingError(error)
                    } else {
                        ProgressView()
                    }
                case .pdf:
                    pdfPane
                }
            }
            // retracted, corrected, or a preprint since published (Checks.swift)
            .safeAreaInset(edge: .top, spacing: 0) { UpdatesBanner(paperID: paperID) }
            // another paper being read aloud (or this one, in the PDF): its Now Playing bar
            // (not over the PDF's highlight colours while text is selected there)
            .overlay(alignment: .bottom) {
                if !(mode == .pdf && pdfHighlights.hasSelection) {
                    NowPlayingBar(style: .capsule, except: listening && mode == .reading ? narrator : nil)
                        .padding(.horizontal, 20).padding(.bottom, 14)
                }
            }
            // Remake Reading View…: asks first, shows progress, then how it went
            .modifier(RemakeProgress(paperID: paperID, request: $remakeRequest, text: remaking ?? remakeNote, busy: remaking != nil,
                                     remake: remake, made: readingViewMade))
            // a paper just added: its PDF shows as soon as it's in (what is being done meanwhile), the reading view is offered
            .modifier(AddedPaperReader(paperID: paperID, offered: $readingViewReady, inPDF: mode == .pdf, bottom: 54,
                                       switchNow: { mode = .reading; reloadBook() }, pdfArrived: {
                guard book == nil else { return }
                error = nil
                mode = .pdf
                pdfArrived += 1
                if let p = model.paper(paperID) { model.markOpened(p) }
            }))
            // find in paper (⌘F): over the page, so the page keeps its size (and its pages)
            .modifier(FindOverlay(find: find, theme: mode == .reading ? theme : nil))
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Picker("View", selection: $mode) { ForEach(Mode.allCases, id: \.self) { Text($0.rawValue) } }
                        .pickerStyle(.segmented).frame(width: 180)
                }
                ToolbarItemGroup {
                    // Undo and Redo (highlights, notes, explanations): ⌘Z does the same
                    if (mode == .reading && book != nil) || mode == .pdf {
                        ReaderUndoButtons(undo: undoButtons)
                    }
                    if mode == .reading {
                        Button { listening ? stopListening() : startListening() } label: {
                            Image(systemName: listening ? "headphones.circle.fill" : "headphones")
                        }
                        .help(listening ? "Stop listening" : "Listen to this paper")
                        .disabled(book == nil)
                        if paper?.hasAudio != true {
                            Button { NarrationRenderer.shared.enqueue([paperID]) } label: {
                                Image(systemName: NarrationRenderer.shared.rendering.contains(paperID) ? "waveform.badge.ellipsis" : "waveform.badge.plus")
                            }
                            .help("Make natural-voice narration (renders on this Mac, syncs to iPhone)")
                            .disabled(book == nil || NarrationRenderer.shared.rendering.contains(paperID))
                        }
                    }
                    // the colour and highlight mode (reading view), or highlighting the selection (PDF)
                    if mode == .reading || mode == .pdf {
                        highlightMenu
                    }
                    if mode == .reading {
                        Button { showHighlights.toggle() } label: {
                            Image(systemName: "list.bullet.rectangle")
                        }
                        .help("Highlights and notes")
                        .disabled(book == nil && mode != .pdf)
                        .popover(isPresented: $showHighlights, arrowEdge: .bottom) {
                            AnnotationsList(paperID: paperID, missing: mode == .reading ? controller.missingAnnotations : pdfHighlights.missing, inPDF: mode == .pdf, onShow: { a in
                                                if mode == .pdf { pdfHighlights.show(a) } else { controller.showAnnotation(a.id) } },
                                            onEdit: { a in showHighlights = false; editingAnnotation = a },
                                            onExport: { showHighlights = false; exportingComments = true })
                                .frame(width: 380, height: 460)
                                .environmentObject(model)
                        }
                        FiguresButton(controller: controller) { showFigures = true }
                        if !controller.figures.isEmpty {
                            Toggle(isOn: $figurePanel) { Image(systemName: "sidebar.right") }
                                .toggleStyle(.button)
                                .help(figurePanelFits ? (figurePanel ? "Hide the figure panel" : "Show the figure the text is about beside it")
                                                      : "Figure panel: make the window wider to show it")
                                .accessibilityLabel("Figure Panel")
                        }
                        Button { agentShown = false; asking.toggle() } label: { Image(systemName: asking ? "sparkles.rectangle.stack.fill" : "sparkles") }
                            .help("Ask about this paper (Apple Intelligence)")
                            .keyboardShortcut("j", modifiers: .command)
                            .disabled(book == nil)
                        Button { paged.toggle() } label: { Image(systemName: paged ? "book.fill" : "book") }
                            .help(paged ? "Scroll instead of turning pages" : "Turn pages (arrow keys, space or swipe)")
                            // (⌥⌘P is Listen › Play / Pause)
                            .keyboardShortcut("p", modifiers: [.command, .control])
                            .disabled(book == nil)
                        Menu {
                            Picker("Theme", selection: $themeRaw) {
                                ForEach(ReaderTheme.allCases) { t in Text(t.name).tag(t.rawValue) }
                            }
                            .pickerStyle(.inline)
                        } label: { Image(systemName: "circle.lefthalf.filled") }
                        .help("Theme: \(theme.name)")
                        Button { fontScale = ReaderTextSize.step(fontScale, by: -1) } label: { Image(systemName: "textformat.size.smaller") }
                            .help("Smaller text")
                            .disabled(ReaderTextSize.atSmallest(fontScale))
                        Button { fontScale = ReaderTextSize.step(fontScale, by: 1) } label: { Image(systemName: "textformat.size.larger") }
                            .help("Larger text")
                            .disabled(ReaderTextSize.atLargest(fontScale))
                    }
                }
                // the paper's actions (both views)
                ToolbarItem {
                    Menu {
                        // Claude or Codex in the Lunta agent folder, beside the paper (AgentPanel.swift)
                        if AgentAvailability.available {
                            Button(agentShown ? "Hide Agent" : "Agent") { asking = false; agentShown.toggle() }
                                .keyboardShortcut("j", modifiers: [.command, .option])
                            Divider()
                        }
                        Button(RemakeReadingView.title([paperID], model: model)) { askRemake() }
                            .disabled(remaking != nil)
                        // the PDF with the highlights, notes and ink written in, for another app or person
                        Button("Export Annotated PDF…") { Task { await model.saveAnnotatedPDF(paperID) } }
                            .disabled(paper?.hasPdf != true)
                        // highlights and notes made in another app that are in the PDF (PDFMarks.swift)
                        Button("Import Highlights from PDF…") { importingMarks = true }
                            .disabled(paper?.hasPdf != true)
                        // the abbreviations the paper defines (Glossary.swift); tapping one in the text shows it too
                        Button("Abbreviations") { controller.webView?.evaluateJavaScript("window.luntaShowGlossary && luntaShowGlossary()") }
                            .disabled(mode != .reading || book == nil)
                        Divider()
                        // the reported p-values recomputed from their test statistics (in the reading view's text)
                        Button("Check Statistics") { checkingStatistics = true }
                            .disabled(paper?.hasEpub != true)
                        // Cited By, References, Similar from OpenAlex (ConnectedPapers.swift)
                        Button("Citations & Similar Papers…") { connected = true }
                            .disabled(paper.map(canConnect) != true)
                        // the same connections as a map, grown by exploring (CitationMap.swift)
                        Button("Citation Map…") { mapping = true }
                            .disabled(paper.map(canMap) != true)
                        Divider()
                        // a confidential paper: no agent or cloud model sees it (LibraryModel.setKeepFromAI)
                        Toggle(isOn: Binding(get: { paper?.keepFromAi == true }, set: { model.setKeepFromAI([paperID], $0) })) {
                            Label("Keep Away from AI", systemImage: "lock")
                        }
                    } label: { Image(systemName: "ellipsis.circle") }
                    .menuIndicator(.hidden)
                    .help("More")
                }
            }
            // on the detail, not the split view: there it kept the toolbar re-laying itself out
            .inspector(isPresented: Binding(get: { asking || agentShown }, set: { if !$0 { asking = false; agentShown = false } })) {
                Group {
                    if agentShown {
                        // a paper kept away from AI isn't named to the agent (its title can itself be confidential)
                        AgentPanel(paper: paper?.keepFromAi == true ? nil : AgentPaper(id: paperID, title: paper?.meta.title ?? ""))
                    } else {
                        AssistantPanel(engine: ask, onPassage: { id in mode = .reading; controller.flash(id) },
                                       onPaper: { id in openWindow(value: id) })
                    }
                }
                .inspectorColumnWidth(min: 300, ideal: 380, max: 560)
            }
        }
        .figureOverlay($figure, controller: controller)
        .readerFigures(controller, browsing: $showFigures)
        .sheet(item: $editingAnnotation) { a in AnnotationEditor(annotation: a) { refreshHighlights() } }
        .sheet(item: $noteDraft) { d in
            AnnotationEditor(annotation: d.annotation, draft: d) { refreshHighlights() }.environment(\.highlightUndo, undo)
        }
        .sheet(isPresented: $exportingComments) { ExportCommentsSheet(paperID: paperID).environmentObject(model) }
        .sheet(isPresented: $connected) { ConnectedSheet(paperID: paperID).environmentObject(model) }
        .sheet(isPresented: $mapping) { CitationMapSheet(paperID: paperID).environmentObject(model) }
        .sheet(isPresented: $importingMarks) { ImportPDFMarksSheet(paperID: paperID).environmentObject(model) }
        .sheet(isPresented: $checkingStatistics) {
            NavigationStack {
                CheckStatisticsList(paperID: paperID) { text, n in
                    checkingStatistics = false
                    // found in the view shown (the reading view, or the PDF's own text)
                    Task { @MainActor in
                        try? await Task.sleep(for: .milliseconds(300))
                        find.use(findBackend)
                        find.show(text, occurrence: n)
                    }
                }
                .navigationTitle("Check Statistics")
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { checkingStatistics = false } } }
            }
            .frame(minWidth: 460, minHeight: 420)
            .environmentObject(model)
        }
        .onChange(of: paper?.annotationCount) { refreshHighlights() }
        .task(id: "\(model.fileURL(paperID, .pdf)?.path ?? "")|\(paper?.hasEpub == true)") {
            if let url = model.fileURL(paperID, .pdf), paper?.hasEpub != true { scannedPDF = await TextRecognition.isScanned(url) } else { scannedPDF = false }
        }
        .onChange(of: highlightMode) { _, on in controller.setHighlightMode(on, color: hlColor) }
        .onChange(of: showsFigurePanel, initial: true) { _, on in controller.setFigurePanel(on) }
        .onChange(of: highlightModeColor) { controller.setHighlightMode(highlightMode, color: hlColor) }
        .onAppear { model.readerOpened(paperID, reader: readerID); undoButtons.watch(undo) }
        // Handoff: the iPhone or iPad can open this paper (PaperActivity.swift)
        .advertisesReading(paperID, title: paper?.meta.title ?? "", keptFromAI: paper?.keepFromAi == true)
        .showsPendingHighlight(paperID) { pdfOnly, delay in if !pdfOnly || mode == .pdf { showPendingHighlight(after: delay) } }
        .onDisappear { model.readerClosed(paperID, reader: readerID); position.stop(paperID, model: model, controller: controller); summary.stop() }
        .onChange(of: summariesOn) { _, on in summary.setEnabled(on) }
        // stopped from the Now Playing bar or the Listen menu, or another paper is read aloud now
        .onReceive(NowPlaying.shared.settled) { if listening, Narrator.active !== narrator { closePlayer() } }
        .onReceive(NotificationCenter.default.publisher(for: .luntaReaderMode)) { n in
            if n.object as? String == paperID, let m = Self.requestedMode.removeValue(forKey: paperID) { mode = m }
        }
        .environment(\.highlightUndo, undo)
        .background(ReaderUndoKeys(undo: undo))
        .modifier(ReaderFindHooks(find: find, backend: findBackend, webView: mode == .reading ? controller.webView : nil))
        .modifier(GoToPageModifier(request: goToPage, pdf: mode == .pdf, webView: { controller.webView }, pdfView: { pdfHighlights.view }))
        .focusedSceneValue(\.goToPage, (mode == .pdf || book != nil) ? GoToPageAction { goToPage += 1 } : nil)
        // an undone or redone highlight: redraw (the reading view; the PDF follows the model)
        .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerDidUndoChange, object: undo)) { _ in refreshHighlights() }
        .onReceive(NotificationCenter.default.publisher(for: .NSUndoManagerDidRedoChange, object: undo)) { _ in refreshHighlights() }
        .navigationTitle(paper?.meta.title ?? "Reader")
        .task {
            controller.onFigure = { figure = $0 }
            // the figure viewer's caption: highlights made there are this reader's (FigureViewer.swift)
            controller.model = model; controller.paperID = paperID; controller.undo = undo
            controller.onPageReady = {
                controller.setHighlightMode(highlightMode, color: hlColor)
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
                    await autoHighlighter.apply(sel, paper: paperID, color: hlColor, model: model, controller: controller, undo: undo)
                    controller.clearSelection()
                    refreshHighlights()
                }
            }
            wireRecolor()
            controller.onAnnotation = { id in editingAnnotation = model.annotations(paperID).first { $0.id == id } }
            controller.onMenu = { action in
                switch action {
                case .highlight(let c): highlightSelection(c)
                case .note: noteOnSelection()
                case .explain: controller.explainSelection(with: ask)
                }
            }
            ask.model = model
            ask.passages = { [weak controller] in await controller?.narrationItems(includeCaptions: true) ?? [] }
            ask.selection = { [weak controller] in await controller?.selectedText() }
            wireAskToPaper(ask, controller, inReadingView: mode == .reading)
            pdfFinder.highlighter = pdfHighlights
            pdfHighlights.onTranslate = { text, rect in
                guard let t = TranslationRequest.trimmed(text) else { return }
                controller.translation = TranslationRequest(text: t, source: .pdf, rect: rect)
            }
            position.onSettled = { [weak find] in find?.pageSettled() }
            // warm up the natural voice so Listen starts right away
            if KokoroLive.shared.installed { Task { _ = await KokoroLive.shared.start() } }
            await load()
            find.use(findBackend)
            if mode == .pdf { try? await Task.sleep(for: .milliseconds(500)); find.pageSettled() }
        }
    }

    /// The window has room for the figure panel beside the text, and the paper has figures.
    private var figurePanelFits: Bool { readerWidth >= FigurePanelSetting.minWidth && !controller.figures.isEmpty }
    private var showsFigurePanel: Bool { figurePanel && figurePanelFits && mode == .reading && book != nil && !controller.pageGone }

    /// The reading view couldn't be opened (not made yet, or not downloaded): why, with Try Again.
    /// A paper just added, with nothing to read yet: what is known of it, and what is being done.
    private var adding: some View {
        let p = model.paper(paperID)
        return VStack(spacing: 12) {
            Text(p?.meta.title ?? "").font(.title2.weight(.semibold)).multilineTextAlignment(.center)
            if let a = p?.meta.authorLine, !a.isEmpty { Text(a).foregroundStyle(.secondary) }
            AddingStatus(paperID: paperID).padding(.top, 6)
        }
        .padding(40)
        .frame(maxWidth: 560)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// A reading view was made for this paper: shown, unless the PDF is being read (a paper just
    /// added, readable as its PDF first): then offered, so the page doesn't change under the reader.
    private func readingViewMade() {
        if mode == .pdf, book == nil, model.fileURL(paperID, .pdf) != nil, remaking == nil { readingViewReady = true; return }
        reloadBook()
    }

    private func readingError(_ error: String) -> some View {
        ContentUnavailableView {
            Label("No reading view", systemImage: "book")
        } description: {
            if scannedPDF {
                Text("This PDF is a scanned image with no text. Recognize Text reads its pages on this Mac, then makes the reading view from them; nothing is uploaded.")
            } else {
                Text(error)
            }
        } actions: {
            if model.paper(paperID)?.hasEpub == true { Button("Try Again") { self.error = nil; Task { await load() } } }
            else if scannedPDF { Button(remaking ?? "Recognize Text") { recognizeText() }.disabled(remaking != nil) }
            else { Button(remaking ?? "Make Reading View") { askRemake() }.disabled(remaking != nil) }
        }
    }

    /// Recognize Text: the scanned PDF's pages read on this Mac (Vision), page by page, then its
    /// reading view made from the text; it is shown when it's there (`luntaReadingViewMade`).
    private func recognizeText() {
        remakeNote = nil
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

    /// The PDF: shown, downloaded first (iCloud or Google Drive), or not there.
    @ViewBuilder
    private var pdfPane: some View {
        if let url = model.fileURL(paperID, .pdf) {
            PDFReader(url: url, paperID: paperID, highlighter: pdfHighlights, onEdit: { editingAnnotation = $0 }, onNote: { noteDraft = $0 },
                      highlightModeColor: highlightMode ? hlColor : nil, onExitHighlightMode: { highlightMode = false })
                .id(pdfArrived)
                .readerTranslation(controller, source: .pdf)   // Translate in the PDF's menu (Translate.swift)
        } else if model.paper(paperID)?.hasPdf == true, let pdfProblem {
            ContentUnavailableView {
                Label("PDF Not Downloaded", systemImage: "icloud.slash")
            } description: {
                Text(pdfProblem)
            } actions: {
                Button("Try Again") { self.pdfProblem = nil }
            }
        } else if model.paper(paperID)?.hasPdf == true {
            // in iCloud or Google Drive: downloaded now
            ProgressView("Downloading the PDF from \(model.downloadSource)…")
                .task {
                    switch await model.fetchFile(paperID, .pdf) {
                    case .ready: pdfArrived += 1
                    case .failed(let why): pdfProblem = why
                    case .missing: break
                    }
                }
        } else {
            ContentUnavailableView("No PDF", systemImage: "doc", description: Text("Use Find PDF in the library, or drop the PDF onto the library window."))
        }
    }

    private func load() async {
        guard let p = model.paper(paperID) else { return }
        // "Remove Downloads Not Opened in …": every open counts, also a PDF that is already here
        // (fetchFile records only what it is asked for, and the PDF pane doesn't ask when it's local)
        if model.onDemand != nil { DriveLibrarySync.used(paperID) }
        if let m = Self.requestedMode.removeValue(forKey: paperID) { mode = m }
        if !p.hasEpub {
            mode = p.hasPdf ? .pdf : .reading
            error = ConversionGuard.shared.stoppedApp(paperID) ? ConversionGuard.stoppedNote : "Use “Make Reading View” in the library."
            return
        }
        switch await model.fetchFile(paperID, .epub) {
        case .ready: break
        case .failed(let why): error = "The reading view isn’t downloaded. \(why)"; return
        case .missing: error = "Use “Make Reading View” in the library."; return
        }
        do {
            let b = try model.lib.openEpub(id: paperID)
            await openChapters(b)
            book = b
            model.markOpened(p)
        } catch {
            self.error = error.readable
        }
    }

    /// A big reading view (a book) is read chapter by chapter, from the chapter holding the place
    /// last read (on any device); a paper is shown as one page (`chapters` nil). The same on the
    /// iPhone, so a highlight's place is always counted the same way.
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

    /// Make Reading View, or Remake Reading View… (asks first: the alert above).
    private func askRemake() {
        let n = RemakeReadingView.existing([paperID], model: model)
        if n == 0 { remake() } else { remakeRequest = RemakeRequest(ids: [paperID], existing: n) }
    }

    /// Makes the reading view (again); the new one is shown when it's there (`luntaReadingViewMade`).
    private func remake() {
        let had = model.paper(paperID)?.hasEpub == true
        remakeNote = nil
        remaking = had ? "Remaking the reading view…" : "Making the reading view…"
        Task {
            let ok = await model.makeReadingView(paperID)
            model.reload()
            remaking = nil
            let note = ok ? (had ? "Reading view remade." : "Reading view ready.")
                : had ? "Couldn’t make the reading view again; the current one is kept." : "No open full text found for this paper."
            remakeNote = note
            try? await Task.sleep(for: .seconds(6))
            if remakeNote == note { remakeNote = nil }
        }
    }

    /// Opens the paper's reading view again (it was remade), at the same place.
    private func reloadBook() {
        if listening { stopListening() }
        if book == nil { mode = .reading }   // its first: shown (the PDF was shown for want of one)
        book = nil
        chapters = nil; bookFind = nil; controller.chapters = nil
        error = nil
        Task { await load() }
    }

    /// What the find bar searches: the reading view or the PDF.
    private var findBackend: FindBackend? { mode == .pdf ? pdfFinder : (book != nil ? (bookFind as FindBackend?) ?? controller : nil) }

    private var hlColor: HighlightColor { HighlightColor(rawValue: highlightModeColor) ?? .yellow }

    /// The highlighter in the toolbar, as on the iPad: click it to turn highlight mode on or off (in the
    /// PDF: to highlight the selection), and its menu has the colour new highlights get (kept, and
    /// shared with the iPad's setting; the dot shows it).
    private var highlightMenu: some View {
        let inPDF = mode == .pdf
        return Menu {
            Toggle("Highlight Mode", systemImage: "highlighter", isOn: $highlightMode)
            Button("Highlight Selection") { highlightSelection(hlColor) }
            Divider()
            Picker("Color for New Highlights", selection: $highlightModeColor) {
                ForEach(HighlightColor.allCases) { c in
                    Label { Text(c.name) } icon: { Image(nsImage: ColorSwatch.image(c)) }.tag(c.rawValue)
                }
            }
            .pickerStyle(.inline)
        } label: {
            Image(systemName: "highlighter")
                .foregroundStyle(highlightMode ? hlColor.color : Color.primary)
                .overlay(alignment: .bottomTrailing) {
                    Circle().fill(hlColor.color).frame(width: 7, height: 7)
                        .overlay(Circle().strokeBorder(.black.opacity(0.25), lineWidth: 0.5))
                        .offset(x: 3, y: 2)
                }
        } primaryAction: {
            highlightMode.toggle()
        }
        .help(inPDF && highlightMode ? "Highlight mode is on: a selection is highlighted when you let go (Esc ends it). The arrow has the color: \(hlColor.name.lowercased())."
              : highlightMode ? "Highlight mode is on: selections are highlighted at once (⌃⌘H). The arrow has the color: \(hlColor.name.lowercased())."
              : "Highlight mode: highlight every selection at once (⌃⌘H). The arrow has the color for new highlights: \(hlColor.name.lowercased()); ⇧⌘H highlights one selection.")
        .accessibilityLabel(highlightMode ? "Highlight mode on" : "Highlight mode off")
        .disabled(inPDF ? model.fileURL(paperID, .pdf) == nil : book == nil)
        .background {
            // keyboard shortcuts for the two actions above
            Group {
                Button("") { highlightSelection(hlColor) }.keyboardShortcut("h", modifiers: [.command, .shift])
                Button("") { highlightMode.toggle() }.keyboardShortcut("h", modifiers: [.command, .control])
            }
            .opacity(0).frame(width: 0, height: 0).accessibilityHidden(true)
        }
    }

    /// A highlight Open in Paper asked for (a summary's citation, HighlightJump): shown once the page is ready.
    private func showPendingHighlight(after delay: Duration = .milliseconds(500)) {
        guard HighlightJump.has(paperID) else { return }
        Task { @MainActor in
            try? await Task.sleep(for: delay)
            // a passage (Check Citations): found with the find bar
            if let words = HighlightJump.takeFind(paperID) { find.open(); find.query = words; return }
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

    /// Right-click ▸ Change Color on a highlight in the reading view.
    private func wireRecolor() {
        controller.onRecolor = { id, c in
            guard let a = model.annotations(paperID).first(where: { $0.id == id }) else { return }
            model.recolorHighlight(a, to: c, undo: undo)
            refreshHighlights()
        }
    }

    private func refreshHighlights() {
        controller.showAnnotations(model.annotations(paperID))
        controller.setLibraryIDs(model.libraryIDs())   // the citation card: "In library" for those
    }

    private func highlightSelection(_ c: HighlightColor) {
        if mode == .pdf {
            guard let sel = pdfHighlights.selection() else { return }
            model.addHighlight(paperID, sel, color: c, location: "pdf", undo: undo)
            pdfHighlights.clearSelection()
            pdfHighlights.apply(model.annotations(paperID))
            return
        }
        Task {
            guard let sel = await controller.pageSelection() else { return }
            _ = await model.addHighlightMerging(paperID, sel, color: c, controller: controller, undo: undo)
            controller.clearSelection()
            refreshHighlights()
        }
    }

    private func noteOnSelection() {
        Task {
            guard let sel = await controller.pageSelection() else { return }
            let d = await model.draftHighlightMerging(paperID, sel, controller: controller)
            controller.clearSelection()
            noteDraft = d
        }
    }

    private func startListening() {
        Task {
            let items = await controller.narrationItems()
            guard !items.isEmpty else { return }
            // natural (neural) narration when it has been rendered, otherwise the system voice
            let title = model.paper(paperID)?.meta.title ?? ""
            // the paper's language: not English, its own system voice (the natural voice is English);
            // English too when the Mac has no voice for it (with a note under the player)
            let language = await controller.pageLanguage()
            narrator.setLanguage(language)
            if narrator.language != "en" {
                narrator.load(items, title: title)
            // (a book read chapter by chapter is read one chapter at a time: a narration rendered
            // for the whole book doesn't follow its pages)
            } else if chapters == nil, await model.loadNeuralNarration(paperID, into: narrator, pageItems: items) {
                // a full natural-voice narration was rendered earlier
            } else if KokoroLive.shared.installed {
                // natural voice, made paragraph by paragraph as it plays
                narrator.loadLive(items, title: title) { item in
                    await KokoroLive.shared.clip(Narrator.spoken(item), kind: item.kind)
                }
            } else {
                narrator.load(items, title: title)
            }
            narrator.paperID = paperID
            narrator.onHighlight = { [weak controller] id in controller?.highlight(id) }
            narrator.onEnd = chapterEnd
            controller.onTapParagraph = { [weak narrator] id in narrator?.play(fromID: id) }
            controller.setListening(true)
            listening = true
            // start where the reader is looking (skip the title page if at the top)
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
                    narrator.loadLive(items, title: title) { item in await KokoroLive.shared.clip(Narrator.spoken(item), kind: item.kind) }
                } else {
                    narrator.load(items, title: title)
                }
                controller.setListening(true)
                narrator.play(from: 0)
            }
        }
    }

    /// Contents entries point at "section.xhtml#id" or at a whole section; in the continuous
    /// document these become "#id" and "#section-<n>".
    private func anchor(_ t: TocEntry, in book: EpubBook) -> String {
        let parts = t.target.split(separator: "#", maxSplits: 1).map(String.init)
        if parts.count == 2 { return parts[1] }
        let i = book.chapters.firstIndex { $0.path == parts[0] } ?? 0
        return "section-\(i)"
    }
}

struct ScrollRequest: Equatable {
    var anchor: String?
    var serial = UUID()
}

/// The continuous reading view: the whole paper in one scrolling page with reader styling.
struct EpubWebView: NSViewRepresentable {
    let url: URL
    let readAccess: URL
    let fontScale: Double
    var theme: ReaderTheme = .automatic
    var paged = false
    /// The find bar is over the page: pages start below it.
    var findBar = false
    let scrollRequest: ScrollRequest
    let controller: ReaderController
    let onPosition: (String) -> Void

    private func pagedState(_ zoom: Double) -> PagedState {
        let z = max(zoom, 0.5)
        return PagedState(on: paged, top: (findBar && paged ? 64 : 30) / z, bottom: 40 / z, native: false)
    }

    func makeNSView(context: Context) -> WKWebView {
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
        cfg.userContentController.addUserScript(WKUserScript(source: ReaderAssets.findJS, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        let state = pagedState(fontScale)
        context.coordinator.paging = cfg.addPaging(state)
        context.coordinator.applied = state
        cfg.addDrawnSignal(controller)   // (last: after the other scripts)
        let v = ReaderWebView(frame: .zero, configuration: cfg)
        v.controller = controller
        v.setValue(false, forKey: "drawsBackground")
        // web links open in the browser, not in the reader; a book's other chapters open in it; a
        // web process that ended (out of memory) is reloaded, or the reader says so
        let nav = ReaderNavigation(controller: controller)
        context.coordinator.navigation = nav
        v.navigationDelegate = nav
        context.coordinator.paging?.onPartEdge = { [weak controller] d in controller?.chapters?.edge(d) }
        context.coordinator.paging?.onPartBack = { [weak controller] go in if go { controller?.chapters?.back() } else { controller?.chapters?.forgetBack() } }
        v.appearance = Self.appearance(theme)   // only the page: the window keeps the system's look
        controller.webView = v
        controller.load(url, into: v, readAccess: readAccess)
        context.coordinator.loaded = url
        return v
    }

    static func appearance(_ t: ReaderTheme) -> NSAppearance? {
        t.scheme.map { NSAppearance(named: $0 == .dark ? .darkAqua : .aqua) } ?? nil
    }

    func updateNSView(_ v: WKWebView, context: Context) {
        if context.coordinator.theme != theme {
            context.coordinator.theme = theme
            v.evaluateJavaScript(theme.js)
            v.appearance = Self.appearance(theme)
        }
        context.coordinator.onPosition = onPosition
        v.pageZoom = fontScale
        let state = pagedState(fontScale)
        if state != context.coordinator.applied {
            let turnedOn = state.on && context.coordinator.applied?.on != true
            context.coordinator.applied = state
            context.coordinator.paging?.state = state
            v.evaluateJavaScript(state.call)
            // keys go to the page (when pages are turned on; not when only the margins changed,
            // e.g. for the find bar, whose field has the keys)
            if turnedOn { v.window?.makeFirstResponder(v) }
        }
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

    final class Coordinator: NSObject, WKScriptMessageHandler {
        var theme: ReaderTheme = .automatic
        var loaded: URL?
        var lastScroll = ScrollRequest()
        var onPosition: (String) -> Void
        var paging: PageMessageHandler?
        var navigation: ReaderNavigation?
        var applied: PagedState?
        init(onPosition: @escaping (String) -> Void) { self.onPosition = onPosition }
        func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
            guard m.fromReaderPage else { return }   // never a frame inside the paper
            if let id = m.body as? String { onPosition(id) }
        }
    }
}

extension Notification.Name {
    static let luntaReaderMode = Notification.Name("luntaReaderMode")
}

/// The sidebar in PDF mode: the paper, then its pages, its own outline (when it has one) and
/// your highlights.
struct PDFSidebar: View {
    @EnvironmentObject var model: LibraryModel
    let paperID: String
    @ObservedObject var highlighter: PDFHighlighter
    var onEdit: (Annotation) -> Void
    @State private var tab: Tab = .pages

    enum Tab: String, CaseIterable { case pages = "Pages", contents = "Contents", highlights = "Highlights" }

    var body: some View {
        let items = PDFOutlineItem.items(highlighter.document)
        let tabs = Tab.allCases.filter { $0 != .contents || !items.isEmpty }
        VStack(alignment: .leading, spacing: 0) {
            if let p = model.paper(paperID) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(p.meta.title.isEmpty ? "Untitled" : p.meta.title).font(.headline).lineLimit(4)
                    if !p.meta.authorLine.isEmpty {
                        Text(p.meta.authorLine).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                    }
                    let venue = [p.meta.journal, p.meta.year].filter { !$0.isEmpty }.joined(separator: " · ")
                    if !venue.isEmpty { Text(venue).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                }
                .padding(.horizontal, 14).padding(.top, 8).padding(.bottom, 10)
            }
            Picker("", selection: $tab) { ForEach(tabs, id: \.self) { Text($0.rawValue).tag($0) } }
                .pickerStyle(.segmented).labelsHidden()
                .padding(.horizontal, 12).padding(.bottom, 8)
            Divider()
            switch tabs.contains(tab) ? tab : .pages {
            case .pages:
                if let view = highlighter.view, highlighter.document != nil {
                    PDFThumbnails(pdfView: view)
                } else {
                    ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            case .contents:
                List(items) { item in
                    Button { item.go(in: highlighter.view) } label: {
                        Text(item.label).lineLimit(2)
                            .font(item.level == 0 ? .body.weight(.medium) : .callout)
                            .foregroundStyle(item.level == 0 ? .primary : .secondary)
                            .padding(.leading, CGFloat(item.level) * 12)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                .listStyle(.sidebar)
            case .highlights:
                AnnotationsList(paperID: paperID, missing: highlighter.missing, inPDF: true, onShow: { highlighter.show($0) }, onEdit: onEdit)
            }
        }
    }
}

/// Page thumbnails that follow (and move) a PDF view.
struct PDFThumbnails: NSViewRepresentable {
    let pdfView: PDFView
    func makeNSView(context: Context) -> PDFThumbnailView {
        let t = PDFThumbnailView()
        t.pdfView = pdfView
        t.maximumNumberOfColumns = 1
        t.thumbnailSize = CGSize(width: 150, height: 194)
        t.backgroundColor = .clear
        return t
    }
    func updateNSView(_ t: PDFThumbnailView, context: Context) {
        if t.pdfView !== pdfView { t.pdfView = pdfView }
    }
}

/// ⌘Z and ⇧⌘Z in a reader window undo and redo highlights and notes. Caught before the window
/// handles them, since the reading view (a web view) would take them for its own, empty, undo;
/// left alone while text is being typed (a note, the Ask field), where they undo the typing.
struct ReaderUndoKeys: NSViewRepresentable {
    let undo: UndoManager

    func makeNSView(context: Context) -> KeyView { let v = KeyView(); v.undo = undo; return v }
    func updateNSView(_ v: KeyView, context: Context) { v.undo = undo }

    final class KeyView: NSView {
        var undo: UndoManager?
        private var monitor: Any?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor); self.monitor = nil }
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
                guard let self, let win = self.window, e.window === win, let undo = self.undo,
                      e.charactersIgnoringModifiers?.lowercased() == "z" else { return e }
                let mods = e.modifierFlags.intersection([.command, .shift, .option, .control])
                guard mods == .command || mods == [.command, .shift] else { return e }
                if let t = win.firstResponder as? NSTextView, t.isEditable { return e }   // typing
                if mods == .command { if undo.canUndo { undo.undo() } } else if undo.canRedo { undo.redo() }
                return nil
            }
        }

        deinit { if let monitor { NSEvent.removeMonitor(monitor) } }
    }
}
