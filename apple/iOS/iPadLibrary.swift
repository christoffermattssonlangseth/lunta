import SwiftUI
import LuntaCore
import UniformTypeIdentifiers

/// The library on iPhone or iPad: on the iPad, the sidebar, the paper list and the reader side by
/// side (like the Mac's library window, with the reader in the third column), on the iPhone its
/// screens one after the other.
///
/// An iPad window made narrow (Split View, Stage Manager, Slide Over) keeps the iPad's library: its
/// split view folds its columns into one, the reader on top. It used to change to the iPhone's
/// screens, which made a new reader, so a paper being marked up lost its note being written, its
/// PDF page and zoom, Find and Undo each time the window crossed that width.
struct AdaptiveLibrary: View {
    var body: some View {
        // the idiom, not the width: a Pro Max iPhone in landscape is regular width too
        Group {
            if UIDevice.current.userInterfaceIdiom == .pad {
                iPadLibrary()
            } else {
                LibraryView()
            }
        }
        .libraryImport()   // import from Zotero, Mendeley… (+ › Import Library)
        .referenceChecks()   // Check a Reference List, retractions, published versions (Checks.swift)
        .outlineSheet()   // Outline from Highlights (Outline.swift)
    }
}

/// iPad: places in the sidebar, the papers in the middle, the reader on the right. The reader
/// can take the whole screen (⌃⌘F, or the button at the top left of the reader).
struct iPadLibrary: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var nowPlaying = NowPlaying.shared
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.luntaScene) private var scene
    @State private var columns: NavigationSplitViewVisibility = .all
    /// A narrow window's one column: the places, the list or the reader.
    @State private var compactColumn = NavigationSplitViewColumn.content
    /// The paper in the reader. Not the list's selection: papers ⌘- or ⇧-clicked (or ticked in
    /// Select) are picked for an action, and the paper being read stays.
    @State private var reading: String?
    /// The papers selected in the list (one: the paper being read, as it was clicked).
    @State private var selection = Set<String>()
    /// Select: the list's checkmarks, for picking papers by touch, and its bar of actions.
    @State private var editMode = EditMode.inactive
    @Environment(\.sceneCommands) private var commands
    @Environment(\.libraryUndo) private var libraryUndo
    /// This window's paper, for iPadOS to bring the window back with it (each window its own).
    @SceneStorage("library.paper") private var restoredPaper = ""
    /// The sidebar's selection: the place shown (model.source), or none when a narrow window has gone
    /// back to the list of places (model.source stays: the list keeps its papers).
    @State private var place: SidebarItem?
    @State private var reveal: String?
    @State private var opened = false
    @State private var narrow = false
    @State private var detailWidth: CGFloat = 0
    @State private var adding = false
    @State private var input = ""
    @State private var asking = false
    @State private var deleting: Paper?
    @State private var sharing: ShareTargetIOS?
    @State private var organizing: ShareTargetIOS?
    /// Several papers at once (the selection: its menu, Select's bar, the Paper menu).
    @State private var deletingIDs: [String]?
    @State private var sharingIDs: PaperIDs?
    @State private var organizingIDs: PaperIDs?
    @State private var editingDetails: ShareTargetIOS?
    @State private var prompt: NameRequest?
    @State private var dropping = false
    @FocusState private var searching: Bool
    @StateObject private var ask = AskEngine(scope: .library)

    var body: some View {
        NavigationSplitView(columnVisibility: $columns, preferredCompactColumn: $compactColumn) {
            LibraryHome(selection: Binding(get: { place }, set: { s in
                place = s
                if let s, s != model.source { model.source = s }
            }))
            .navigationSplitViewColumnWidth(min: 220, ideal: 260, max: 320)
        } content: {
            papersColumn
                .navigationSplitViewColumnWidth(min: 320, ideal: 380, max: 480)
        } detail: {
            NavigationStack { detail }
                // a touch here is in the reader (the menu bar's commands go to it: SceneCommands)
                .readerRegion(commands)
                .inspector(isPresented: $asking) {
                    AssistantPanel(engine: ask, onPaper: { id in open(id) })
                        .environmentObject(model)
                        .inspectorColumnWidth(min: 300, ideal: 360, max: 480)
                }
        }
        // landscape: all three columns; portrait (or a smaller window): the list and the reader,
        // the sidebar a tap away. Reading full screen stays full screen.
        .onGeometryChange(for: Bool.self) { $0.size.width < 1100 } action: { isNarrow in
            narrow = isNarrow
            // after the split view's first layout: set during it, the change is lost
            Task { @MainActor in
                if columns != .detailOnly { columns = isNarrow ? .doubleColumn : .all }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: .luntaReadPaper)) { n in
            // (from New for You's or Discover's Read: the reader, in All Papers; asked in this window)
            if let id = ReadPaper.paper(n, here: scene), model.paper(id) != nil { open(id) }
        }
        // the Home Screen widget was tapped while Lunta was already running (a tap that launched
        // it is honoured in onAppear, as the screen comes up)
        .onReceive(OpenFromOutside.shared.$paperID.compactMap { $0 }) { id in
            if opened { OpenFromOutside.shared.take(id, model, here: scene) { open($0) } }
        }
        .onChange(of: model.source, initial: true) { _, s in place = s }
        // wide again after going back to the places: the place shown is selected again
        .onChange(of: sizeClass) { _, c in if c == .regular, place == nil { place = model.source } }
        .onChange(of: reading) { _, id in
            restoredPaper = id ?? ""
            // the list shows the paper being read selected (opened from elsewhere: Add, New for You, Ask)
            if let id, !selection.contains(id), editMode != .active { selection = [id] }
            // a narrow window: the reader comes on top
            if id != nil, sizeClass == .compact { compactColumn = .detail }
        }
        .onChange(of: selection) { _, ids in selectionChanged(ids) }
        // Select ended (Done, or a paper opened): the paper being read is the one selected again. (After
        // the list has left editing: it clears its selection as it does.)
        .onChange(of: editMode) { _, m in
            guard m != .active else { return }
            DispatchQueue.main.async {
                guard editMode != .active, sizeClass != .compact || compactColumn == .detail else { return }
                if let reading, selection != [reading] { selection = [reading] }
            }
        }
        // a narrow window back at the list: nothing selected, so the paper read before opens again with a tap
        .onChange(of: compactColumn) { _, c in if sizeClass == .compact, c != .detail, editMode != .active { selection = [] } }
        .onChange(of: sizeClass) { _, c in if c == .compact, reading != nil { compactColumn = .detail } }
        // the menu bar's commands for this window's library (SceneCommands.swift)
        .onAppear { commands?.library = libraryActions }
        .onChange(of: menuState) { commands?.library = libraryActions }
        .environment(\.readerMarksReadAfter, Self.marksReadAfter)
        .onReceive(MorningNotice.shared.$openForYou) { open in
            // the morning notification was tapped
            guard open else { return }
            MorningNotice.shared.openForYou = false
            model.source = .alerts
            if columns == .detailOnly { withAnimation { columns = narrow ? .doubleColumn : .all } }
        }
        .environment(\.showInLibrary) { id in open(id, reveal: true) }
        .onAppear {
            guard !opened else { return }
            opened = true
            // the widget that launched the app comes first; otherwise the paper you were reading
            // when iOS closed Lunta in the background
            // (iPad: this window's own paper, when iPadOS brings it back; a new window opens none)
            if let id = OpenFromOutside.shared.paperID { OpenFromOutside.shared.take(id, model, here: scene) { open($0) } }
            else if !restoredPaper.isEmpty { if model.paper(restoredPaper) != nil { reading = restoredPaper } }
            else if let id = OpenReader.pending, model.paper(id) != nil, UIApplication.shared.connectedScenes.count <= 1 { reading = id }
        }
        #if DEBUG
        .task { await debugLaunch() }
        // UI tests: ⌃⌥⌘C makes the window narrow (compact width, as in Split View) and wide again, for
        // ResizeTests; the simulator can't resize a window from a test
        .background {
            Button("Narrow Window") { SceneRouter.shared.toggleCompact(scene) }
                .keyboardShortcut("c", modifiers: [.command, .option, .control])
                .opacity(0).allowsHitTesting(false).accessibilityHidden(true).accessibilityIdentifier("uitest.ignore")
        }
        #endif
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 0) {
                // a paper being read aloud, its reader left: Now Playing (readers show their own)
                if nowPlaying.readersShown == 0 { NowPlayingBar() }
                if let s = model.status {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text(s).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                    }
                    .padding(.horizontal).padding(.vertical, 8)
                    .frame(maxWidth: .infinity)
                    .background(.bar)
                }
            }
        }
        .alert("Add Paper", isPresented: $adding) {
            TextField("DOI, PMCID or link (web pages too)", text: $input)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
            Button("Add") {
                let i = input; input = ""
                Task { if let id = await model.startAdd(i) { open(id) } }
            }
            Button("Cancel", role: .cancel) { input = "" }
        }
        .alert("Lunta", isPresented: model.errorShown(in: scene)) {
            Button("OK") { model.errorMessage = nil }
        } message: { Text(model.errorMessage ?? "") }
        .sheet(item: $organizing) { t in OrganizeView(ids: [t.id]).environmentObject(model).environment(\.libraryUndo, libraryUndo) }
        .sheet(item: $organizingIDs) { t in OrganizeView(ids: t.ids).environmentObject(model).environment(\.libraryUndo, libraryUndo) }
        .sheet(item: $editingDetails) { t in MetadataEditor(paperID: t.id).environmentObject(model).environment(\.libraryUndo, libraryUndo) }
        .sheet(item: $sharing) { t in
            ScrollView { SharePanel(ids: [t.id]) }.environmentObject(model).presentationDetents([.medium, .large])
        }
        .sheet(item: $sharingIDs) { t in
            ScrollView { SharePanel(ids: t.ids) }.environmentObject(model).presentationDetents([.medium, .large])
        }
        .namePrompt($prompt)
    }

    // MARK: - Papers

    private var papersColumn: some View {
        Group {
            if model.source == .discover { DiscoverListIOS() }
            else if model.source == .alerts { WatchInbox(selection: .constant(nil)).listStyle(.insetGrouped) }
            else { paperList }
        }
        .navigationTitle(model.sourceTitle)
        .navigationBarTitleDisplayMode(.inline)
        .modifier(LibrarySearch(enabled: model.source != .alerts))
        .searchFocused($searching)
        .onSubmit(of: .search) { if model.source == .discover { Task { await model.discover(model.query) } } }
        .toolbar {
            if model.source != .alerts && model.source != .discover {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Picker("Sort", selection: $model.sort) {
                            Text("Recently added").tag(SortKey.added)
                            Text("Year").tag(SortKey.year)
                            Text("Title").tag(SortKey.title)
                            Text("First author").tag(SortKey.firstAuthor)
                        }
                    } label: { Image(systemName: "arrow.up.arrow.down") }
                }
                ToolbarItem(placement: .topBarTrailing) { ListMoreMenu() }
            }
            // (⌘J, ⌘N, ⇧⌘I, ⌘F / ⌥⌘F: the menu bar's commands, SceneCommands.swift)
            ToolbarItem(placement: .topBarTrailing) {
                Button { asking.toggle() } label: { Label("Ask", systemImage: "sparkles") }
            }
            ToolbarItem(placement: .topBarTrailing) { AddMenu(adding: $adding) }
            // Select: tick papers by touch for the bar's actions (with a pointer, ⌘- and ⇧-click)
            if listShown {
                ToolbarItem(placement: .topBarLeading) {
                    Button(editMode == .active ? "Done" : "Select") { toggleSelecting() }
                        .accessibilityIdentifier("library.select")
                }
            }
            if editMode == .active {
                ToolbarItemGroup(placement: .bottomBar) { selectBar }
            }
        }
        // PDFs dragged in from Files or another app
        .onDrop(of: [.pdf, .fileURL], isTargeted: $dropping) { providers in
            Task {
                let urls = await Self.pdfURLs(providers)
                guard !urls.isEmpty else { model.errorMessage = "Only PDF files can be dropped here."; return }
                let out = await model.addPDFs(urls)
                if let id = out.first(where: { $0.paperID != nil })?.paperID { open(id, reveal: true) }
            }
            return true
        }
        .overlay {
            if dropping {
                RoundedRectangle(cornerRadius: 16)
                    .strokeBorder(Color.luntaTeal, style: StrokeStyle(lineWidth: 3, dash: [8, 6]))
                    .background(Color.luntaTeal.opacity(0.08), in: RoundedRectangle(cornerRadius: 16))
                    .overlay { Label("Add PDF to Lunta", systemImage: "doc.badge.plus").font(.headline).foregroundStyle(Color.luntaTeal) }
                    .padding(10)
                    .allowsHitTesting(false)
            }
        }
        .animation(.easeOut(duration: 0.18), value: dropping)
        .followsMovedPaper($reading)   // a paper just added that was in the library already
        .followsMovedPapers($selection)
    }

    private var paperList: some View {
        ScrollViewReader { proxy in
            List(selection: $selection) {
                ForEach(model.papers) { p in
                    PaperRow(paper: p, snippet: model.snippets[p.id], updates: model.paperUpdates[p.id], inDrive: model.inDrive(p.id), preparing: model.preparing[p.id], problem: model.addProblems[p.id])
                        .tag(p.id)
                        .id(p.id)
                        .listRowBackground(reveal == p.id ? Color.luntaTeal.opacity(0.18) : nil)
                        .modifier(PaperRowActions(paper: p, deleting: $deleting, organizing: $organizing, sharing: $sharing, prompt: $prompt, menu: false))
                }
                if !model.query.trimmingCharacters(in: .whitespaces).isEmpty {
                    Button { model.searchBeyondLibrary() } label: {
                        Label("Search beyond your library for “\(model.query)”", systemImage: "globe.europe.africa")
                            .foregroundStyle(Color.luntaTeal)
                    }
                }
            }
            .listStyle(.plain)
            .tint(.luntaTealFill)   // the selected row: white on teal, dark mode too
            .environment(\.editMode, $editMode)
            // a secondary click or a long press: the menu for the papers selected (or the one under it)
            .contextMenu(forSelectionType: String.self) { ids in
                PaperMenuItems(ids: model.papers.map(\.id).filter(ids.contains), prompt: $prompt,
                               organize: { organizingIDs = PaperIDs(ids: $0) }, share: { sharingIDs = PaperIDs(ids: $0) },
                               delete: { deletingIDs = $0 })
            }
            .modifier(DeletePapersConfirm(ids: $deletingIDs) { gone in selection.subtract(gone) })
            .refreshable { model.refresh() }
            .modifier(DeletePaperConfirm(paper: $deleting))
            .onChange(of: model.papers.map(\.id)) { _, ids in
                // a deleted paper leaves the reader and the selection
                if let id = reading, model.paper(id) == nil, !ids.contains(id) { reading = nil }
                let gone = selection.filter { model.paper($0) == nil }
                if !gone.isEmpty { selection.subtract(gone) }
            }
            .task(id: reveal) {
                guard let id = reveal else { return }
                for _ in 0..<20 where !model.papers.contains(where: { $0.id == id }) {
                    try? await Task.sleep(for: .milliseconds(100))
                }
                try? await Task.sleep(for: .milliseconds(200))
                withAnimation { proxy.scrollTo(id, anchor: .center) }
                try? await Task.sleep(for: .seconds(2.5))
                withAnimation { if reveal == id { reveal = nil } }
            }
            .task(id: reading) {
                // keep the paper being read in view (arrow keys, Ask, a paper added)
                guard let id = reading, columns != .detailOnly else { return }
                try? await Task.sleep(for: .milliseconds(150))
                if model.papers.contains(where: { $0.id == id }) { proxy.scrollTo(id) }
            }
            .overlay {
                if model.papers.isEmpty {
                    if !model.query.isEmpty {
                        ContentUnavailableView.search(text: model.query)
                    } else if model.counts.all == 0 {
                        ContentUnavailableView("No papers yet", systemImage: "books.vertical",
                                               description: Text(EmptyLibraryText.text(model, otherwise: "Tap + to add a paper by DOI or link or to import your library from Zotero, Mendeley…, or drop a PDF here.")))
                    }
                }
            }
        }
    }

    // MARK: - Reader

    /// The detail column's placeholders: in portrait the list lies over the detail's left side
    /// (the split view's overlay), so they keep to the part beside it.
    /// The placeholder's room from the list lying over the detail (an iPad mini in portrait): only when the detail
    /// column is wide enough to keep the text readable beside it. On a 13-inch in portrait or a mid-size Stage Manager
    /// window the list sits beside the detail instead, and the inset squeezed the text to one letter per line.
    private var placeholderInset: CGFloat { narrow && columns != .detailOnly && detailWidth >= 380 + 320 ? 380 : 0 }

    @ViewBuilder private var detail: some View {
        if model.source == .alerts {
            ContentUnavailableView("New for You", systemImage: "sparkles",
                                   description: Text("Pick a paper to see what it's about and why it fits your research."))
                .padding(.leading, placeholderInset)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { detailWidth = $0 }
        } else if model.source == .discover {
            ContentUnavailableView("Discover New Papers", systemImage: "globe.europe.africa",
                                   description: Text("Search for papers beyond your library, then pick one."))
                .padding(.leading, placeholderInset)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { detailWidth = $0 }
        } else if let id = reading, model.paper(id) != nil {
            ReaderView(paperID: id)
                .id(id)
                .toolbar {
                    // (a narrow window shows one column: the reader is full screen already, Back returns)
                    if sizeClass != .compact { ToolbarItem(placement: .topBarLeading) {
                        // (⌃⌘F: the menu bar's View › Read Full Screen)
                        Button { toggleFullScreen() } label: {
                            Label(columns == .detailOnly ? "Show Library" : "Read Full Screen",
                                  systemImage: columns == .detailOnly ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right")
                        }
                    } }
                }
        } else {
            ContentUnavailableView("No paper selected", systemImage: "doc.text",
                                   description: Text("Pick a paper to read it here. Add papers with ⌘N, or drop PDFs on the list."))
                .padding(.leading, placeholderInset)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { detailWidth = $0 }
        }
    }

    // MARK: - Selection, Select and the menu bar

    /// A paper opened here is marked read once it has been open this long, or is touched (ReaderView):
    /// one passed on the way down the list with the arrow keys or clicks stays unread.
    static var marksReadAfter: Duration {
        #if DEBUG
        // (UI tests: -readDelay <seconds>, so a slow simulator's taps don't outlast it)
        if let s = UITestFixture.argument("-readDelay").flatMap(Double.init) { return .seconds(s) }
        #endif
        return .seconds(4)
    }

    /// The list of papers is showing (not New for You or Discover).
    private var listShown: Bool { model.source != .alerts && model.source != .discover }

    /// The list's selection changed: a click (or the arrow keys) on one paper opens it in the reader;
    /// ⌘- and ⇧-click pick papers for an action, and the paper being read stays.
    private func selectionChanged(_ ids: Set<String>) {
        commands?.selection = model.papers.map(\.id).filter(ids.contains)   // (in the list's order)
        guard editMode != .active, ids.count == 1, let id = ids.first, model.paper(id) != nil else { return }
        if id == reading {
            // a narrow window back at the list: the paper read before, again
            if sizeClass == .compact { compactColumn = .detail }
            return
        }
        if commands?.clickExtendsSelection == true, reading != nil { return }
        reading = id
    }

    private func toggleSelecting() {
        withAnimation {
            if editMode == .active {
                editMode = .inactive
            } else if listShown {
                editMode = .active
                selection = []
            }
        }
    }

    /// Select's bar: what can be done to the papers ticked.
    @ViewBuilder private var selectBar: some View {
        let ids = model.papers.map(\.id).filter(selection.contains)
        let ps = ids.compactMap { model.paper($0) }
        let allRead = !ps.isEmpty && ps.allSatisfy(\.read)
        let allStarred = !ps.isEmpty && ps.allSatisfy(\.starred)
        Button(allRead ? "Mark as Unread" : "Mark as Read", systemImage: allRead ? "circle" : "checkmark.circle") {
            model.setRead(ids, !allRead, undo: libraryUndo)
        }
        .disabled(ids.isEmpty)
        .accessibilityIdentifier("library.select.read")
        Button(allStarred ? "Unstar" : "Star", systemImage: allStarred ? "star.slash" : "star") { model.setStarred(ids, !allStarred, undo: libraryUndo) }
            .disabled(ids.isEmpty)
        Button("Folders & Tags…", systemImage: "folder") { organizingIDs = PaperIDs(ids: ids) }
            .disabled(ids.isEmpty)
        Spacer()
        Text(ids.isEmpty ? "Select Papers" : ids.count == 1 ? "1 Paper" : "\(ids.count) Papers")
            .font(.subheadline.weight(.medium)).monospacedDigit()
            .lineLimit(1).fixedSize()
            .accessibilityIdentifier("library.selectCount")
        Spacer()
        Menu {
            Button(ids.count == model.papers.count ? "Deselect All" : "Select All", systemImage: "checklist") {
                selection = ids.count == model.papers.count ? [] : Set(model.papers.map(\.id))
            }
            if !ids.isEmpty {
                Divider()
                PaperMenuItems(ids: ids, prompt: $prompt, organize: { organizingIDs = PaperIDs(ids: $0) },
                               share: { sharingIDs = PaperIDs(ids: $0) }, delete: { deletingIDs = $0 })
            }
        } label: { Label("More", systemImage: "ellipsis.circle") }
        Button("Delete", systemImage: "trash", role: .destructive) { deletingIDs = ids }
            .disabled(ids.isEmpty)
            .tint(.red)
    }

    /// What the menu bar's commands can do in this window's library (SceneCommands.swift).
    private var libraryActions: LibraryActions {
        LibraryActions(search: { searchLibrary() }, add: { adding = true }, ask: { asking.toggle() },
                       toggleFullScreen: sizeClass == .compact ? nil : { toggleFullScreen() }, fullScreen: columns == .detailOnly,
                       toggleSelecting: { toggleSelecting() }, selecting: editMode == .active,
                       open: { open($0) }, organize: { organizingIDs = PaperIDs(ids: $0) },
                       editDetails: { editingDetails = ShareTargetIOS(id: $0) },
                       share: { sharingIDs = PaperIDs(ids: $0) }, delete: { deletingIDs = $0 })
    }

    private struct MenuState: Equatable { var fullScreen: Bool, compact: Bool, selecting: Bool }
    private var menuState: MenuState { MenuState(fullScreen: columns == .detailOnly, compact: sizeClass == .compact, selecting: editMode == .active) }

    /// Search Library (⌘F, or ⌥⌘F with a paper open): the search field, the list shown for it.
    private func searchLibrary() {
        if columns == .detailOnly { withAnimation { columns = narrow ? .doubleColumn : .all } }
        if sizeClass == .compact { compactColumn = .content }
        searching = true
    }

    private func toggleFullScreen() {
        withAnimation { columns = columns == .detailOnly ? (narrow ? .doubleColumn : .all) : .detailOnly }
    }

    /// Opens a paper in the reader, from All Papers if it isn't in the place being shown.
    private func open(_ id: String, reveal r: Bool = false) {
        if model.source == .discover || model.source == .alerts || !model.papers.contains(where: { $0.id == id }) {
            model.query = ""
            model.source = .all
        }
        if editMode == .active { editMode = .inactive }
        selection = [id]
        reading = id
        if r { reveal = id }
        // portrait: the list lies over the reader, its left half hidden; a paper opened from
        // elsewhere (Add Paper, Read in New for You, Ask) is shown whole (a tap on a row does the same)
        else if narrow && columns != .detailOnly { withAnimation { columns = .detailOnly } }
    }

    #if DEBUG
    /// Simulator testing: -openPaper <id>, -searchLibrary <query>, -openFirstPaper, -openForYou, -fullScreen, -allColumns.
    private func debugLaunch() async {
        let args = ProcessInfo.processInfo.arguments
        if args.contains("-openForYou") {
            try? await Task.sleep(for: .milliseconds(600))
            model.source = .alerts
            return
        }
        var id: String?
        if let i = args.firstIndex(of: "-openPaper"), args.indices.contains(i + 1) {   // (UI tests: fx:<key>)
            let wanted = UITestFixture.resolve(args[i + 1])
            for _ in 0..<40 where model.paper(wanted) == nil { try? await Task.sleep(for: .milliseconds(250)) }
            id = wanted
        } else if let i = args.firstIndex(of: "-searchLibrary"), args.indices.contains(i + 1) {   // a library search, then its first paper
            try? await Task.sleep(for: .milliseconds(800))
            model.query = args[i + 1]
            for _ in 0..<40 where model.snippets.isEmpty { try? await Task.sleep(for: .milliseconds(250)) }
            id = model.papers.first?.id
        } else if args.contains("-openFirstPaper") {
            for _ in 0..<40 where model.papers.isEmpty { try? await Task.sleep(for: .milliseconds(250)) }
            id = model.papers.first?.id
        }
        if let id { selection = [id]; reading = id }
        if args.contains("-fullScreen") {
            // (again after the split view has settled: in portrait the list came back over the paper)
            for wait in [300, 1000] { try? await Task.sleep(for: .milliseconds(wait)); columns = .detailOnly }
        }
        if args.contains("-allColumns") { try? await Task.sleep(for: .milliseconds(300)); columns = .all }
    }
    #endif

    /// The PDFs among dropped items, as local files Lunta can read.
    static func pdfURLs(_ providers: [NSItemProvider]) async -> [URL] {
        var out: [URL] = []
        for p in providers {
            let type = p.hasItemConformingToTypeIdentifier(UTType.pdf.identifier) ? UTType.pdf
                : p.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) ? UTType.fileURL : nil
            guard let type else { continue }
            // the file is only there while the callback runs: copy it out
            let copy: URL? = await withCheckedContinuation { c in
                _ = p.loadFileRepresentation(forTypeIdentifier: type.identifier) { u, _ in
                    guard let u, type == .pdf || u.pathExtension.lowercased() == "pdf" else { c.resume(returning: nil); return }
                    let name = p.suggestedName.map { $0.hasSuffix(".pdf") ? $0 : $0 + ".pdf" } ?? u.lastPathComponent
                    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("drop-\(UUID().uuidString)")
                    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                    let dest = dir.appendingPathComponent(name)
                    c.resume(returning: (try? FileManager.default.copyItem(at: u, to: dest)) != nil ? dest : nil)
                }
            }
            if let copy { out.append(copy) }
        }
        return out
    }
}
