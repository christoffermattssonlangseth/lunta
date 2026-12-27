import SwiftUI
import LuntaCore

// Linked findings: two highlights, in one paper or two, linked as findings that disagree, agree,
// or where one extends the other, with a note about why (core/src/links.rs; synced through the
// change log). The highlight's editor lists its links and links it to another (Link to Finding…);
// the paper's info lists the paper's links.

extension LinkRelation {
    var symbol: String {
        switch self {
        case .disagrees: "arrow.left.arrow.right"
        case .agrees: "equal"
        case .extends: "arrow.right"
        }
    }

    var tint: Color {
        switch self {
        case .disagrees: .red
        case .agrees: .green
        case .extends: .blue
        }
    }
}

/// Opens the paper at a highlight (the other side of a link): on the Mac its reader window, on
/// iPhone and iPad the reader (after the sheet it was asked from has gone).
@MainActor
enum LinkedFindingOpener {
    #if os(macOS)
    static func open(_ a: Annotation, openWindow: OpenWindowAction) {
        HighlightJump.request(paper: a.paperId, annotation: a.id)
        openWindow(value: a.paperId)
    }
    #else
    static func open(_ a: Annotation, from current: String?) {
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(400))
            if a.paperId != current { ReadPaper.post(a.paperId) }
            HighlightJump.request(paper: a.paperId, annotation: a.id)
        }
    }
    #endif
}

/// One linked finding: the relation as this highlight sees it, the other paper and its quote, the note.
struct LinkedFindingRow: View {
    let finding: LinkedFinding
    /// Shown in the paper's info: which of this paper's highlights it starts from.
    var showsThis = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if showsThis {
                Text("“\(Self.short(finding.highlight.quote))”").font(.callout).italic().lineLimit(2)
            }
            Label {
                Text("\(finding.relationLabel) \(finding.highlight.paperId == finding.other.paperId ? "a passage in this paper" : finding.otherLabel)")
                    .font(.callout.weight(.semibold))
            } icon: {
                Image(systemName: finding.link.relation.symbol).foregroundStyle(finding.link.relation.tint)
            }
            Text("“\(Self.short(finding.other.quote))”").font(.callout).italic().foregroundStyle(.secondary).lineLimit(3)
            if finding.highlight.paperId != finding.other.paperId, !finding.otherTitle.isEmpty {
                Text(finding.otherTitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            if !finding.link.note.isEmpty {
                Text(finding.link.note).font(.callout)
            }
        }
        .accessibilityElement(children: .combine)
    }

    static func short(_ s: String) -> String {
        let t = s.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return t.count > 240 ? String(t.prefix(240)) + "…" : t
    }
}

/// The highlight editor's Linked Findings: its links, and Link to Finding….
struct LinkedFindingsSection: View {
    @EnvironmentObject var model: LibraryModel
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    let annotation: Annotation
    /// Closes the editor (before the reader goes to the other highlight).
    var close: () -> Void
    @State private var links: [LinkedFinding] = []
    @State private var picking = false
    @State private var editing: LinkedFinding?

    var body: some View {
        Section {
            ForEach(links, id: \.link.id) { f in
                HStack(alignment: .top) {
                    LinkedFindingRow(finding: f)
                    Spacer(minLength: 8)
                    Menu {
                        Button("Open") { open(f.other) }
                        Button("Edit Link…") { editing = f }
                        Button("Remove Link", role: .destructive) {
                            try? model.lib.deleteLink(id: f.link.id)
                            reload()
                        }
                    } label: { Image(systemName: "ellipsis.circle") }
                    .buttonStyle(.borderless).fixedSize()
                    .accessibilityLabel("Link Options")
                }
                .contentShape(Rectangle())
                .onTapGesture { open(f.other) }
            }
            Button("Link to Finding…") { picking = true }
        } header: {
            Text("Linked Findings")
        }
        .onAppear(perform: reload)
        .sheet(isPresented: $picking, onDismiss: reload) {
            LinkFindingPicker(from: annotation)
        }
        .sheet(item: Binding(get: { editing.map { EditingLink(finding: $0) } }, set: { editing = $0?.finding }), onDismiss: reload) { e in
            NavigationStack { LinkDetailsForm(from: e.finding.highlight, to: e.finding.other, existing: e.finding) { } }
        }
    }

    private func reload() { links = model.lib.linksFor(highlight: annotation.id) }

    private func open(_ other: Annotation) {
        close()
        #if os(macOS)
        LinkedFindingOpener.open(other, openWindow: openWindow)
        #else
        LinkedFindingOpener.open(other, from: annotation.paperId)
        #endif
    }
}

private struct EditingLink: Identifiable {
    let finding: LinkedFinding
    var id: String { finding.link.id }
}

/// Link to Finding…: another highlight from the library (search by words in it, its note or its
/// paper), then the relation and a note.
struct LinkFindingPicker: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    let from: Annotation
    @State private var query = ""
    @State private var chosen: Annotation?
    @State private var showsChosen = false
    /// Paper titles looked up while listing (not state: no redraw needed).
    @State private var titleCache = TitleCache()

    private var candidates: [Annotation] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let found = model.lib.findAnnotations(filter: AnnotationFilter(paper: nil, color: nil, tag: nil, collection: nil, query: q.isEmpty ? nil : q))
        var list = found.filter { $0.id != from.id && !$0.isExplanation && !$0.isPaperNote }
        // words that are in a paper's title or authors: that paper's highlights too
        if !q.isEmpty {
            let words = q.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
            let all = model.lib.papers(filter: PaperFilter(collection: nil, tag: nil, starredOnly: false, unreadOnly: false), sort: .added)
            let papers = all.filter { p in
                let hay = (p.meta.title + " " + p.meta.authors.joined(separator: " ")).lowercased()
                return words.allSatisfy { hay.contains($0) }
            }.prefix(20)
            let have = Set(list.map(\.id))
            for p in papers {
                list += model.annotations(p.id).filter { $0.id != from.id && !have.contains($0.id) && !$0.isExplanation && !$0.isPaperNote }
            }
        }
        return Array(list.prefix(150))
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Text("“\(LinkedFindingRow.short(from.quote))”").font(.callout).italic().lineLimit(3)
                } header: { Text("Link this highlight") }
                Section {
                    let list = candidates
                    if list.isEmpty {
                        Text(query.isEmpty ? "No other highlights yet." : "No highlights match.").foregroundStyle(.secondary)
                    }
                    ForEach(list) { a in
                        Button { chosen = a; showsChosen = true } label: { CandidateRow(annotation: a, title: title(a.paperId)) }
                            .buttonStyle(.plain)
                    }
                } header: { Text("To a highlight") }
            }
            .searchable(text: $query, prompt: "Words, a note or a paper")
            .navigationTitle("Link to Finding")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
            .navigationDestination(isPresented: $showsChosen) {
                if let a = chosen { LinkDetailsForm(from: from, to: a, existing: nil) { dismiss() } }
            }
        }
        #if os(macOS)
        .frame(minWidth: 480, minHeight: 520)
        #endif
    }

    private func title(_ paper: String) -> String {
        if let t = titleCache.titles[paper] { return t }
        let t = model.lib.paper(id: paper)?.meta.title ?? ""
        titleCache.titles[paper] = t
        return t
    }
}

private final class TitleCache { var titles: [String: String] = [:] }

private struct CandidateRow: View {
    let annotation: Annotation
    let title: String

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Circle().fill(HighlightColor(rawValue: annotation.color)?.color ?? .yellow).frame(width: 8, height: 8)
                Text("“\(LinkedFindingRow.short(annotation.quote))”").font(.callout).lineLimit(3)
            }
            if !annotation.note.isEmpty { Text(annotation.note).font(.caption).lineLimit(2) }
            if !title.isEmpty { Text(title).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
        }
        .contentShape(Rectangle())
    }
}

/// What the first highlight of the form does to the second: a link's relation and its direction.
enum LinkChoice: String, CaseIterable, Identifiable {
    case disagrees, agrees, extends, extendedBy
    var id: String { rawValue }

    var title: String {
        switch self {
        case .disagrees: "Disagrees with"
        case .agrees: "Agrees with"
        case .extends: "Extends"
        case .extendedBy: "Is extended by"
        }
    }

    var relation: LinkRelation {
        switch self {
        case .disagrees: .disagrees
        case .agrees: .agrees
        case .extends, .extendedBy: .extends
        }
    }

    init(_ f: LinkedFinding) {
        switch f.link.relation {
        case .disagrees: self = .disagrees
        case .agrees: self = .agrees
        case .extends: self = f.outgoing ? .extends : .extendedBy
        }
    }
}

/// The relation and the note of a link: a new one (`existing` nil) or one to change. It reads
/// from `from` to `to` ("this finding disagrees with that one").
struct LinkDetailsForm: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    let from: Annotation
    let to: Annotation
    let existing: LinkedFinding?
    var done: () -> Void
    @State private var choice: LinkChoice = .disagrees
    @State private var note = ""
    @State private var problem: String?

    var body: some View {
        Form {
            Section {
                Text("“\(LinkedFindingRow.short(from.quote))”").font(.callout).italic().lineLimit(4)
                Picker("This finding", selection: $choice) {
                    ForEach(LinkChoice.allCases) { c in Text(c.title).tag(c) }
                }
                Text("“\(LinkedFindingRow.short(to.quote))”").font(.callout).italic().lineLimit(4)
            }
            Section("Why") {
                TextField("A note about why (optional)", text: $note, axis: .vertical).lineLimit(2...8)
            }
            if let problem { Text(problem).foregroundStyle(.red).font(.callout) }
        }
        .formStyle(.grouped)
        .navigationTitle(existing == nil ? "New Link" : "Edit Link")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .toolbar {
            if existing != nil { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
            ToolbarItem(placement: .confirmationAction) {
                Button(existing == nil ? "Link" : "Save") { save() }
            }
        }
        .onAppear {
            guard let e = existing else { return }
            choice = LinkChoice(e)
            note = e.link.note
        }
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 360)
        #endif
    }

    private func save() {
        do {
            // one link per pair: linking it again (either way round) changes the link there is
            if choice == .extendedBy {
                _ = try model.lib.addLink(from: to.id, to: from.id, relation: .extends, note: note)
            } else {
                _ = try model.lib.addLink(from: from.id, to: to.id, relation: choice.relation, note: note)
            }
            dismiss(); done()
        } catch {
            problem = "The link couldn't be saved: \(error.localizedDescription)"
        }
    }
}

/// The paper's info: its highlights' linked findings.
struct PaperLinksSection: View {
    @EnvironmentObject var model: LibraryModel
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    let paperID: String

    var body: some View {
        let links = model.lib.paperLinks(paper: paperID)
        if !links.isEmpty {
            Card(title: "Linked Findings") {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(links, id: \.link.id) { f in
                        Button {
                            #if os(macOS)
                            LinkedFindingOpener.open(f.other, openWindow: openWindow)
                            #else
                            LinkedFindingOpener.open(f.other, from: nil)
                            #endif
                        } label: {
                            LinkedFindingRow(finding: f, showsThis: true).frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(.plain).pointerCue()
                    }
                }
            }
        }
    }
}
