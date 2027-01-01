import SwiftUI
import LuntaCore
import UniformTypeIdentifiers

struct LibraryWindow: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.openWindow) private var openWindow
    @State private var selection = Set<String>()
    @State private var discoverSelection: String?
    @State private var trashSelection = Set<String>()
    @State private var addingPaper = false
    @State private var importingZotero = false
    @State private var asking = false
    @State private var dropping = false
    @State private var editing: EditTarget?
    @State private var proposalRequest: ProposalRequest?
    @StateObject private var ask = AskEngine(scope: .library)

    /// A proposal an agent asked the user to review (lunta://proposal?id=…).
    struct ProposalRequest: Identifiable { let id: String }

    /// The browser extension's Open: the paper selected in the library and opened in its window.
    private func openFromExtension(_ id: String) {
        guard model.paper(id) != nil else { return }
        NSApp.activate(ignoringOtherApps: true)
        model.query = ""
        model.source = .all
        selection = [id]
        openWindow(value: id)
    }

    var body: some View {
        NavigationSplitView {
            Sidebar()
                .navigationSplitViewColumnWidth(min: 180, ideal: 210)
        } content: {
            // a paper being read aloud: its Now Playing bar under the list (not a safeAreaInset, which
            // stops rows being dragged; not in the table, whose row heights are fragile)
            VStack(spacing: 0) {
                Group {
                    if model.source == .discover {
                        DiscoverList(selection: $discoverSelection)
                    } else if model.source == .alerts {
                        WatchInbox(selection: $discoverSelection)
                    } else if model.source == .trash {
                        RecentlyDeletedList(selection: $trashSelection)
                    } else if model.source == .review {
                        ReviewScreen()
                    } else {
                        VStack(spacing: 0) {
                            PreparingSearchNote()
                            PaperTable(selection: $selection)
                        }
                    }
                }
                .frame(maxHeight: .infinity)
                NowPlayingBar()
            }
            .navigationSplitViewColumnWidth(min: 420, ideal: 560)
        } detail: {
            Group {
                if model.source == .trash {
                    TrashDetail(selection: $trashSelection)
                } else if model.source == .review {
                    ContentUnavailableView("Review", systemImage: "arrow.triangle.2.circlepath",
                                           description: Text("Read each highlight again, then Keep it to see it later or say you're done with it. Open in Paper shows it where you made it."))
                } else if model.source == .alerts {
                    if let id = discoverSelection, let f = WatchCenter.shared.finds.first(where: { $0.id == id }) {
                        DiscoverDetail(hit: f.hit)
                    } else if let id = discoverSelection, id.hasPrefix("hl:"), let p = HighlightsCenter.shared.paper(String(id.dropFirst(3))) {
                        DiscoverDetail(hit: p.hit)
                    } else if let id = discoverSelection, id.hasPrefix("sf:"), let p = SiteFeedsCenter.shared.item(String(id.dropFirst(3))), p.isPaper {
                        DiscoverDetail(hit: p.hit)
                    } else if let id = discoverSelection, id.hasPrefix("as:"), let p = AcrossCenter.shared.paper(String(id.dropFirst(3))) {
                        DiscoverDetail(hit: p.hit)
                    } else if let id = discoverSelection, id.hasPrefix("fl:"), let p = FromLibraryCenter.shared.paper(String(id.dropFirst(3))) {
                        DiscoverDetail(hit: p.hit)
                    } else {
                        ContentUnavailableView("New for You", systemImage: "sparkles",
                                               description: Text("Papers picked for your research appear here."))
                    }
                } else if model.source == .discover {
                    if let id = discoverSelection, let hit = model.discoverResults.first(where: { $0.id == id }) {
                        DiscoverDetail(hit: hit)
                    } else {
                        ContentUnavailableView("Find new papers", systemImage: "globe",
                                               description: Text("Search above to explore papers beyond your library."))
                    }
                } else if selection.count == 1, let id = selection.first, let p = model.paper(id) {
                    PaperDetail(paper: p)
                } else if selection.count > 1 {
                    MultiSelection(ids: Array(selection))
                } else {
                    ContentUnavailableView("No paper selected", systemImage: "doc.text",
                                           description: Text("Add papers with ⇧⌘N, import your Zotero library with File › Import from Zotero…, or import from Mendeley, ReadCube or EndNote with ⇧⌘I."))
                }
            }
            // never narrower than the toolbar's search field above it, and a solid edge under the
            // toolbar: on macOS 26 the content otherwise slides under the floating search field
            .navigationSplitViewColumnWidth(min: 340, ideal: 460)
            .hardTopScrollEdge()
            .inspector(isPresented: $asking) {
                AssistantPanel(engine: ask, onPaper: { id in
                    if model.source == .discover { model.source = .all }
                    selection = [id]
                    openWindow(value: id)
                })
                .inspectorColumnWidth(min: 300, ideal: 380, max: 560)
            }
        }
        .searchable(text: $model.query, placement: .toolbar,
                    prompt: model.source == .discover ? "Search new papers (OpenAlex) — press Return" : "Search your library: titles, authors, full text, notes")
        .modifier(RecentSearchSuggestions())
        .onSubmit(of: .search) {
            if model.source == .discover { Task { await model.discover(model.query) } }
            else { RecentSearches.shared.remember(model.query) }
        }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button { addingPaper = true } label: { Label("Add Paper", systemImage: "plus") }
            }
            ToolbarItem(placement: .primaryAction) {
                Button { asking.toggle() } label: { Label("Ask", systemImage: "sparkles") }
                    .help("Ask your library (Apple Intelligence)")
                    .keyboardShortcut("j", modifiers: .command)
            }
        }
        .environment(\.showInLibrary) { id in
            model.query = ""
            model.source = .all
            selection = [id]
        }
        // not safeAreaInset: an inset on the window (or the table) stops rows being dragged out of
        // the paper table onto sidebar folders (SwiftUI on macOS 26)
        .overlay(alignment: .bottom) { StatusBar() }
        .sheet(isPresented: $addingPaper) {
            // in the list at once (its details, PDF and reading view on their way), selected there
            AddPaperSheet { id in
                if !model.papers.contains(where: { $0.id == id }) { model.query = ""; model.source = .all }
                selection = [id]
            }
        }
        .sheet(isPresented: $importingZotero) { ZoteroImportSheet().environmentObject(model) }   // File › Import from Zotero… (ZoteroImport.swift)
        .sheet(item: $model.bibImport) { r in
            BibImportReportView(result: r) { BibFiles.shared.choose(source: r.folderID, name: r.folder, model: model) }
        }
        .referenceChecks()   // Check a Reference List, retractions, published versions (Checks.swift)
        .outlineSheet()   // Outline from Highlights (Outline.swift)
        .figuresSheet()   // Figures and Find by Figure (FigureSearch.swift)
        .missingPapersSheet()   // a folder's Find Missing Papers… (ConnectedPapers.swift)
        .citationMapSheet()   // a paper's Citation Map… (CitationMap.swift)
        .selectedPublicationsSheet()   // Selected Publications (SelectedPublications.swift)
        .modifier(EditSheet(editing: $editing))
        .followsMovedPapers($selection)   // a paper just added that was in the library already
        .onReceive(NotificationCenter.default.publisher(for: .luntaAddPaper)) { _ in addingPaper = true }
        .onReceive(NotificationCenter.default.publisher(for: .luntaImportZotero)) { _ in importingZotero = true }
        .onReceive(NotificationCenter.default.publisher(for: .luntaAskCompare)) { n in
            guard let ids = n.object as? [String] else { return }
            asking = true
            if ask.busy { return }
            ask.compare(ids)
        }
        .onReceive(NotificationCenter.default.publisher(for: .luntaAskFolder)) { n in
            guard let id = n.object as? String, let c = model.collections.first(where: { $0.id == id }) else { return }
            let ids = model.lib.papers(filter: PaperFilter(collection: id, tag: nil, starredOnly: false, unreadOnly: false), sort: .added).map(\.id)
            asking = true
            if ask.busy { return }
            ask.overview(ids, name: c.name)
        }
        .task { AppAppearance.apply() }
        #if DEBUG
        // UI checks: `-uiTestFixture <folder> -openPaper fx:<key> [-openMode pdf]` opens a fixture paper's reader
        .task {
            guard LibraryModel.uiTesting, let key = UITestFixture.argument("-openPaper") else { return }
            try? await Task.sleep(for: .seconds(2))
            let id = UITestFixture.resolve(key)
            ReaderWindow.open(id, mode: UITestFixture.argument("-openMode") == "pdf" ? .pdf : .reading, openWindow)
        }
        #endif
        .checksSafariExtension()
        .task {
            // the citation card in a reader: open the cited paper if it's in the library, else add
            // it and stay where one is reading (the add goes on in the background, its row in the
            // library saying how far it is)
            ExternalLinks.onLunta = { [model] url, web in
                Task { @MainActor [weak web] in
                    let r = await model.paperForCitation(url)
                    web?.citationDone(r.label, for: url)
                    if let id = r.id, r.label == LibraryModel.inLibraryLabel { openWindow(value: id) }
                }
            }
        }
        .onOpenURL { url in handleOpenURL(url) }
        // the extension's Open, through Lunta's local endpoint (no lunta:// link for Safari to ask about)
        .onReceive(NotificationCenter.default.publisher(for: .luntaOpenPaper)) { n in
            if let id = n.object as? String { openFromExtension(id) }
        }
        // a Spotlight result, Handoff from the iPhone or iPad, Shortcuts' Open Paper (PaperActivity.swift):
        // one that launched Lunta is waiting, and is handed over as this subscribes
        .onReceive(PaperRequests.shared.$paperID.compactMap { $0 }) { id in
            PaperRequests.shared.take(id, model) { openFromExtension($0) }
        }
        .onDrop(of: [.pdf, .fileURL], isTargeted: $dropping) { providers in
            let privately = NSEvent.modifierFlags.contains(.option)
            Task {
                let urls = await Self.pdfURLs(providers)
                guard !urls.isEmpty else { model.errorMessage = "Only PDF files can be dropped here."; return }
                let out = await model.addPDFs(urls, privately: privately)
                if let id = out.first(where: { $0.paperID != nil })?.paperID {
                    model.query = ""
                    if model.source == .discover { model.source = .all }
                    selection = [id]
                }
            }
            return true
        }
        .overlay { if dropping { DropHint().allowsHitTesting(false) } }
        .overlay(alignment: .bottomTrailing) {
            if !model.addOutcomes.isEmpty {
                AddedCard(selection: $selection).padding(.trailing, 16).padding(.bottom, 40)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        // the Added card's Replace PDF… (asked here: the card closes by itself)
        .modifier(ReplacePDFConfirm(pending: $model.replacePDFRequest))
        .animation(.easeOut(duration: 0.18), value: dropping)
        .animation(.spring(duration: 0.3), value: model.addOutcomes)
        .alert("Lunta", isPresented: Binding(get: { model.errorMessage != nil }, set: { if !$0 { model.errorMessage = nil } })) {
            Button("OK") { model.errorMessage = nil }
        } message: { Text(model.errorMessage ?? "") }
        .modifier(LibraryRemakeAlert())
        // Import Highlights… on the Added card: the PDF's highlights from another app, to choose from
        .sheet(item: $model.pdfMarksRequest) { r in ImportPDFMarksSheet(paperID: r.paperID).environmentObject(model) }
        .sheet(item: $proposalRequest) { r in AgentProposalSheet(proposalID: r.id).environmentObject(model) }
        .tint(.luntaTeal)
    }

    /// A lunta:// link opened in Lunta (a function of its own: inline, the compiler couldn't type-check it in time).
    private func handleOpenURL(_ url: URL) {
        // lunta://styrman-paired?code=…: Styrman allowed the Agent panel (StyrmanClient.swift)
        if StyrmanClient.shared.handleCallback(url) { openWindow(id: "agent"); return }
        // lunta://open?id=<paper id>  (from the browser extension), &highlight=<annotation id> (a summary's citation),
        // &find=<words> (Check Citations: the passage)
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        // lunta://proposal?id=<id>: changes an AI agent proposes (propose_changes), to apply or reject
        if url.host == "proposal", let id = items.first(where: { $0.name == "id" })?.value, !id.isEmpty {
            proposalRequest = ProposalRequest(id: id)
        }
        if url.host == "open", let id = items.first(where: { $0.name == "id" })?.value {
            if let h = items.first(where: { $0.name == "highlight" })?.value, !h.isEmpty { HighlightJump.request(paper: id, annotation: h) }
            // &find=<words>: a passage (Check Citations' evidence), found in the reader
            if let f = items.first(where: { $0.name == "find" })?.value, !f.isEmpty { HighlightJump.request(paper: id, find: String(f.prefix(200))) }
            openFromExtension(id)
        }
        // lunta://organize/<proposal id>: an agent's proposal to organize papers (lunta-mcp's propose_categories)
        if url.host == "organize", let id = url.pathComponents.dropFirst().first, !id.isEmpty {
            CategorizeUI.shared.openProposal(id)
        }
    }

    static func pdfURLs(_ providers: [NSItemProvider]) async -> [URL] {
        var out: [URL] = []
        for p in providers {
            if p.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier),
               let item = try? await p.loadItem(forTypeIdentifier: UTType.fileURL.identifier) {
                // depending on the macOS version and the source app this is a URL, Data or a string
                let url: URL? = (item as? URL) ?? (item as? Data).flatMap { URL(dataRepresentation: $0, relativeTo: nil) }
                    ?? (item as? String).flatMap { URL(string: $0) }
                if let url, url.pathExtension.lowercased() == "pdf" || (try? url.resourceValues(forKeys: [.contentTypeKey]))?.contentType?.conforms(to: .pdf) == true {
                    out.append(url)
                    continue
                }
            }
            if p.hasItemConformingToTypeIdentifier(UTType.pdf.identifier) {
                // a PDF without a file URL (e.g. dragged out of a browser or Mail): copy it out
                let copy: URL? = await withCheckedContinuation { c in
                    _ = p.loadFileRepresentation(forTypeIdentifier: UTType.pdf.identifier) { u, _ in
                        guard let u else { c.resume(returning: nil); return }
                        let dest = FileManager.default.temporaryDirectory.appendingPathComponent("drop-\(UUID().uuidString)-\(u.lastPathComponent)")
                        c.resume(returning: (try? FileManager.default.copyItem(at: u, to: dest)) != nil ? dest : nil)
                    }
                }
                if let copy { out.append(copy) }
            }
        }
        return out
    }
}


// MARK: - Sidebar

struct Sidebar: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var watches = WatchCenter.shared
    @State private var prompt: NameRequest?
    @State private var deleting: PaperCollection?
    @State private var editingSmart: SmartFolder?
    @State private var newSmart = false

    var body: some View {
        List(selection: Binding(get: { model.source }, set: { model.source = $0 ?? .all })) {
            Section("Library") {
                Label { BibLinkedName(name: "All Papers", source: BibFiles.allPapers) } icon: { Image(systemName: "books.vertical") }
                    .badge(model.counts.all).tag(SidebarItem.all)
                    .contextMenu {
                        Button("Organize Library…") { CategorizeUI.shared.openLibrary() }
                        Divider()
                        BibFileMenu(source: BibFiles.allPapers, name: "All Papers")
                    }
                // drop papers here to star them / put them on the Must Read list
                Label("Starred", systemImage: "star").badge(model.counts.starred).tag(SidebarItem.starred)
                    .modifier(SidebarDrop.Target { items in model.setStarred(SidebarDrop.paperIDs(items), true) })
                Label("Must Read", systemImage: "bookmark").badge(model.counts.mustRead).tag(SidebarItem.mustRead)
                    .modifier(SidebarDrop.Target { items in model.setMustRead(SidebarDrop.paperIDs(items), true) })
                Label("Unread", systemImage: "smallcircle.filled.circle").badge(model.counts.unread).tag(SidebarItem.unread)
                Label("Review", systemImage: "arrow.triangle.2.circlepath").badge(model.reviewCount).tag(SidebarItem.review)
                    .help("A few of your older highlights to read again each day")
                // only while it has papers (or is shown)
                if !model.trashed.isEmpty || model.source == .trash {
                    Label("Recently Deleted", systemImage: "trash").badge(model.trashed.count).tag(SidebarItem.trash)
                        .help("Deleted papers, kept until you delete them for good")
                }
            }
            // an agent's proposal to organize papers, waiting for a yes (Categorize.swift)
            AgentProposalsButton().buttonStyle(.plain).foregroundStyle(Color.luntaTeal)
            Section("Beyond your library") {
                Label("Discover New Papers", systemImage: "globe.europe.africa").tag(SidebarItem.discover)
                Label("New for You", systemImage: "bell.badge").badge(WatchCenter.shared.newCount).tag(SidebarItem.alerts)
            }
            Section {
                if model.collections.isEmpty {
                    Button { newFolder(parent: nil) } label: {
                        Label("New Folder…", systemImage: "folder.badge.plus").foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .help("Make a folder, then drag papers onto it")
                }
                OutlineGroup(model.folderTree, children: \.children) { node in
                    folderRow(node.folder)
                }
            } header: {
                HStack {
                    Text("Folders")
                    Spacer()
                    Button { newFolder(parent: nil) } label: { Image(systemName: "plus") }
                        .buttonStyle(.borderless).help("New Folder")
                }
            }
            Section {
                ForEach(model.smartFolders) { f in
                    Label(f.name, systemImage: "gearshape.2").tag(SidebarItem.smart(f.id))
                        .help(f.summary)
                        .contextMenu {
                            Button("Edit Smart Folder…") { editingSmart = f }
                            Button("Delete Smart Folder", role: .destructive) { model.deleteSmartFolder(f.id) }
                        }
                }
            } header: {
                HStack {
                    Text("Smart Folders")
                    Spacer()
                    Button { newSmart = true } label: { Image(systemName: "plus") }
                        .buttonStyle(.borderless).help("New Smart Folder")
                }
            }
            if !model.tags.isEmpty {
                Section("Tags") {
                    ForEach(model.tags, id: \.self) { t in
                        Label(t, systemImage: "tag").tag(SidebarItem.tag(t))
                            .modifier(SidebarDrop.Target { items in
                                let ids = SidebarDrop.paperIDs(items)
                                if !ids.isEmpty { model.setTag(ids, t, true) }
                            })
                            .contextMenu {
                                Button("Rename Tag…") {
                                    prompt = NameRequest(title: "Rename Tag", initial: t) { model.renameTag(t, $0) }
                                }
                                Button("Remove Tag from All Papers", role: .destructive) { model.deleteTag(t) }
                                Divider()
                                Button("Outline from Highlights…") { OutlineUI.shared.open(model.outlineIDs(tag: t), scope: "the tag “\(t)”") }
                                Button("Figures…") { FiguresUI.shared.open(model.outlineIDs(tag: t), scope: "the tag “\(t)”") }
                            }
                    }
                }
            }
            if LibraryStorage.stored == .googleDrive {
                // the library lives in Google Drive: how its sync is going (Library Storage has the details)
                Section {
                    DriveSidebarRow()
                }
            } else {
                // Also Sync with Google Drive: said only when its sign-in must be renewed
                BridgeSignInRow()
            }
        }
        .listStyle(.sidebar)
        // Organize…: groups to tag or file, an agent's proposal (Categorize.swift); here, not on the
        // window's long chain of modifiers
        .categorizeSheet()

        .namePrompt($prompt)
        .sheet(item: $editingSmart) { f in SmartFolderEditor(folder: f).environmentObject(model) }
        .sheet(isPresented: $newSmart) { SmartFolderEditor(folder: SmartFolder(), isNew: true).environmentObject(model) }
        .confirmationDialog("Delete “\(deleting?.name ?? "")”?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } })) {
            Button("Delete Folder", role: .destructive) { if let f = deleting { model.deleteFolder(f.id) }; deleting = nil }
        } message: { Text("Its subfolders are deleted too. The papers stay in your library.") }
        .onReceive(NotificationCenter.default.publisher(for: .luntaNewFolder)) { n in
            let ids = n.object as? [String] ?? []
            prompt = NameRequest(title: ids.isEmpty ? "New Folder" : "New Folder with \(ids.count) Paper\(ids.count == 1 ? "" : "s")", action: "Create") {
                model.newFolder($0, with: ids)
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: .luntaNewTag)) { n in
            let ids = n.object as? [String] ?? []
            prompt = NameRequest(title: "New Tag", message: "Added to \(ids.count) paper\(ids.count == 1 ? "" : "s").", action: "Add") {
                model.setTag(ids, $0, true)
            }
        }
    }

    private func folderRow(_ c: PaperCollection) -> some View {
        Label { BibLinkedName(name: c.name, source: c.id) } icon: { Image(systemName: "folder") }
            .badge(Int(c.paperCount)).tag(SidebarItem.collection(c.id))
            .onDrag { NSItemProvider(object: (LibraryModel.folderDragPrefix + c.id) as NSString) }
            .modifier(SidebarDrop.Target { items in
                for item in items where item.hasPrefix(LibraryModel.folderDragPrefix) {
                    let f = String(item.dropFirst(LibraryModel.folderDragPrefix.count))
                    if f != c.id { model.moveFolder(f, into: c.id) }
                }
                let ids = SidebarDrop.paperIDs(items)
                if !ids.isEmpty { model.setMembership(ids, collection: c.id, true) }
            })
            .contextMenu {
                Button("Summarize with Ask") { NotificationCenter.default.post(name: .luntaAskFolder, object: c.id) }
                Button("Outline from Highlights…") { OutlineUI.shared.open(model.outlineIDs(folder: c.id), scope: "“\(c.name)”") }
                Button("Figures…") { FiguresUI.shared.open(model.outlineIDs(folder: c.id), scope: "“\(c.name)”") }
                Button("Find Missing Papers…") { MissingPapersUI.shared.open(folder: c.id, name: c.name) }
                Button("Organize…") { CategorizeUI.shared.open(folder: c.id, name: c.name) }
                Divider()
                Button("New Subfolder…") { newFolder(parent: c) }
                Button("Rename…") {
                    prompt = NameRequest(title: "Rename Folder", initial: c.name) { model.renameFolder(c.id, $0) }
                }
                if c.parent != nil {
                    Button("Move to Top Level") { model.moveFolder(c.id, into: nil) }
                }
                Divider()
                BibFileMenu(source: c.id, name: c.name)
                Divider()
                Button("Delete Folder…", role: .destructive) { deleting = c }
            }
    }

    private func newFolder(parent: PaperCollection?) {
        prompt = NameRequest(title: parent.map { "New Folder inside “\($0.name)”" } ?? "New Folder", action: "Create") {
            model.newFolder($0, parent: parent?.id)
        }
    }
}

// MARK: - Paper list

struct PaperTable: View {
    @EnvironmentObject var model: LibraryModel
    @Binding var selection: Set<String>
    @Environment(\.openWindow) private var openWindow
    @State private var pendingPDF: PendingPDF?
    /// The column headers sort the list (every column with a name; none: newest added first).
    /// The core sorts; a second click on a header turns its order round (`model.sortReversed`).
    /// View › Sort By sets the same two, and the headers follow it.
    @State private var order: [KeyPathComparator<Paper>] = []
    /// Which columns are shown, in what order and how wide: the user's, kept for every window.
    /// Title and the status column at the start are always shown.
    @AppStorage("libraryColumns") private var columns = TableColumnCustomization<Paper>()

    private var rows: [Paper] { model.sortReversed ? model.papers.reversed() : model.papers }

    private func sortKey(_ o: [KeyPathComparator<Paper>]) -> SortKey {
        switch o.first?.keyPath {
        case \Paper.meta.title: return .title
        case \Paper.meta.authorLine: return .firstAuthor
        case \Paper.meta.year: return .year
        case \Paper.meta.journal: return .journal
        case \Paper.citeKey: return .citeKey
        case \Paper.annotationCount: return .highlights
        case \Paper.statusRank: return .status
        default: return .added
        }
    }

    /// The header's sort for a key: forward is the core's order, reverse turned round.
    private func comparator(_ k: SortKey, reversed: Bool) -> KeyPathComparator<Paper> {
        let o: SortOrder = reversed ? .reverse : .forward
        switch k {
        case .title: return KeyPathComparator(\Paper.meta.title, order: o)
        case .firstAuthor: return KeyPathComparator(\Paper.meta.authorLine, order: o)
        case .year: return KeyPathComparator(\Paper.meta.year, order: o)
        case .journal: return KeyPathComparator(\Paper.meta.journal, order: o)
        case .citeKey: return KeyPathComparator(\Paper.citeKey, order: o)
        case .highlights: return KeyPathComparator(\Paper.annotationCount, order: o)
        case .status: return KeyPathComparator(\Paper.statusRank, order: o)
        case .added: return KeyPathComparator(\Paper.added, order: o)
        }
    }

    /// The headers show the model's sort (after View › Sort By, or in a new window).
    private func showModelSort() {
        let want = comparator(model.sort, reversed: model.sortReversed)
        if order.first != want { order = [want] }
    }

    var body: some View {
        // the search-beyond bar sits under the table, not in a safeAreaInset (which stops dragging rows)
        VStack(spacing: 0) {
            table
            SafariExtensionBar()   // when the Lunta extension is off in Safari (under the table, as below)
            if !model.query.trimmingCharacters(in: .whitespaces).isEmpty {
                Button { model.searchBeyondLibrary() } label: {
                    Label("Search beyond your library for “\(model.query)”", systemImage: "globe.europe.africa")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered).tint(.luntaTeal).controlSize(.large)
                .padding(10)
                .background(.bar)
            }
        }
    }

    /// What decides the rows' heights (a new paper's details arrive after its row is first drawn).
    private var rowContentKey: Int {
        var h = Hasher()
        for p in model.papers {
            h.combine(p.id); h.combine(p.meta.title); h.combine(p.meta.journal.isEmpty); h.combine(p.read)
            h.combine(model.snippets[p.id]?.isEmpty ?? true)
        }
        return h.finalize()
    }

    private var table: some View {
        Table(of: Paper.self, selection: $selection, sortOrder: $order, columnCustomization: $columns) {
            TableColumn("") { p in
                VStack(spacing: 3) {
                    if p.mustRead {
                        Image(systemName: "bookmark.fill").font(.caption).foregroundStyle(Color.luntaTeal).help("Must Read")
                    }
                    if p.keepFromAi {
                        Image(systemName: "lock.fill").font(.caption).foregroundStyle(.secondary).help("Kept Away from AI")
                    }
                    if p.starred {
                        Image(systemName: "star.fill").font(.caption).foregroundStyle(Color.luntaCopper)
                    } else if !p.read && !p.mustRead {
                        Circle().fill(Color.luntaTeal).frame(width: 7, height: 7)
                    }
                }
                .frame(maxWidth: .infinity)
            }
            .width(18)
            .customizationID("status-icons")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("Title", value: \.meta.title) { p in
                PaperTitleCell(title: p.meta.title.isEmpty ? "Untitled" : p.meta.title, bold: !p.read,
                               searching: !model.query.isEmpty, snippet: model.snippets[p.id] ?? "",
                               // just added: what is being done for it, in the journal's place until it's in
                               journal: model.preparing[p.id] ?? (model.addProblems[p.id] != nil ? "Details not found: select it to retry" : p.meta.journal))
            }
            .width(min: 240, ideal: 380)
            // the rows' height is measured from the title cell (TableRowHeights), so it stays
            .customizationID("title")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("Authors", value: \.meta.authorLine) { p in Text(p.meta.authorLine).lineLimit(1).foregroundStyle(.secondary) }
                .width(min: 90, ideal: 140)
                .customizationID("authors")
            // the journal is also under the title; as a column, to sort by it or read it at a glance
            TableColumn("Journal", value: \.meta.journal) { p in Text(p.meta.journal).lineLimit(1).foregroundStyle(.secondary) }
                .width(min: 80, ideal: 150)
                .customizationID("journal")
                .defaultVisibility(.hidden)
            TableColumn("Year", value: \.meta.year) { p in Text(p.meta.year).monospacedDigit().foregroundStyle(.secondary) }
                .width(42)
                .customizationID("year")
            TableColumn("Added", value: \.added) { p in
                Text(Date(timeIntervalSince1970: TimeInterval(p.added) / 1000), format: .dateTime.year().month(.abbreviated).day())
                    .monospacedDigit().lineLimit(1).foregroundStyle(.secondary)
            }
            .width(min: 70, ideal: 86)
            .customizationID("added")
            TableColumn("Cite Key", value: \.citeKey) { p in
                Text(p.citeKey).font(.callout.monospaced()).lineLimit(1).foregroundStyle(.secondary).textSelection(.enabled)
            }
            .width(min: 80, ideal: 130)
            .customizationID("cite-key")
            .defaultVisibility(.hidden)
            TableColumn("Highlights", value: \.annotationCount) { p in
                Text(p.annotationCount > 0 ? "\(p.annotationCount)" : "").monospacedDigit().foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 40, ideal: 64)
            .customizationID("highlights")
            .defaultVisibility(.hidden)
            TableColumn("Status", value: \.statusRank) { p in Text(p.statusName).lineLimit(1).foregroundStyle(.secondary) }
                .width(min: 50, ideal: 76)
                .customizationID("read-status")
                .defaultVisibility(.hidden)
            TableColumn("") { p in
                HStack(spacing: 4) {
                    UpdatesPill(updates: model.paperUpdates[p.id])
                    let drive = model.inDrive(p.id)
                    if p.hasEpub {
                        Pill(text: "", icon: drive.contains(.epub) ? PaperRowCloud.icon : "book", color: .luntaTeal)
                            .help(drive.contains(.epub) ? "Has a reading view, in Google Drive (downloaded when you open it)" : "Has a reading view")
                    }
                    if p.hasPdf {
                        Pill(text: "PDF", icon: drive.contains(.pdf) ? PaperRowCloud.icon : nil, color: .luntaCopper)
                            .help(drive.contains(.pdf) ? "In Google Drive, downloaded when you open it" : "")
                    }
                    if p.hasAudio { Pill(text: "Audio", icon: drive.contains(.audio) ? PaperRowCloud.icon : "waveform", color: .purple) }
                    if p.annotationCount > 0 { Pill(text: "\(p.annotationCount)", icon: "highlighter", color: .secondary) }
                }
            }
            .width(min: 100, ideal: 130)
            .customizationID("files")
        } rows: {
            ForEach(rows) { p in
                TableRow(p)
            }
        }
        .onChange(of: order) { _, o in
            let k = sortKey(o)
            let reversed = o.first?.order == .reverse
            if model.sort != k { model.sort = k }
            if model.sortReversed != reversed { model.sortReversed = reversed }
        }
        .onChange(of: model.sort) { showModelSort() }
        .onChange(of: model.sortReversed) { showModelSort() }
        .onAppear { if model.sort != .added || model.sortReversed { showModelSort() } }
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        // drag papers onto sidebar folders and tags (AppKit; see PaperDrag.swift). Dragging a
        // selected paper drags the whole selection, as the table drags all selected rows.
        .background(PaperDragSource { [papers = rows] row in row < papers.count ? papers[row].id : nil })
        .background(TableRowHeights(ids: rows.map(\.id), content: rowContentKey, searching: !model.query.isEmpty))
        .contextMenu(forSelectionType: String.self) { ids in
            PaperMenu(ids: Array(ids))
        } primaryAction: { ids in
            if let id = ids.first { openWindow(value: id) }
        }
        .modifier(ReplacePDFConfirm(pending: $pendingPDF))
        .overlay {
            if model.papers.isEmpty {
                if model.query.isEmpty {
                    ContentUnavailableView("No papers", systemImage: "books.vertical",
                                           description: Text("Add a paper (⇧⌘N), drop PDFs here, import your Zotero library (File › Import from Zotero…), or import from Mendeley, ReadCube or EndNote (⇧⌘I)."))
                } else {
                    ContentUnavailableView.search(text: model.query)
                }
            }
        }
        .navigationTitle(model.sourceTitle)
        .navigationSubtitle("\(model.papers.count) papers")
    }
}

extension Paper {
    /// The Status column's order, as the core's `SortKey.status`: Must Read, unread, read.
    var statusRank: Int { mustRead ? 0 : (read ? 2 : 1) }
    var statusName: String { mustRead ? "Must Read" : (read ? "Read" : "Unread") }
}

extension SortKey {
    /// The keys View › Sort By offers, with the names of their columns.
    static let menuChoices: [(key: SortKey, name: String)] = [
        (.title, "Title"), (.firstAuthor, "Authors"), (.journal, "Journal"), (.year, "Year"),
        (.added, "Date Added"), (.citeKey, "Cite Key"), (.highlights, "Highlights"), (.status, "Status"),
    ]

    /// The core lists these newest (most) first; the others A to Z (`SortKey` in the core).
    var coreDescending: Bool { self == .added || self == .year || self == .highlights }
}

/// View › Sort By: the same keys as the table's column headers, and which way round.
struct SortByMenu: View {
    @ObservedObject var model: LibraryModel

    var body: some View {
        Picker("Sort By", selection: Binding(get: { model.sort }, set: { k in
            // a new key starts in its own order, as a first click on its header does
            model.sortReversed = false
            model.sort = k
        })) {
            ForEach(SortKey.menuChoices, id: \.key) { Text($0.name).tag($0.key) }
        }
        .pickerStyle(.inline).labelsHidden()
        Divider()
        // descending: newest or most first, Z to A (for Status: read first)
        Picker("Order", selection: Binding(get: { model.sort.coreDescending != model.sortReversed },
                                           set: { model.sortReversed = $0 != model.sort.coreDescending })) {
            Text("Ascending").tag(false)
            Text("Descending").tag(true)
        }
        .pickerStyle(.inline).labelsHidden()
    }
}

/// A paper's title cell. Every row has the same height (two title lines, then the journal, or a
/// search's snippet): TableRowHeights gives the table that one height, measured from this view.
struct PaperTitleCell: View {
    let title: String
    let bold: Bool
    let searching: Bool
    let snippet: String
    let journal: String
    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.body.weight(bold ? .semibold : .regular))
                .lineLimit(2, reservesSpace: true)
            if searching {
                SnippetText(snippet: snippet)
            } else {
                Text(journal.isEmpty ? " " : journal).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .padding(.vertical, 5)
    }
}

struct SnippetText: View {
    let snippet: String
    var body: some View {
        // the core marks hits as [hit]
        var a = AttributedString()
        var rest = Substring(snippet)
        while let open = rest.firstIndex(of: "["), let close = rest[open...].firstIndex(of: "]") {
            a += AttributedString(String(rest[..<open]))
            var hit = AttributedString(String(rest[rest.index(after: open)..<close]))
            hit.font = .caption.bold()
            hit.foregroundColor = .primary
            hit.backgroundColor = Color.luntaHighlight.opacity(0.35)
            a += hit
            rest = rest[rest.index(after: close)...]
        }
        a += AttributedString(String(rest))
        return Text(a).font(.caption).foregroundStyle(.secondary).lineLimit(2, reservesSpace: true)
    }
}

struct PaperMenu: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.openWindow) private var openWindow
    /// The window's: Edit › Undo Delete puts the papers back from Recently Deleted.
    @Environment(\.undoManager) private var undoManager
    let ids: [String]

    var body: some View {
        if ids.count == 1, let id = ids.first, let p = model.paper(id) {
            Button("Open") { openWindow(value: id) }
            Button(p.starred ? "Unstar" : "Star") { model.toggleStar(p) }
            Button(p.read ? "Mark as Unread" : "Mark as Read") { model.setRead(p, !p.read) }
            Button("Edit Details…") { NotificationCenter.default.post(name: .luntaEditPaper, object: id) }
            Menu("Watch") { WatchMenu(paper: p) }
            Button("Share…") { NotificationCenter.default.post(name: .luntaSharePapers, object: ids) }
            Divider()
            CiteMenu(ids: ids)
            Button(model.latexCiteMenuTitle(ids)) { model.copyLatexCite(ids) }
            // the paper's link in the apps (lunta://open?id=…), to paste into notes or a message
            Button("Copy Link") { copyToPasteboard("lunta://open?id=\(id)") }
            // its references and the works citing it as a map (CitationMap.swift)
            Button("Citation Map…") { CitationMapUI.shared.open(id) }
                .disabled(!canMap(p))
        } else {
            Button("Share \(ids.count) Papers…") { NotificationCenter.default.post(name: .luntaSharePapers, object: ids) }
            Button("Copy BibTeX") { copyToPasteboard(model.bibtex(ids)) }
            Button(model.latexCiteMenuTitle(ids)) { model.copyLatexCite(ids) }
        }
        Divider()
        let allMustRead = ids.allSatisfy { model.paper($0)?.mustRead == true }
        Button(allMustRead ? "Remove from Must Read" : "Add to Must Read") { model.setMustRead(ids, !allMustRead) }
        // confidential papers (a manuscript under review): no AI model or agent sees them, nor Spotlight
        let allKept = ids.allSatisfy { model.keptFromAI($0) }
        Toggle(isOn: Binding(get: { allKept }, set: { model.setKeepFromAI(ids, $0, undo: undoManager) })) {
            Label("Keep Away from AI", systemImage: "lock")
        }
        .help("No AI sees it: not AI agents, not Claude or ChatGPT, not Lunta's model on this Mac; nor Spotlight, Siri or Handoff. On every device.")
        FolderMenu(ids: ids) { NotificationCenter.default.post(name: .luntaNewFolder, object: ids) }
        if case .collection(let cid) = model.source {
            Button("Remove from “\(model.collections.first { $0.id == cid }?.name ?? "Folder")”") { model.setMembership(ids, collection: cid, false) }
        }
        TagMenu(ids: ids) { NotificationCenter.default.post(name: .luntaNewTag, object: ids) }
        if case .tag(let t) = model.source {
            Button("Remove Tag “\(t)”") { model.setTag(ids, t, false) }
        }
        Button("Folders & Tags…") { NotificationCenter.default.post(name: .luntaOrganize, object: ids) }
        Divider()
        DownloadMenuItems(ids: ids)
        Button("Find PDF") { Task { for id in ids { await model.findPDF(id) } } }
        // "Remake Reading View(s)…" when one of them has a reading view: it asks first
        Button(RemakeReadingView.title(Array(ids), model: model)) { RemakeReadingView.shared.makeOrAsk(Array(ids), model: model) }
        Button("Make Natural Narration") { NarrationRenderer.shared.enqueue(ids.filter { model.paper($0)?.hasEpub == true }) }
        ListenMenuItems(ids: ids)
        Divider()
        Button("Check for Retractions and Published Versions") { Task { await model.checkUpdates(ids) } }
        Button("Outline from Highlights…") {
            OutlineUI.shared.open(ids, scope: ids.count == 1 ? "this paper" : "the \(ids.count) papers selected")
        }
        Button("Figures…") { FiguresUI.shared.open(Array(ids), scope: ids.count == 1 ? "this paper" : "the \(ids.count) papers selected") }
        Button("Selected Publications…") { SelectedPublicationsUI.shared.open(Array(ids)) }
        if ids.count == 1, let p = model.paper(ids[0]), p.hasEpub || p.hasPdf {
            Button("Check This Paper's References") { Task { await model.checkPaperReferences(p.id) } }
        }
        Divider()
        // to Recently Deleted (put back from there, or with Undo)
        Button("Delete", role: .destructive) { model.delete(ids, undo: undoManager) }
    }
}

struct CiteMenu: View {
    @EnvironmentObject var model: LibraryModel
    let ids: [String]
    var body: some View {
        Menu {
            // every style (author–year, then numbered); several papers are copied one after another
            let styles = citationStyles()
            ForEach(styles.filter { !$0.numeric }, id: \.key) { st in
                Button(st.name) { copyCitation(model.citations(ids, st.style)) }
            }
            Divider()
            ForEach(styles.filter(\.numeric), id: \.key) { st in
                Button(st.name) { copyCitation(model.citations(ids, st.style)) }
            }
            Divider()
            // journal styles (CSL): the ones used before, and a search for any journal
            ForEach(JournalStyles.recent, id: \.id) { j in
                Button(j.title) { JournalStyles.copy(model, ids: ids, style: j) }
            }
            Button("Journal Style…") { NotificationCenter.default.post(name: .luntaJournalCite, object: ids) }
            Divider()
            Button("BibTeX") { copyToPasteboard(model.bibtex(ids)) }
            Button("LaTeX \\cite") { model.copyLatexCite(ids) }
            Button("RIS") { copyToPasteboard(model.ris(ids)) }
        } label: {
            Label("Cite", systemImage: "quote.opening")
        }
    }
}

func copyToPasteboard(_ s: String) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(s, forType: .string)
}

// MARK: - Detail

struct PaperDetail: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.openWindow) private var openWindow
    let paper: Paper
    @State private var busy: String?
    @State private var newTag = ""
    @State private var note: String?
    @State private var sharing = false
    @State private var choosingPDF = false
    @State private var dropping = false
    @State private var pendingPDF: PendingPDF?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                header
                // just added: its details, PDF and reading view on their way
                AddingStatus(paperID: paper.id)
                actions
                if let note { Text(note).font(.callout).foregroundStyle(.secondary) }
                else if !paper.hasEpub, ConversionGuard.shared.stoppedApp(paper.id) {
                    Text(ConversionGuard.stoppedNote).font(.callout).foregroundStyle(.secondary)
                }
                FreeToReadNote(paper: paper)
                LibraryAccessRow(paper: paper)   // LibraryAccessViews.swift
                if !paper.meta.abstractText.isEmpty {
                    Card(title: "Abstract") {
                        Text(paper.meta.abstractText).textSelection(.enabled).lineSpacing(4)
                    }
                }
                // a model's summary of this paper, if one was written (PaperSummary.swift)
                PaperSummarySection(paperID: paper.id)
                // its highlights' links to findings in other papers (LinkedFindings.swift)
                PaperLinksSection(paperID: paper.id)
                // Cited By, References, Similar from OpenAlex, when opened (ConnectedPapers.swift)
                ConnectedCard(paper: paper)
                Card(title: "Folders & Tags") {
                    PaperFolders(paper: paper)
                    FlowTags(paper: paper, newTag: $newTag)
                }
                Card(title: "Identifiers") {
                    LinksRow(meta: paper.meta)
                    CiteKeyRow(paper: paper)
                    // a paper that describes software: the version used, cited next to it (SoftwareVersions.swift)
                    if model.lib.softwareVersions(paper: paper.id).isEmpty { AddSoftwareVersionButton(paper: paper) }
                }
                SoftwareVersionsCard(paper: paper)
            }
            .padding(22)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onChange(of: paper.id) { _, _ in note = nil }
        // drop a PDF here to add it to this paper (not as a new paper)
        .onDrop(of: [.fileURL, .pdf], isTargeted: $dropping) { providers in
            Task {
                if let url = await LibraryWindow.pdfURLs(providers).first { model.offerPDF(url, to: paper, pending: $pendingPDF) }
            }
            return true
        }
        .overlay {
            if dropping {
                RoundedRectangle(cornerRadius: 14).strokeBorder(Color.luntaTeal, style: StrokeStyle(lineWidth: 2, dash: [6, 4]))
                    .background(RoundedRectangle(cornerRadius: 14).fill(Color.luntaTeal.opacity(0.08)))
                    .overlay(Label(paper.hasPdf ? "Drop to replace this paper's PDF" : "Drop to add the PDF to this paper",
                                   systemImage: "doc.badge.plus").font(.headline).foregroundStyle(Color.luntaTeal))
                    .padding(8).allowsHitTesting(false)
            }
        }
        .fileImporter(isPresented: $choosingPDF, allowedContentTypes: [.pdf]) { r in
            if case .success(let url) = r { model.offerPDF(url, to: paper, pending: $pendingPDF) }
        }
        .modifier(ReplacePDFConfirm(pending: $pendingPDF))
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                if !paper.meta.journal.isEmpty { Pill(text: paper.meta.journal, color: .luntaTeal, truncates: true).help(paper.meta.journal) }
                if !paper.meta.year.isEmpty { Pill(text: paper.meta.year, color: .secondary).layoutPriority(1) }
                Spacer(minLength: 0)
                Button { sharing = true } label: { Image(systemName: "square.and.arrow.up") }
                    .buttonStyle(.borderless).help("Share the PDF, reading view, citation or link")
                    .popover(isPresented: $sharing, arrowEdge: .bottom) { SharePanel(ids: [paper.id]) }
                Button { NotificationCenter.default.post(name: .luntaEditPaper, object: paper.id) } label: { Image(systemName: "pencil") }
                    .buttonStyle(.borderless).help("Edit title, authors and other details (⌘E)")
                    .keyboardShortcut("e", modifiers: .command)
                CiteMenu(ids: [paper.id]).menuStyle(.borderlessButton).fixedSize()
                Button { model.toggleStar(paper) } label: {
                    Image(systemName: paper.starred ? "star.fill" : "star")
                        .foregroundStyle(paper.starred ? Color.luntaCopper : .secondary)
                }
                .buttonStyle(.borderless).help(paper.starred ? "Unstar" : "Star")
                Button { model.toggleMustRead(paper) } label: {
                    Image(systemName: paper.mustRead ? "bookmark.fill" : "bookmark")
                        .foregroundStyle(paper.mustRead ? Color.luntaTeal : .secondary)
                }
                .buttonStyle(.borderless).help(paper.mustRead ? "Remove from Must Read" : "Must Read: to read soon (leaves the list when you mark it read)")
            }
            Text(paper.meta.title)
                .font(.system(.title2, design: .default).weight(.bold))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if !paper.meta.authors.isEmpty {
                Text(paper.meta.authors.joined(separator: ", "))
                    .font(.callout).foregroundStyle(.secondary).textSelection(.enabled).lineLimit(4)
            }
            let vol = [paper.meta.volume.isEmpty ? nil : "Vol. \(paper.meta.volume)\(paper.meta.issue.isEmpty ? "" : "(\(paper.meta.issue))")",
                       paper.meta.pages.isEmpty ? nil : "pp. \(paper.meta.pages)"].compactMap { $0 }
            if !vol.isEmpty { Text(vol.joined(separator: " · ")).font(.caption).foregroundStyle(.tertiary) }
        }
    }

    private var actions: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Button { openWindow(value: paper.id) } label: { Label("Read", systemImage: "book.fill") }
                    .buttonStyle(.borderedProminent).tint(.luntaTealFill)
                    .disabled(!paper.hasEpub && !paper.hasPdf)
                // hasPdf also counts a PDF that is only in Google Drive (downloaded when opened):
                // never Find PDF for it, which would replace it
                if paper.hasPdf {
                    Button { ReaderWindow.open(paper.id, mode: .pdf, openWindow) } label: { Label("PDF", systemImage: "doc.richtext") }
                        .contextMenu {
                            if let pdf = model.fileURL(paper.id, .pdf) {
                                Button("Open in Preview") { NSWorkspace.shared.open(pdf) }
                            }
                            Button("Replace PDF…") { choosingPDF = true }
                        }
                } else {
                    Button { run("Searching open-access sources…") { await findPDF() } } label: {
                        Label("Find PDF", systemImage: "magnifyingglass")
                    }
                    .disabled(busy != nil || model.preparing[paper.id] != nil)   // (just added: being looked for)
                    Button { choosingPDF = true } label: { Label("Add PDF…", systemImage: "doc.badge.plus") }
                        .help("Add a PDF you downloaded to this paper (or drop it here)")
                }
                if !paper.hasEpub && paper.hasPdf {
                    Button { run("Making reading view…") { _ = await model.makeReadingView(paper.id); model.reload() } } label: {
                        Label("Reading View", systemImage: "wand.and.stars")
                    }
                    .disabled(busy != nil || model.preparing[paper.id] != nil)
                }
            }
            .controlSize(.large)
            .labelStyle(.titleAndIcon)
            .fixedSize()
            if let busy {
                HStack(spacing: 6) { ProgressView().controlSize(.small); Text(busy).font(.caption).foregroundStyle(.secondary) }
            }
        }
    }

    private func findPDF() async {
        if let source = await model.findPDF(paper.id) {
            note = "PDF found via \(source)."
        } else if model.freeToRead[paper.id] != nil {
            note = nil   // FreeToReadNote: the site to open, and how to bring the PDF in
        } else {
            note = "No open-access PDF found. Download it with your institution's access, then drop it here or use Add PDF…."
            if !paper.meta.doi.isEmpty, let u = URL(string: "https://doi.org/\(paper.meta.doi)") { NSWorkspace.shared.open(u) }
        }
    }

    private func run(_ label: String, _ op: @escaping () async -> Void) {
        busy = label
        Task { await op(); busy = nil }
    }
}

struct FlowTags: View {
    @EnvironmentObject var model: LibraryModel
    let paper: Paper
    @Binding var newTag: String
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            tags
            // the user's tags on papers like this one, for a paper just added (Categorize.swift)
            SuggestedTags(paperID: paper.id)
        }
    }
    private var tags: some View {
        WrapLayout(spacing: 6) {
            ForEach(paper.tags, id: \.self) { t in
                Pill(text: t, icon: "tag", color: .luntaTeal, truncates: true)
                    .contextMenu { Button("Remove Tag") { model.setTag(paper, t, false) } }
            }
            TextField("Add tag", text: $newTag).textFieldStyle(.plain).frame(width: 110)
                .onSubmit { model.setTag(paper, newTag, true); newTag = "" }
        }
    }
}

struct LinksRow: View {
    let meta: PaperMeta
    var body: some View {
        HStack(spacing: 14) {
            if !meta.doi.isEmpty, let u = URL(string: "https://doi.org/\(meta.doi)") { Link("doi:\(meta.doi)", destination: u) }
            if !meta.pmid.isEmpty, let u = URL(string: "https://pubmed.ncbi.nlm.nih.gov/\(meta.pmid)") { Link("PubMed", destination: u) }
            if !meta.pmcid.isEmpty, let u = URL(string: "https://pmc.ncbi.nlm.nih.gov/articles/\(meta.pmcid)/") { Link("PMC", destination: u) }
            if meta.doi.isEmpty && meta.pmid.isEmpty && meta.pmcid.isEmpty { Text("None").foregroundStyle(.secondary) }
        }
        .font(.callout)
        .tint(.luntaTeal)
    }
}

struct MultiSelection: View {
    @EnvironmentObject var model: LibraryModel
    let ids: [String]
    var body: some View {
        VStack(spacing: 12) {
            Text("\(ids.count) papers selected").font(.title3)
            if ids.count <= 8 {
                Button { NotificationCenter.default.post(name: .luntaAskCompare, object: ids) } label: {
                    Label("Compare with Ask", systemImage: "sparkles")
                }
                .buttonStyle(.borderedProminent).tint(.luntaTealFill)
            }
            Button("Find PDFs") { Task { for id in ids { await model.findPDF(id) } } }
            Button(RemakeReadingView.title(ids, model: model)) { RemakeReadingView.shared.makeOrAsk(ids, model: model) }
            SharePanel(ids: ids).id(ids)
                .background(.background.secondary, in: RoundedRectangle(cornerRadius: 12))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Summary after adding PDFs: what happened to each file, with a link to the paper.
struct AddedCard: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.openWindow) private var openWindow
    @Binding var selection: Set<String>

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(headline).font(.headline)
                Spacer()
                Button { model.addOutcomes = [] } label: { Image(systemName: "xmark") }.buttonStyle(.borderless)
            }
            ForEach(model.addOutcomes.prefix(6)) { o in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Image(systemName: icon(o.kind)).foregroundStyle(color(o.kind))
                    VStack(alignment: .leading, spacing: 1) {
                        Text(o.title).lineLimit(2).font(.callout)
                        Text(o.detail)
                            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        if o.marks > 0 {
                            Text(o.marks == 1 ? "Has a highlight or note from another app" : "Has \(o.marks) highlights and notes from another app")
                                .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                    Spacer(minLength: 6)
                    if let id = o.paperID, o.marks > 0 {
                        Button("Import Highlights…") { model.pdfMarksRequest = PDFMarksRequest(paperID: id) }.controlSize(.small)
                    }
                    if let id = o.paperID, let data = o.replacement {
                        Button("Replace PDF…") { model.offerReplacement(data, for: id) }.controlSize(.small)
                    }
                    if let id = o.paperID {
                        Button("Read") { openWindow(value: id) }.controlSize(.small)
                        Button("Show") { selection = [id] }.controlSize(.small)
                    }
                }
            }
            if model.addOutcomes.count > 6 {
                Text("and \(model.addOutcomes.count - 6) more").font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(14)
        .frame(width: 440)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
        .shadow(color: .black.opacity(0.15), radius: 12, y: 4)
        .task(id: model.addOutcomes) {
            // longer when there are highlights to import or a PDF to replace
            try? await Task.sleep(for: .seconds(model.addOutcomes.contains { $0.marks > 0 || $0.replacement != nil } ? 30 : 12))
            model.addOutcomes = []
        }
    }

    private var headline: String { LibraryModel.AddOutcome.headline(model.addOutcomes) }

    private func icon(_ k: LibraryModel.AddOutcome.Kind) -> String {
        switch k {
        case .added: return "checkmark.circle.fill"; case .attached: return "paperclip.circle.fill"
        case .alreadyInLibrary: return "books.vertical.circle.fill"; case .otherPDF: return "doc.on.doc.fill"
        case .failed: return "exclamationmark.triangle.fill"
        }
    }

    private func color(_ k: LibraryModel.AddOutcome.Kind) -> Color {
        switch k {
        case .added: return .luntaTeal; case .attached: return .luntaCopper; case .alreadyInLibrary, .otherPDF: return .secondary
        case .failed: return .orange
        }
    }
}

/// The Google Drive library's sync, at the bottom of the sidebar; opens Library Storage.
struct DriveSidebarRow: View {
    @ObservedObject private var drive = DriveLibrarySync.shared
    @Environment(\.openWindow) private var openWindow
    var body: some View {
        Button { openWindow(id: "storage") } label: {
            Label { DriveSyncSummary().font(.caption).lineLimit(1) } icon: {
                if drive.syncing { ProgressView().controlSize(.mini) } else { Image(systemName: "externaldrive.badge.icloud") }
            }
        }
        .buttonStyle(.plain)
        .help(drive.error ?? "Library Storage…")
    }
}

/// The copy in Google Drive (Also Sync with Google Drive…) stopped because Google no longer accepts
/// its sign-in: say so in the sidebar, not only in that window.
struct BridgeSignInRow: View {
    @ObservedObject private var bridge = DriveBridge.shared
    @Environment(\.openWindow) private var openWindow
    var body: some View {
        if bridge.connected && bridge.needsSignIn {
            Section {
                Button { openWindow(id: "drive") } label: {
                    Label { Text("Google Drive: sign in again").font(.caption).foregroundStyle(.orange).lineLimit(1) } icon: { Image(systemName: "externaldrive.badge.exclamationmark") }
                }
                .buttonStyle(.plain)
                .help(bridge.error ?? "Also Sync with Google Drive…")
            }
        }
    }
}

struct StatusBar: View {
    @EnvironmentObject var model: LibraryModel
    var body: some View {
        if let s = model.status {
            HStack(spacing: 10) {
                if let p = model.progress { ProgressView(value: p).frame(width: 140) } else { ProgressView().controlSize(.small) }
                Text(s).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                Spacer()
            }
            .padding(.horizontal, 12).padding(.vertical, 6)
            .background(.bar)
        }
    }
}

struct AddPaperSheet: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @State private var input = ""
    var added: (String) -> Void = { _ in }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Add Paper").font(.headline)
            TextField("DOI, PMCID, PubMed or arXiv ID, or a link (web pages too)", text: $input)
                .textFieldStyle(.roundedBorder).frame(width: 440)
                .onSubmit(add)
            Text("You can also drag PDFs onto the window.").font(.caption).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Add", action: add).keyboardShortcut(.defaultAction).disabled(input.isEmpty)
            }
        }
        .padding(20)
    }

    private func add() {
        let i = input
        dismiss()
        Task { if let id = await model.startAdd(i) { added(id) } }
    }
}

// MARK: - Discover

struct DiscoverList: View {
    @EnvironmentObject var model: LibraryModel
    @Binding var selection: String?
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        VStack(spacing: 0) {
            BeyondBanner().padding(12)
            if !model.discoverQuery.isEmpty {
                Button { WatchCenter.shared.add(Watch(kind: .topic, value: model.discoverQuery, label: model.discoverQuery)) } label: {
                    Label("Watch “\(model.discoverQuery)” for new papers", systemImage: "bell")
                }
                .buttonStyle(.borderless).padding(.bottom, 6)
            }
            if model.discovering {
                ProgressView("Searching OpenAlex…").frame(maxHeight: .infinity)
            } else if let e = model.discoverError {
                ContentUnavailableView("Search failed", systemImage: "wifi.exclamationmark", description: Text(e))
            } else if model.discoverResults.isEmpty {
                ContentUnavailableView(model.discoverQuery.isEmpty ? "Search for new papers" : "No results",
                                       systemImage: "magnifyingglass",
                                       description: Text(model.discoverQuery.isEmpty ? "Type in the search field and press Return." : "Try other words."))
            } else {
                List(model.discoverResults, selection: $selection) { hit in
                    DiscoverRow(hit: hit).tag(hit.id)
                }
                .contextMenu(forSelectionType: String.self) { ids in
                    if let id = ids.first, let hit = model.discoverResults.first(where: { $0.id == id }), let pid = model.libraryID(of: hit) {
                        Button("Open Paper") { openWindow(value: pid) }
                    }
                } primaryAction: { ids in
                    // double-click: open papers that are in the library
                    if let id = ids.first, let hit = model.discoverResults.first(where: { $0.id == id }), let pid = model.libraryID(of: hit) {
                        openWindow(value: pid)
                    }
                }
                .listStyle(.inset)
                .scrollContentBackground(.hidden)
            }
        }
        .background(Color.luntaTeal.opacity(0.04))
        .navigationTitle("Discover")
        .navigationSubtitle(model.discoverQuery.isEmpty ? "Beyond your library" : "\(model.discoverResults.count) results for “\(model.discoverQuery)”")
    }
}

struct EditTarget: Identifiable { let id: String }
struct ShareTarget: Identifiable { let id = UUID(); let ids: [String] }

extension Notification.Name {
    static let luntaEditPaper = Notification.Name("luntaEditPaper")
    static let luntaSharePapers = Notification.Name("luntaSharePapers")
    static let luntaJournalCite = Notification.Name("luntaJournalCite")
    static let luntaOrganize = Notification.Name("luntaOrganize")
    static let luntaAskCompare = Notification.Name("luntaAskCompare")
    static let luntaAskFolder = Notification.Name("luntaAskFolder")
    static let luntaNewFolder = Notification.Name("luntaNewFolder")
    static let luntaNewTag = Notification.Name("luntaNewTag")
    /// the browser extension's Open (object: the paper id)
    static let luntaOpenPaper = Notification.Name("luntaOpenPaper")
}

/// Shown while PDFs are dragged over the library window.
struct DropHint: View {
    var body: some View {
        RoundedRectangle(cornerRadius: 14)
            .strokeBorder(Color.luntaTeal, style: StrokeStyle(lineWidth: 3, dash: [10, 6]))
            .background(Color.luntaTeal.opacity(0.08), in: RoundedRectangle(cornerRadius: 14))
            .overlay {
                VStack(spacing: 8) {
                    Image(systemName: "doc.badge.plus").font(.system(size: 44)).foregroundStyle(Color.luntaTeal)
                    Text("Drop to add to your library").font(.title3.weight(.semibold))
                    Text("Lunta reads each PDF, finds its details and makes a reading view.")
                        .font(.callout).foregroundStyle(.secondary)
                    Text("Hold ⌥ while dropping to add without online lookups, kept away from AI.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .padding(24)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14))
            }
            .padding(10)
            .allowsHitTesting(false)
            .transition(.opacity)
    }
}

/// Presents the details editor when a paper asks to be edited.
struct EditSheet: ViewModifier {
    @Binding var editing: EditTarget?
    @State private var sharing: ShareTarget?
    @State private var organizing: ShareTarget?
    @State private var journalCite: ShareTarget?
    func body(content: Content) -> some View {
        content
            .sheet(item: $editing) { t in MetadataEditor(paperID: t.id) }
            .sheet(item: $sharing) { t in
                VStack(spacing: 0) {
                    SharePanel(ids: t.ids)
                    HStack { Spacer(); Button("Done") { sharing = nil }.keyboardShortcut(.defaultAction) }.padding([.horizontal, .bottom], 16)
                }
            }
            .sheet(item: $organizing) { t in OrganizeView(ids: t.ids) }
            .sheet(item: $journalCite) { t in JournalStylePicker(ids: t.ids) }
            .onReceive(NotificationCenter.default.publisher(for: .luntaJournalCite)) { n in
                if let ids = n.object as? [String], !ids.isEmpty { journalCite = ShareTarget(ids: ids) }
            }
            .onReceive(NotificationCenter.default.publisher(for: .luntaOrganize)) { n in
                if let ids = n.object as? [String], !ids.isEmpty { organizing = ShareTarget(ids: ids) }
            }
            .onReceive(NotificationCenter.default.publisher(for: .luntaSharePapers)) { n in
                if let ids = n.object as? [String], !ids.isEmpty { sharing = ShareTarget(ids: ids) }
            }
            .onReceive(NotificationCenter.default.publisher(for: .luntaEditPaper)) { n in
                if let id = n.object as? String { editing = EditTarget(id: id) }
            }
    }
}


/// Dropping dragged papers (their ids, one per line) onto sidebar folders and tags.
///
/// No drop destination in the sidebar ever receives a drag in this window on macOS 26: not SwiftUI's
/// dropDestination/onDrop, not NSViews registered for dragged types in the rows, not the sidebar's
/// NSOutlineView. So the drag source (`PaperDragSource`) resolves the drop itself: while dragging it
/// highlights the droppable row under the pointer, and on release it runs that row's action. Each
/// droppable row carries an invisible `Marker` that knows its place on screen and what a drop does.
enum SidebarDrop {
    /// Paper ids in the dropped text (several papers come one per line).
    static func paperIDs(_ items: [String]) -> [String] {
        items.filter { !$0.hasPrefix(LibraryModel.folderDragPrefix) }
            .flatMap { $0.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) } }
            .filter { !$0.isEmpty }
            .reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
    }

    /// Makes a sidebar row a drop target, highlighted while papers are dragged over it. The highlight
    /// is drawn by the marker's layer, not SwiftUI state: changing state in a sidebar row mid-drag
    /// makes the list rebuild the row, and the highlight flickers.
    struct Target: ViewModifier {
        let action: @MainActor ([String]) -> Void
        func body(content: Content) -> some View {
            content
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(MarkerView(action: action).padding(.horizontal, -6).padding(.vertical, -2))
        }
    }

    private struct MarkerView: NSViewRepresentable {
        let action: @MainActor ([String]) -> Void
        func makeNSView(context: Context) -> Marker { let v = Marker(); v.action = action; return v }
        func updateNSView(_ v: Marker, context: Context) { v.action = action }
    }

    final class Marker: NSView {
        var action: @MainActor ([String]) -> Void = { _ in }
        var targeted = false {
            didSet {
                guard targeted != oldValue else { return }
                layer?.backgroundColor = targeted ? NSColor(Color.luntaTeal).withAlphaComponent(0.3).cgColor : nil
            }
        }
        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            layer?.cornerRadius = 5
        }
        required init?(coder: NSCoder) { fatalError() }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window != nil { markers.add(self) } else { markers.remove(self); targeted = false }
        }
        /// The row's area on screen (full sidebar width, so the gap beside a short name counts).
        var screenRect: NSRect? {
            guard let w = window, !isHiddenOrHasHiddenAncestor else { return nil }
            var r = convert(bounds, to: nil)
            if let clip = enclosingScrollView {
                let c = clip.convert(clip.bounds, to: nil)
                r.origin.x = c.minX; r.size.width = c.width
                guard c.intersects(r) else { return nil }   // scrolled out of sight
            }
            return w.convertToScreen(r.insetBy(dx: 0, dy: -2))
        }
    }

    private static let markers = NSHashTable<Marker>.weakObjects()
    private static weak var highlighted: Marker?

    /// The droppable row at a point on screen.
    static func marker(at p: NSPoint) -> Marker? {
        markers.allObjects.first { $0.screenRect?.contains(p) == true }
    }

    /// Highlights the droppable row under a dragged point (none for nil).
    static func hover(_ p: NSPoint?) {
        let m = p.flatMap(marker(at:))
        if highlighted !== m { highlighted?.targeted = false; m?.targeted = true; highlighted = m }
    }

    /// Drops the dragged text on the row under a point; false when there is none.
    @MainActor static func drop(_ items: [String], at p: NSPoint) -> Bool {
        hover(nil)
        guard let m = marker(at: p) else { return false }
        m.action(items)
        return true
    }
}
