import SwiftUI
import LuntaCore

/// Navigation value that opens a paper in the reader (a plain id opens its info page).
struct ReadTarget: Hashable { let id: String }

/// Paper details: metadata, abstract, Find PDF, Make Reading View, citations.
struct PaperInfoView: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @Environment(\.libraryUndo) private var undo
    let paperID: String
    let embedded: Bool
    /// From the paper list: show a Read button that opens the reader.
    var canRead = false
    @State private var busy: String?
    @State private var note: String?
    @State private var copied = false
    @State private var editing = false
    @State private var sharing = false
    @State private var deleting: Paper?
    @State private var choosingPDF = false
    @State private var pendingPDF: PendingPDF?
    @State private var remakeRequest: RemakeRequest?

    var body: some View {
        if let p = model.paper(paperID) {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    // a long journal name ("Advances in Neural Information Processing Systems 35")
                    // shortens; at its full width it made the page wider than the screen
                    HStack(spacing: 6) {
                        if !p.meta.journal.isEmpty { Pill(text: p.meta.journal, color: .luntaTeal, truncates: true) }
                        if !p.meta.year.isEmpty { Pill(text: p.meta.year, color: .secondary).layoutPriority(1) }
                    }
                    Text(p.meta.title).font(.title3.weight(.bold)).textSelection(.enabled)
                    if !p.meta.authors.isEmpty {
                        Text(p.meta.authors.joined(separator: ", ")).font(.subheadline).foregroundStyle(.secondary).lineLimit(5)
                    }
                    // just added: its details, PDF and reading view on their way
                    AddingStatus(paperID: p.id)
                    actions(p)
                    PaperDownloadLine(paperID: p.id)
                    if !p.hasPdf {
                        Button { choosingPDF = true } label: { Label("Have the PDF? Add it from Files…", systemImage: "doc.badge.plus") }
                            .font(.callout).tint(.luntaTeal)
                    }
                    if p.hasEpub {
                        // replaces the reading view there is: asks first (progress and the result just below)
                        Button { remakeRequest = RemakeRequest(ids: [p.id], existing: 1) } label: {
                            Label("Remake Reading View…", systemImage: "wand.and.stars")
                        }
                        .font(.callout).tint(.luntaTeal)
                        .disabled(busy != nil)
                    }
                    if let busy { HStack { ProgressView(); Text(busy).font(.footnote).foregroundStyle(.secondary) } }
                    if let note { Text(note).font(.footnote).foregroundStyle(.secondary) }
                    else if !p.hasEpub, ConversionGuard.shared.stoppedApp(p.id) {
                        Text(ConversionGuard.stoppedNote).font(.footnote).foregroundStyle(.secondary)
                    }
                    FreeToReadNote(paper: p)
                    LibraryAccessRow(paper: p)   // LibraryAccessViews.swift
                    if !p.meta.abstractText.isEmpty {
                        Card(title: "Abstract") { Text(p.meta.abstractText).font(.callout).lineSpacing(3).textSelection(.enabled) }
                    }
                    // a model's summary of this paper, if one was written (PaperSummary.swift)
                    PaperSummarySection(paperID: p.id)
                    // its highlights' links to findings in other papers (LinkedFindings.swift)
                    PaperLinksSection(paperID: p.id)
                    // Cited By, References, Similar from OpenAlex, when opened (ConnectedPapers.swift)
                    ConnectedCard(paper: p)
                    Card(title: "Folders & Tags") {
                        PaperFolders(paper: p)
                        if !p.tags.isEmpty {
                            TagChips(tags: p.tags.sorted()) { _ in true } toggle: { t, on in model.setTag([p.id], t, on, undo: undo) }
                        }
                    }
                    Card(title: "Cite") {
                        WrapLayout(spacing: 8) {
                            ForEach([("APA", CitationStyle.apa), ("Vancouver", .vancouver), ("Nature", .nature)], id: \.0) { name, style in
                                Button(name) {
                                    UIPasteboard.general.string = model.citation(p.id, style)
                                    copied = true
                                }
                                .buttonStyle(.bordered)
                            }
                            Menu("More") {
                                ForEach(citationStyles().filter { ![.apa, .vancouver, .nature].contains($0.style) }, id: \.key) { st in
                                    Button(st.name) {
                                        UIPasteboard.general.string = model.citation(p.id, st.style)
                                        copied = true
                                    }
                                }
                            }
                            .buttonStyle(.bordered)
                        }
                        if copied { Text("Copied to the clipboard.").font(.caption).foregroundStyle(.secondary) }
                        CiteKeyRow(paper: p)
                        // a paper that describes software: the version used, cited next to it (SoftwareVersions.swift)
                        if model.lib.softwareVersions(paper: p.id).isEmpty { AddSoftwareVersionButton(paper: p) }
                    }
                    SoftwareVersionsCard(paper: p)
                    if !p.meta.doi.isEmpty, let u = URL(string: "https://doi.org/\(p.meta.doi)") {
                        Link("Open publisher page", destination: u).font(.callout)
                    }
                    if p.hasPdf {
                        Button { choosingPDF = true } label: { Label("Replace PDF…", systemImage: "doc.badge.plus") }
                            .font(.callout).tint(.luntaTeal)
                    }
                    Button(role: .destructive) { deleting = p } label: { Label("Delete Paper", systemImage: "trash") }
                        .font(.callout).padding(.top, 8)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
            }
            .navigationTitle(embedded ? "" : "Paper")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if !embedded { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
                ToolbarItem(placement: .topBarLeading) {
                    Button { model.toggleStar(p, undo: undo) } label: { Image(systemName: p.starred ? "star.fill" : "star") }
                        .tint(.luntaCopper)
                }
                ToolbarItem(placement: .topBarLeading) {
                    Button { model.toggleMustRead(p, undo: undo) } label: { Image(systemName: p.mustRead ? "bookmark.fill" : "bookmark") }
                        .tint(.luntaTeal)
                        .accessibilityLabel(p.mustRead ? "Remove from Must Read" : "Must Read")
                }
                ToolbarItem(placement: .topBarLeading) {
                    Button { editing = true } label: { Image(systemName: "pencil") }
                }
                ToolbarItem(placement: .topBarLeading) {
                    Button { sharing = true } label: { Image(systemName: "square.and.arrow.up") }
                }
            }
            .modifier(DeletePaperConfirm(paper: $deleting) { dismiss() })
            .fileImporter(isPresented: $choosingPDF, allowedContentTypes: [.pdf]) { r in
                if case .success(let url) = r { model.offerPDF(url, to: p, pending: $pendingPDF) }
            }
            .modifier(ReplacePDFConfirm(pending: $pendingPDF))
            .modifier(RemakeReadingViewAlert(request: $remakeRequest) { _ in
                run("Remaking the reading view…") {
                    note = await model.makeReadingView(p.id) ? "Reading view remade."
                        : "Couldn’t make the reading view again; the current one is kept."
                    model.reload()
                }
            })
            .sheet(isPresented: $editing) { MetadataEditor(paperID: paperID).environmentObject(model) }
            .sheet(isPresented: $sharing) {
                ScrollView { SharePanel(ids: [paperID]) }.environmentObject(model).presentationDetents([.medium, .large])
            }
        }
    }

    @ViewBuilder
    private func actions(_ p: Paper) -> some View {
        WrapLayout(spacing: 10) {
            if canRead && (p.hasEpub || p.hasPdf) {
                NavigationLink(value: ReadTarget(id: p.id)) {
                    Label("Read", systemImage: "book").frame(minWidth: 90)
                }
                .buttonStyle(.borderedProminent).tint(.luntaTealFill).controlSize(.large)
            }
            if !p.hasPdf {
                Button {
                    run("Searching open-access sources…") {
                        if let s = await model.findPDF(p.id) { note = "PDF found via \(s)." }
                        else if model.freeToRead[p.id] != nil { note = nil }   // FreeToReadNote says where
                        else { note = "No open-access PDF found. Download it from the publisher, then add it from Files (or share it to Lunta)." }
                    }
                } label: { Label("Find PDF", systemImage: "magnifyingglass") }
                .disabled(model.preparing[p.id] != nil)   // (just added: its PDF and reading view on their way)
                .buttonStyle(canRead && p.hasEpub ? AnyButtonStyle(.bordered) : AnyButtonStyle(.borderedProminent)).tint(canRead && p.hasEpub ? .luntaTeal : .luntaTealFill)
            }
            if !p.hasEpub && (p.hasPdf || !p.meta.pmcid.isEmpty || !p.meta.doi.isEmpty) {
                Button {
                    run("Making reading view…") {
                        note = await model.makeReadingView(p.id) ? "Reading view ready." : "No open full text found for this paper."
                        model.reload()
                    }
                } label: { Label("Reading View", systemImage: "wand.and.stars") }
                .disabled(model.preparing[p.id] != nil)
                .buttonStyle(.bordered)
            }
        }
        .disabled(busy != nil)
    }

    private func run(_ label: String, _ op: @escaping () async -> Void) {
        busy = label
        Task { await op(); busy = nil }
    }
}

/// Asks before deleting a paper: it goes to Recently Deleted on every device, to be put back from
/// there (or with Undo) until it is deleted for good (RecentlyDeleted.swift).
struct DeletePaperConfirm: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.libraryUndo) private var undo
    @Binding var paper: Paper?
    var after: () -> Void = {}

    func body(content: Content) -> some View {
        content.confirmationDialog("Move “\(paper?.meta.title ?? "")” to Recently Deleted?",
                                   isPresented: Binding(get: { paper != nil }, set: { if !$0 { paper = nil } }),
                                   titleVisibility: .visible) {
            Button("Delete Paper", role: .destructive) {
                if let p = paper { model.delete([p.id], undo: undo); paper = nil; after() }
            }
            Button("Cancel", role: .cancel) { paper = nil }
        } message: {
            Text("You can put it back later.")
        }
    }
}

/// Deleting the papers selected (iPad: a selection, Select's Delete, the Paper menu): asked first,
/// with how many. They go to Recently Deleted; Undo puts them back (LibraryUndo.swift).
struct DeletePapersConfirm: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.libraryUndo) private var undo
    @Binding var ids: [String]?
    var after: ([String]) -> Void = { _ in }

    func body(content: Content) -> some View {
        let n = ids?.count ?? 0
        let one = n == 1 ? ids.flatMap { $0.first }.flatMap(model.paper) : nil
        content.confirmationDialog(one.map { "Move “\($0.meta.title)” to Recently Deleted?" } ?? "Move \(n) Papers to Recently Deleted?",
                                   isPresented: Binding(get: { ids?.isEmpty == false }, set: { if !$0 { ids = nil } }),
                                   titleVisibility: .visible) {
            Button(n == 1 ? "Delete Paper" : "Delete \(n) Papers", role: .destructive) {
                if let d = ids { model.delete(d, undo: undo); ids = nil; after(d) }
            }
            Button("Cancel", role: .cancel) { ids = nil }
        } message: {
            Text(n == 1 ? "You can put it back later." : "You can put them back later.")
        }
    }
}
