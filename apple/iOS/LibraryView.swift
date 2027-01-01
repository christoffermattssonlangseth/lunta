import SwiftUI
import LuntaCore

struct LibraryView: View {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var nowPlaying = NowPlaying.shared
    @Environment(\.luntaScene) private var scene
    @State private var adding = false
    @State private var input = ""
    @State private var asking = false
    @State private var askPath: [String] = []
    @State private var path = NavigationPath()
    @State private var opened = false
    @State private var reveal: String?
    @State private var deleting: Paper?
    @State private var sharing: ShareTargetIOS?
    @State private var organizing: ShareTargetIOS?
    @State private var prompt: NameRequest?
    @StateObject private var ask = AskEngine(scope: .library)

    // Mail-style: the first screen lists the places (all, starred, folders, …); each opens its
    // papers, and the back swipe from the left edge returns to the list. Opens on the last place.
    var body: some View {
        NavigationStack(path: $path) {
            LibraryHome()
                .navigationDestination(for: SidebarItem.self) { item in
                    papersScreen(item).onAppear { if model.source != item { model.source = item } }
                }
                .navigationDestination(for: String.self) { id in FollowsMovedPaper(id: id) { PaperInfoView(paperID: $0, embedded: true, canRead: true) } }
                .navigationDestination(for: ReadTarget.self) { t in FollowsMovedPaper(id: t.id) { ReaderView(paperID: $0) } }
        }
        .onReceive(NotificationCenter.default.publisher(for: .luntaReadPaper)) { n in
            if let id = ReadPaper.paper(n, here: scene), model.paper(id) != nil { path.append(ReadTarget(id: id)) }
        }
        .onReceive(MorningNotice.shared.$openForYou) { open in
            // the morning notification was tapped
            guard open else { return }
            MorningNotice.shared.openForYou = false
            model.source = .alerts
            var p = NavigationPath(); p.append(SidebarItem.alerts); path = p
        }
        // the Home Screen widget was tapped while Lunta was already running (a tap that launched
        // it is honoured in onAppear, as the screen comes up)
        .onReceive(OpenFromOutside.shared.$paperID.compactMap { $0 }) { id in
            if opened { openFromOutside(id) }
        }
        .environment(\.showInLibrary) { id in show(id) }
        // PDFs dragged in from Files or another app (iPhone: one window, so no papers from another)
        .modifier(LibraryDropTarget(onPapers: nil, onOpen: { show($0) }))
        .onAppear {
            guard !opened else { return }
            opened = true
            path.append(model.source)
            // the widget that launched the app comes first; otherwise the paper you were reading
            // when iOS closed Lunta in the background
            if let id = OpenFromOutside.shared.paperID { openFromOutside(id) }
            else if let id = OpenReader.pending, model.paper(id) != nil { path.append(ReadTarget(id: id)) }
        }
        #if DEBUG
        .task {
            // testing in the Simulator: -openFirstPaper opens the first paper's reader
            let args = ProcessInfo.processInfo.arguments
            if args.contains("-openForYou") {
                try? await Task.sleep(for: .milliseconds(600))
                model.source = .alerts
                var p = NavigationPath(); p.append(SidebarItem.alerts); path = p
                return
            }
            if let i = args.firstIndex(of: "-openPaper"), args.indices.contains(i + 1) {   // -openPaper <id> (UI tests: fx:<key>)
                let id = UITestFixture.resolve(args[i + 1])
                for _ in 0..<40 where model.paper(id) == nil { try? await Task.sleep(for: .milliseconds(250)) }
                var p = NavigationPath(); p.append(model.source); p.append(ReadTarget(id: id)); path = p
                return
            }
            if let i = args.firstIndex(of: "-openInfo"), args.indices.contains(i + 1) {   // -openInfo <id>: its info page
                let id = UITestFixture.resolve(args[i + 1])
                for _ in 0..<40 where model.paper(id) == nil { try? await Task.sleep(for: .milliseconds(250)) }
                var p = NavigationPath(); p.append(model.source); p.append(id); path = p
                return
            }
            guard args.contains("-openFirstPaper") || args.contains("-openFirstInfo") else { return }
            for _ in 0..<40 where model.papers.isEmpty { try? await Task.sleep(for: .milliseconds(250)) }
            guard let p = model.papers.first else { return }
            if args.contains("-openFirstInfo") { path.append(p.id) } else { path.append(ReadTarget(id: p.id)) }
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
    }

    /// Back to All Papers, scrolled to the paper and briefly highlighted.
    private func show(_ id: String) {
        model.query = ""
        model.source = .all
        var p = NavigationPath(); p.append(SidebarItem.all)
        path = p
        reveal = id
    }

    /// Opens a paper asked for from outside the app (the Home Screen widget): its reading view, or
    /// its page when there is no reading view to open.
    private func openFromOutside(_ id: String) {
        OpenFromOutside.shared.take(id, model) { id in
            var p = NavigationPath()
            p.append(model.source)
            if model.paper(id)?.hasEpub == true { p.append(ReadTarget(id: id)) } else { p.append(id) }
            path = p
        }
    }

    private func papersScreen(_ item: SidebarItem) -> some View {
            Group {
                if model.source == .discover { DiscoverListIOS() }
                else if model.source == .alerts { WatchInbox(selection: .constant(nil)).listStyle(.insetGrouped) }
                else if model.source == .trash { RecentlyDeletedScreen() }
                else if model.source == .review { ReviewScreen() }
                else { libraryList }
            }
            .navigationTitle(model.sourceTitle)
            // from the destination, not model.source: toggling .searchable after the push left an empty
            // search capsule at the bottom of New for You
            .modifier(LibrarySearch(enabled: item != .alerts && item != .trash && item != .review))
            .onSubmit(of: .search) { if model.source == .discover { Task { await model.discover(model.query) } } }
            .toolbar {
                if model.source != .alerts && model.source != .discover && model.source != .trash && model.source != .review {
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
                ToolbarItem(placement: .topBarTrailing) {
                    Button { asking = true } label: { Image(systemName: "sparkles") }
                }
                ToolbarItem(placement: .topBarTrailing) { AddMenu(adding: $adding) }
            }
            .sheet(isPresented: $asking) {
                NavigationStack(path: $askPath) {
                    AssistantPanel(engine: ask, onPaper: { id in askPath.append(id) })
                        .navigationDestination(for: String.self) { id in FollowsMovedPaper(id: id) { ReaderView(paperID: $0) } }
                        .toolbar(.hidden, for: .navigationBar)
                }
                .environmentObject(model)
            }
            .sheet(item: $organizing) { t in OrganizeView(ids: [t.id]).environmentObject(model) }
            .namePrompt($prompt)
            .sheet(item: $sharing) { t in
                ScrollView { SharePanel(ids: [t.id]) }.environmentObject(model).presentationDetents([.medium, .large])
            }
            .alert("Add Paper", isPresented: $adding) {
                TextField("DOI, PMCID or link (web pages too)", text: $input)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Add") {
                    let i = input; input = ""
                    // in the list at once (its details, PDF and reading view on their way), shown there
                    Task {
                        guard let id = await model.startAdd(i) else { return }
                        if !model.papers.contains(where: { $0.id == id }) { model.query = ""; model.source = .all }
                        reveal = id
                    }
                }
                Button("Cancel", role: .cancel) { input = "" }
            }
            .alert("Lunta", isPresented: Binding(get: { model.errorMessage != nil }, set: { if !$0 { model.errorMessage = nil } })) {
                Button("OK") { model.errorMessage = nil }
            } message: { Text(model.errorMessage ?? "") }
    }

    private var libraryList: some View {
          ScrollViewReader { proxy in
            List {
              ForEach(model.papers) { p in
                NavigationLink(value: p.id) { PaperRow(paper: p, snippet: model.snippets[p.id], updates: model.paperUpdates[p.id], inDrive: model.inDrive(p.id), preparing: model.preparing[p.id], problem: model.addProblems[p.id]) }
                    .id(p.id)
                    .listRowBackground(reveal == p.id ? Color.luntaTeal.opacity(0.18) : nil)
                    .modifier(PaperRowActions(paper: p, deleting: $deleting, organizing: $organizing, sharing: $sharing, prompt: $prompt))
              }
              if !model.query.trimmingCharacters(in: .whitespaces).isEmpty {
                  Button { model.searchBeyondLibrary() } label: {
                      Label("Search beyond your library for “\(model.query)”", systemImage: "globe.europe.africa")
                          .foregroundStyle(Color.luntaTeal)
                  }
              }
            }
            .listStyle(.plain)
            .refreshable { model.refresh() }
            .modifier(DeletePaperConfirm(paper: $deleting))
            .task(id: reveal) {
                guard let id = reveal else { return }
                for _ in 0..<20 where !model.papers.contains(where: { $0.id == id }) {
                    try? await Task.sleep(for: .milliseconds(100))
                }
                try? await Task.sleep(for: .milliseconds(350))   // let the pop finish
                withAnimation { proxy.scrollTo(id, anchor: .center) }
                try? await Task.sleep(for: .seconds(2.5))
                withAnimation { if reveal == id { reveal = nil } }
            }
            .overlay {
                if model.papers.isEmpty {
                    if !model.query.isEmpty {
                        ContentUnavailableView.search(text: model.query)
                    } else if model.counts.all == 0 {
                        ContentUnavailableView("No papers yet", systemImage: "books.vertical",
                                               description: Text(EmptyLibraryText.text(model, otherwise: "Tap + to add a paper by DOI or link, or to import your library from Zotero, Mendeley…")))
                    }
                }
            }
          }
          .safeAreaInset(edge: .top, spacing: 0) { PreparingSearchNote() }
    }
}


/// The first screen: every place papers can be listed from, like Mail's list of mailboxes.
struct LibraryHome: View {
    @EnvironmentObject var model: LibraryModel
    /// The iPad's sidebar selection; nil on the iPhone, where each place is pushed.
    var selection: Binding<SidebarItem?>? = nil
    @ObservedObject private var center = WatchCenter.shared
    @State private var managing = false
    @State private var cleaning = false
    @State private var agentChanges = false
    @State private var hasAgentChanges = false
    /// Agent (Claude or Codex on the Mac, through Styrman): a place of its own once paired (AgentPanel.swift)
    @ObservedObject private var styrman = StyrmanClient.shared
    @State private var agentShown = false
    @State private var agentConnect = false
    @State private var newSmart = false
    @State private var editingSmart: SmartFolder?
    @State private var prompt: NameRequest?
    @State private var storage = false
    @State private var notesFolder = false
    @State private var backingUp = false
    @State private var updateChecks = false

    var body: some View {
        Group {
            if let selection {
                List(selection: selection) { places }.listStyle(.sidebar)
            } else {
                List { places }.listStyle(.insetGrouped)
            }
        }
        .navigationTitle("Lunta")
        .namePrompt($prompt)
        .sheet(isPresented: $managing) { ManageFoldersView().environmentObject(model) }
        .sheet(isPresented: $storage) { LibraryStorageSheet().environmentObject(model) }
        .sheet(isPresented: $notesFolder) { NotesFolderSheet().environmentObject(model) }
        .sheet(isPresented: $backingUp) { BackupSheet().environmentObject(model) }
        .sheet(isPresented: $updateChecks) { UpdateChecksSheet().environmentObject(model) }
        .sheet(isPresented: $newSmart) { SmartFolderEditor(folder: SmartFolder(), isNew: true).environmentObject(model) }
        .sheet(item: $editingSmart) { f in SmartFolderEditor(folder: f).environmentObject(model) }
        .sheet(isPresented: $agentShown) {
            // the iPad's sidebar (its rows select places): the Agent as a sheet over the library
            AgentPanel { id, highlight in
                agentShown = false
                AgentPanel.openPaper(id, highlight: highlight)
            }
            .presentationDetents([.large])
        }
        .sheet(isPresented: $agentConnect) {
            NavigationStack {
                Form {
                    Section {
                        AgentConnectionSettings()   // AgentPanel.swift
                    } footer: {
                        Text("Agent chats with Claude or Codex on your Mac through Styrman, in your Lunta agent folder. Once connected, it's in the list beside New for You, and in a paper's ⋯ menu.")
                    }
                }
                .navigationTitle("Agent on Your Mac")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { agentConnect = false } } }
            }
        }
        .sheet(isPresented: $agentChanges) {
            NavigationStack {
                AgentChangesView().toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { agentChanges = false } } }
            }
            .environmentObject(model)
        }
        .task(id: model.counts.all) { hasAgentChanges = model.lib.hasAgentChanges() }
        .sheet(isPresented: $cleaning) {
            NavigationStack {
                CleanupView().toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { cleaning = false } } }
            }
            .environmentObject(model)
        }
    }

    @ViewBuilder private var places: some View {
        Section {
            place(.all, "All Papers", "books.vertical", count: model.counts.all)
            place(.starred, "Starred", "star", count: model.counts.starred)
            place(.mustRead, "Must Read", "bookmark", count: model.counts.mustRead)
            place(.unread, "Unread", "smallcircle.filled.circle", count: model.counts.unread)
            place(.review, "Review", "arrow.triangle.2.circlepath", count: model.reviewCount, badge: true)
                .accessibilityHint("A few of your older highlights to read again each day")
            // only while it has papers (or is shown)
            if !model.trashed.isEmpty || model.source == .trash {
                place(.trash, "Recently Deleted", "trash", count: model.trashed.count)
                    .accessibilityHint("Deleted papers, kept until you delete them for good")
            }
        }
        Section {
            place(.alerts, "New for You", "bell.badge", count: center.newCount, badge: true)
            place(.discover, "Discover New Papers", "globe.europe.africa")
            // Claude or Codex on the Mac, about the whole library (a paper's ⋯ › Agent starts from that paper)
            if styrman.pairing != nil {
                if selection != nil {
                    Button { agentShown = true } label: { placeLabel("Agent", "terminal", count: nil, indent: 0, badge: false) }
                } else {
                    NavigationLink {
                        AgentPanel { id, highlight in AgentPanel.openPaper(id, highlight: highlight) }
                            .navigationTitle("Agent").navigationBarTitleDisplayMode(.inline)
                    } label: { placeLabel("Agent", "terminal", count: nil, indent: 0, badge: false) }
                }
            }
        }
        Section("Folders") {
            ForEach(model.foldersFlat, id: \.folder.id) { item in
                place(.collection(item.folder.id), item.folder.name, item.depth == 0 ? "folder" : "folder.fill", indent: item.depth)
                    .contextMenu {
                        Button("New Subfolder…", systemImage: "folder.badge.plus") {
                            prompt = NameRequest(title: "New Folder", action: "Create") { _ = model.newFolder($0, parent: item.folder.id) }
                        }
                        Button("Rename…", systemImage: "pencil") {
                            prompt = NameRequest(title: "Rename Folder", initial: item.folder.name, action: "Rename") { model.renameFolder(item.folder.id, $0) }
                        }
                        Button("Outline from Highlights…", systemImage: "list.bullet.indent") {
                            OutlineUI.shared.open(model.outlineIDs(folder: item.folder.id), scope: "“\(item.folder.name)”")
                        }
                        Button("Figures…", systemImage: "photo.on.rectangle.angled") {
                            FiguresUI.shared.open(model.outlineIDs(folder: item.folder.id), scope: "“\(item.folder.name)”")
                        }
                        Button("Find Missing Papers…", systemImage: "rectangle.stack.badge.plus") {
                            MissingPapersUI.shared.open(folder: item.folder.id, name: item.folder.name)
                        }
                        Button("Organize…", systemImage: "square.grid.3x1.folder.badge.plus") {
                            CategorizeUI.shared.open(folder: item.folder.id, name: item.folder.name)
                        }
                        Button("Delete Folder", systemImage: "trash", role: .destructive) { model.deleteFolder(item.folder.id) }
                    }
            }
            Button {
                prompt = NameRequest(title: "New Folder", action: "Create") { _ = model.newFolder($0) }
            } label: { Label("New Folder", systemImage: "plus").foregroundStyle(Color.luntaTeal) }
        }
        Section("Smart Folders") {
            ForEach(model.smartFolders) { f in
                place(.smart(f.id), f.name, "gearshape.2")
                    .contextMenu {
                        Button("Edit…", systemImage: "slider.horizontal.3") { editingSmart = f }
                        Button("Delete", systemImage: "trash", role: .destructive) { model.deleteSmartFolder(f.id) }
                    }
            }
            Button { newSmart = true } label: { Label("New Smart Folder", systemImage: "plus").foregroundStyle(Color.luntaTeal) }
        }
        if !model.tags.isEmpty {
            Section("Tags") {
                ForEach(model.tags, id: \.self) { t in
                    place(.tag(t), t, "tag")
                        .contextMenu {
                            Button("Outline from Highlights…", systemImage: "list.bullet.indent") {
                                OutlineUI.shared.open(model.outlineIDs(tag: t), scope: "the tag “\(t)”")
                            }
                            Button("Figures…", systemImage: "photo.on.rectangle.angled") {
                                FiguresUI.shared.open(model.outlineIDs(tag: t), scope: "the tag “\(t)”")
                            }
                        }
                }
            }
        }
        Section {
            Button { managing = true } label: { Label("Manage Folders & Tags…", systemImage: "folder.badge.gearshape") }
            Button { cleaning = true } label: { Label("Clean Up Library…", systemImage: "wand.and.sparkles") }
            Button { CategorizeUI.shared.openLibrary() } label: { Label("Organize Library…", systemImage: "square.grid.3x1.folder.badge.plus") }
            // an agent's proposal to organize papers, synced here, waiting for a yes (Categorize.swift)
            AgentProposalsButton()
            // what agents on a Mac (Claude, Codex…) changed, synced here: only once there is some
            if hasAgentChanges {
                Button { agentChanges = true } label: { Label("Agent Changes…", systemImage: "sparkles") }
            }
            // connect to (or disconnect from) the Mac: paired, or Styrman is on this device
            if AgentAvailability.offered {
                Button { agentConnect = true } label: { Label("Agent on Your Mac…", systemImage: "terminal") }
            }
            Menu {
                ImportMenuItems()
            } label: { Label("Import Library…", systemImage: "square.and.arrow.down.on.square") }
            Button { notesFolder = true } label: { Label("Notes Folder…", systemImage: "note.text") }
            Button { backingUp = true } label: { Label("Back Up & Export…", systemImage: "clock.arrow.circlepath") }
            Button { updateChecks = true } label: { Label("Retraction Checks…", systemImage: "exclamationmark.shield") }
            AppearancePicker().pickerStyle(.menu)
            // the app's own settings live here, beside Appearance (SpotlightIndex.swift)
            SpotlightSettingToggle()
            Button { storage = true } label: {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Library Storage…")
                        if LibraryStorage.stored == .googleDrive {
                            DriveSyncSummary().font(.caption).foregroundStyle(.secondary)
                        } else {
                            Text(LibraryLocation.current(inCloud: model.inCloud).name).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                } icon: { Image(systemName: StorageText.icon(LibraryLocation.current(inCloud: model.inCloud))) }
            }
        }
    }

    @ViewBuilder private func place(_ item: SidebarItem, _ title: String, _ icon: String, count: Int? = nil,
                                    indent: Int = 0, badge: Bool = false) -> some View {
        // papers dragged from the list onto a folder, tag, Starred or Must Read go there
        if selection != nil {
            placeLabel(title, icon, count: count, indent: indent, badge: badge).tag(item)
                .modifier(SidebarPaperDrop(item: item))
        } else {
            NavigationLink(value: item) { placeLabel(title, icon, count: count, indent: indent, badge: badge) }
                .modifier(SidebarPaperDrop(item: item))
        }
    }

    private func placeLabel(_ title: String, _ icon: String, count: Int?, indent: Int, badge: Bool) -> some View {
        HStack {
            Label {
                Text(title)
            } icon: {
                Image(systemName: icon).foregroundStyle(Color.luntaTeal)
            }
            .padding(.leading, CGFloat(indent) * 18)
            Spacer()
            if let count, count > 0 {
                if badge {
                    Text("\(count)").font(.footnote.weight(.semibold).monospacedDigit()).foregroundStyle(.white)
                        .padding(.horizontal, 7).padding(.vertical, 2)
                        .background(Capsule().fill(Color.luntaTealFill))
                } else {
                    Text("\(count)").font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                }
            }
        }
    }
}

struct PaperRow: View {
    let paper: Paper
    var snippet: String?
    /// What the checks found (retracted, corrected, published): a badge.
    var updates: PaperUpdates? = nil
    /// A Google Drive library synced on demand: the files that are in Drive and not on this device
    /// (their pills get a cloud).
    var inDrive: Set<FileKind> = []
    /// Just added and its PDF or reading view still on its way: what is being done.
    var preparing: String? = nil
    /// Just added and its details couldn't be found (its page says why, with Retry).
    var problem: String? = nil

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Group {
                if paper.mustRead {
                    Image(systemName: "bookmark.fill").font(.caption2).foregroundStyle(Color.luntaTeal)
                } else if paper.starred {
                    Image(systemName: "star.fill").font(.caption2).foregroundStyle(Color.luntaCopper)
                } else if !paper.read {
                    Circle().fill(Color.luntaTeal).frame(width: 8, height: 8)
                } else {
                    Color.clear.frame(width: 8, height: 8)
                }
            }
            .frame(width: 12).padding(.top, 6)
            VStack(alignment: .leading, spacing: 4) {
                Text(paper.meta.title.isEmpty ? "Untitled" : paper.meta.title)
                    .font(.body.weight(paper.read ? .regular : .semibold))
                    .lineLimit(3)
                Text([paper.meta.authorLine, paper.meta.journal, paper.meta.year].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                if let snippet, !snippet.isEmpty {
                    Text(snippet.replacingOccurrences(of: "[", with: "").replacingOccurrences(of: "]", with: ""))
                        .font(.caption).foregroundStyle(.secondary).lineLimit(2)
                }
                // wraps: at the largest text sizes the pills are wider than an iPad's list column
                WrapLayout(spacing: 4) {
                    UpdatesPill(updates: updates)
                    if paper.hasEpub { Pill(text: "Read", icon: inDrive.contains(.epub) ? Self.cloud : "book", color: .luntaTeal) }
                    if paper.hasPdf { Pill(text: "PDF", icon: inDrive.contains(.pdf) ? Self.cloud : nil, color: .luntaCopper) }
                    if paper.hasAudio { Pill(text: "Audio", icon: inDrive.contains(.audio) ? Self.cloud : "waveform", color: .purple) }
                    if paper.annotationCount > 0 { Pill(text: "\(paper.annotationCount)", icon: "highlighter", color: .secondary) }
                    if paper.keepFromAi { Pill(text: "Away from AI", icon: "lock.fill", color: .secondary) }
                    if let preparing {
                        HStack(spacing: 4) {
                            ProgressView().controlSize(.mini)
                            Text(preparing).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                    } else if problem != nil {
                        Label("Details not found", systemImage: "exclamationmark.triangle")
                            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
            }
        }
        .padding(.vertical, 4)
        .accessibilityHint(inDrive.isEmpty ? "" : "In Google Drive, downloaded when opened")
    }

    static let cloud = PaperRowCloud.icon
}

struct DiscoverListIOS: View {
    @EnvironmentObject var model: LibraryModel
    var body: some View {
        List {
            Section { BeyondBanner().listRowInsets(EdgeInsets()).listRowBackground(Color.clear) }
            if model.discovering {
                HStack { Spacer(); ProgressView("Searching OpenAlex…"); Spacer() }
            } else if let e = model.discoverError {
                Text(e).foregroundStyle(.secondary)
            } else if model.discoverResults.isEmpty {
                Text(model.discoverQuery.isEmpty ? "Type in the search field and tap Search." : "No results. Try other words.")
                    .foregroundStyle(.secondary)
            } else {
                ForEach(model.discoverResults) { hit in
                    NavigationLink { DiscoverDetail(hit: hit) } label: { DiscoverRow(hit: hit) }
                }
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Color.luntaTeal.opacity(0.05))
    }
}

struct ShareTargetIOS: Identifiable { let id: String }
/// Several papers for a sheet (Folders & Tags…, Share…).
struct PaperIDs: Identifiable { let ids: [String]; var id: String { ids.joined(separator: ",") } }

/// The swipe actions and context menu of a paper in the list (iPhone and iPad). The iPad's list
/// gives its context menu for the papers selected instead (`menu` false: iPadLibrary, PaperMenuItems).
struct PaperRowActions: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.libraryUndo) private var undo
    let paper: Paper
    @Binding var deleting: Paper?
    @Binding var organizing: ShareTargetIOS?
    @Binding var sharing: ShareTargetIOS?
    @Binding var prompt: NameRequest?
    var menu = true

    func body(content: Content) -> some View {
        let p = paper
        content
            // only from the right, so a swipe in from the left can't change a paper by accident
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                Button { deleting = p } label: { Label("Delete", systemImage: "trash") }
                    .tint(.red)
                Button { organizing = ShareTargetIOS(id: p.id) } label: { Label("Folders & Tags", systemImage: "folder") }
                    .tint(.luntaTealFill)
                Button { model.toggleStar(p, undo: undo) } label: { Label(p.starred ? "Unstar" : "Star", systemImage: p.starred ? "star.slash" : "star") }
                    .tint(.luntaCopper)
                Button { model.toggleMustRead(p, undo: undo) } label: { Label(p.mustRead ? "Not Must Read" : "Must Read", systemImage: p.mustRead ? "bookmark.slash" : "bookmark") }
                    .tint(.luntaTealFill)
                Button { model.setRead(p, !p.read, undo: undo) } label: { Label(p.read ? "Unread" : "Read", systemImage: p.read ? "circle" : "checkmark.circle") }
                    .tint(.gray)
            }
            // to a folder or tag in the sidebar, another window, or another app (PaperDragDrop.swift)
            .modifier(PaperRowDrag(paper: p))
            .contextMenu {
                if menu {
                    PaperMenuItems(ids: [p.id], prompt: $prompt,
                                   organize: { _ in organizing = ShareTargetIOS(id: p.id) },
                                   share: { _ in sharing = ShareTargetIOS(id: p.id) },
                                   delete: { _ in deleting = p })
                }
            }
    }
}

/// A paper's context menu, or the menu of several selected together (iPad: ⌘- or ⇧-click, Select):
/// the same actions for all of them at once. Each edit can be undone (LibraryUndo.swift).
struct PaperMenuItems: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.libraryUndo) private var undo
    let ids: [String]
    @Binding var prompt: NameRequest?
    let organize: ([String]) -> Void
    let share: ([String]) -> Void
    let delete: ([String]) -> Void

    var body: some View {
        let ps = ids.compactMap { model.paper($0) }
        let ids = ps.map(\.id)
        let one = ps.count == 1 ? ps.first : nil
        let allStarred = ps.allSatisfy(\.starred), allMust = ps.allSatisfy(\.mustRead), allRead = ps.allSatisfy(\.read)
        let allKept = ps.allSatisfy(\.keepFromAi)
        if !ps.isEmpty {
            // iPad: beside the library or the paper being read (Scenes.swift)
            if let one { OpenInNewWindowButton(id: one.id, divider: true) }
            Button(allStarred ? "Unstar" : "Star", systemImage: allStarred ? "star.slash" : "star") { model.setStarred(ids, !allStarred, undo: undo) }
            Button(allMust ? "Remove from Must Read" : "Must Read", systemImage: allMust ? "bookmark.slash" : "bookmark") { model.setMustRead(ids, !allMust, undo: undo) }
            Button(allRead ? "Mark as Unread" : "Mark as Read", systemImage: allRead ? "circle" : "checkmark.circle") { model.setRead(ids, !allRead, undo: undo) }
            // a confidential paper (a manuscript under review): no AI model or agent, Spotlight or Siri sees it
            Toggle(isOn: Binding(get: { allKept }, set: { model.setKeepFromAI(ids, $0, undo: undo) })) {
                Label("Keep Away from AI", systemImage: "lock")
            }
            Divider()
            Button("Folders & Tags…", systemImage: "folder") { organize(ids) }
            Button("Outline from Highlights…", systemImage: "list.bullet.indent") {
                OutlineUI.shared.open(ids, scope: one != nil ? "this paper" : "the \(ids.count) papers selected")
            }
            Button("Figures…", systemImage: "photo.on.rectangle.angled") {
                FiguresUI.shared.open(ids, scope: one != nil ? "this paper" : "the \(ids.count) papers selected")
            }
            Button("Selected Publications…", systemImage: "list.number") { SelectedPublicationsUI.shared.open(ids) }
            FolderMenu(ids: ids) {
                prompt = NameRequest(title: "New Folder", action: "Create") { model.newFolder($0, with: ids, undo: undo) }
            }
            TagMenu(ids: ids) {
                prompt = NameRequest(title: "New Tag", action: "Add") { model.setTag(ids, $0, true, undo: undo) }
            }
            if case .collection(let cid) = model.source {
                Button("Remove from This Folder", systemImage: "folder.badge.minus") { model.setMembership(ids, collection: cid, false, undo: undo) }
            }
            Button("Share…", systemImage: "square.and.arrow.up") { share(ids) }
            Button("Copy \\cite", systemImage: "doc.on.doc") { model.copyLatexCite(ids) }
            // the paper's link in the apps (lunta://open?id=…), to paste into notes or a message
            if let one { Button("Copy Link", systemImage: "link") { copyText("lunta://open?id=\(one.id)") } }
            DownloadMenuItems(ids: ids)
            ListenMenuItems(ids: ids)
            if let one { Menu("Watch", systemImage: "bell") { WatchMenu(paper: one) } }
            Menu("Check", systemImage: "checkmark.seal") {
                Button("Retractions and Published Version", systemImage: "exclamationmark.shield") { Task { await model.checkUpdates(ids) } }
                if let one, one.hasEpub || one.hasPdf {
                    Button("This Paper's References", systemImage: "list.number") { Task { await model.checkPaperReferences(one.id) } }
                }
            }
            Divider()
            Button(one != nil ? "Delete Paper…" : "Delete \(ids.count) Papers…", systemImage: "trash", role: .destructive) { delete(ids) }
        }
    }
}

/// The library's search field (not on New for You, which is a feed).
struct LibrarySearch: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    let enabled: Bool
    func body(content: Content) -> some View {
        if enabled {
            content.searchable(text: $model.query, prompt: model.source == .discover ? "Search new papers, then tap Search" : "Titles, authors, full text, notes")
                .modifier(RecentSearchSuggestions())
                .onSubmit(of: .search) { if model.source != .discover { RecentSearches.shared.remember(model.query) } }
        } else {
            content
        }
    }
}
