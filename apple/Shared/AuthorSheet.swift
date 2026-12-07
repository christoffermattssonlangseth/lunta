// An author's name tapped on the reading view's title page: their papers in the library, their papers
// on OpenAlex (added with one tap, as in Discover), and Follow, so their new papers come to For You.
// The person is looked up through this paper's own author list on OpenAlex (core: author_works), so
// a common name finds the right person.

import SwiftUI
import LuntaCore

/// The name tapped.
struct AuthorQuery: Identifiable, Equatable {
    let name: String
    var id: String { name }
}

struct AuthorSheet: View {
    let query: AuthorQuery
    /// The paper the name was read in.
    let paperID: String
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var watches = WatchCenter.shared
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL

    @State private var inLibrary: [Paper] = []
    @State private var found: AuthorWorks?
    @State private var looking = false
    @State private var failed: String?

    var body: some View {
        NavigationStack {
            List {
                Section {
                    if inLibrary.isEmpty {
                        Text("None of their papers are in your library.").foregroundStyle(.secondary)
                    }
                    ForEach(inLibrary, id: \.id) { p in
                        HStack(alignment: .top) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(p.meta.title).font(.body.weight(.medium)).lineLimit(3)
                                Text([p.meta.journal, p.meta.year].filter { !$0.isEmpty }.joined(separator: " · "))
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer(minLength: 6)
                            if p.id != paperID { OpenAddedPaper(id: p.id, compact: true).tint(.luntaTeal) }
                        }
                    }
                } header: { Text("In your library") }

                Section {
                    if looking {
                        HStack(spacing: 8) { ProgressView().controlSize(.small); Text("Looking them up on OpenAlex…").foregroundStyle(.secondary) }
                    } else if let failed {
                        Label(failed, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary)
                        Button("Try Again") { Task { await lookUp() } }
                    } else if let f = found {
                        if f.openalex.isEmpty {
                            Text("OpenAlex has no author by this name.").foregroundStyle(.secondary)
                        } else {
                            about(f)
                            ForEach(Array(f.hits.filter { $0.inLibrary != paperID }.enumerated()), id: \.offset) { DiscoverRow(hit: $0.element) }
                        }
                    } else {
                        Button {
                            Task { await lookUp() }
                        } label: { Label("Search for Their Papers on OpenAlex", systemImage: "magnifyingglass") }
                    }
                } header: { Text("On OpenAlex") } footer: {
                    if found == nil && !looking {
                        Text("Sends the name and this paper's DOI to OpenAlex, the open catalogue of scholarly papers.")
                    }
                }
            }
            .navigationTitle(query.name)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .primaryAction) { followButton }
            }
        }
        #if os(iOS)
        .presentationDetents([.medium, .large])
        #else
        .frame(minWidth: 480, minHeight: 460)
        #endif
        .accessibilityIdentifier("author-sheet")
        .task { findInLibrary() }
    }

    @ViewBuilder private func about(_ f: AuthorWorks) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if f.name.caseInsensitiveCompare(query.name) != .orderedSame { Text(f.name).font(.headline) }
            Text([f.institution, f.worksCount > 0 ? "\(f.worksCount) works" : ""].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.callout).foregroundStyle(.secondary)
            HStack(spacing: 14) {
                if !f.orcid.isEmpty, let u = URL(string: "https://orcid.org/\(f.orcid)") { Link("ORCID", destination: u) }
                if let u = URL(string: "https://openalex.org/authors/\(f.openalex)") { Link("OpenAlex", destination: u) }
            }
            .font(.callout)
            if !f.throughPaper {
                Text("Found by name only (this paper isn't on OpenAlex yet), so it may be someone else with the same name.")
                    .font(.footnote).foregroundStyle(.orange)
            }
        }
        .padding(.vertical, 2)
    }

    private var followValue: String {
        guard let f = found else { return query.name }
        return !f.orcid.isEmpty ? f.orcid : (!f.openalex.isEmpty ? f.openalex : query.name)
    }

    private var following: Bool {
        let keys = [query.name, found?.orcid ?? "", found?.openalex ?? "", found?.name ?? ""].filter { !$0.isEmpty }
        return watches.watches.contains { w in w.kind == .author && keys.contains { w.value.caseInsensitiveCompare($0) == .orderedSame } }
    }

    @ViewBuilder private var followButton: some View {
        if following {
            Label("Following", systemImage: "checkmark").labelStyle(.titleAndIcon).foregroundStyle(.secondary)
        } else {
            Button {
                watches.add(Watch(kind: .author, value: followValue, label: found?.name ?? query.name))
            } label: { Label("Follow", systemImage: "person.badge.plus") }
            .help("Their new papers come to For You")
        }
    }

    private func findInLibrary() {
        let lib = model.lib
        let name = query.name
        let hits = (try? lib.search(query: "\"\(name)\"", limit: 200)) ?? (try? lib.search(query: name, limit: 200)) ?? []
        var seen = Set<String>()
        inLibrary = hits.map(\.paper).filter { p in
            seen.insert(p.id).inserted && p.meta.authors.contains { Self.samePerson($0, name) }
        }
        .sorted { ($0.id == paperID ? 1 : 0, $1.meta.year) < ($1.id == paperID ? 1 : 0, $0.meta.year) }
    }

    private func lookUp() async {
        looking = true
        failed = nil
        let lib = model.lib
        let name = query.name
        let doi = model.paper(paperID)?.meta.doi ?? ""
        do {
            found = try await Task.detached { try lib.authorWorks(name: name, doi: doi, limit: 30) }.value
        } catch {
            failed = "OpenAlex couldn't be reached: \(error.readable)"
        }
        looking = false
    }

    /// The same person's name: equal without accents and case, or the same surname and first initial.
    static func samePerson(_ a: String, _ b: String) -> Bool {
        func words(_ s: String) -> [String] {
            s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil)
                .split { !$0.isLetter }.map(String.init)
        }
        let (x, y) = (words(a), words(b))
        guard !x.isEmpty, !y.isEmpty else { return false }
        if x == y { return true }
        return x.count > 1 && y.count > 1 && x.last == y.last && x[0].first == y[0].first
    }
}
