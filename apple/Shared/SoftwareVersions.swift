import SwiftUI
import LuntaCore

/// The software versions kept with a paper that describes a tool (core: `software`): the exact
/// release used ("Scanpy 1.9.3, used on 12 March 2026"), each citable next to the paper, in
/// Word and Google Docs, BibTeX (`@software`), RIS and the journal styles. Synced.
struct SoftwareVersionsCard: View {
    @EnvironmentObject var model: LibraryModel
    let paper: Paper
    @State private var editing: SoftwareVersion?
    @State private var copied: String?

    var body: some View {
        let entries = model.lib.softwareVersions(paper: paper.id)
        let cited = model.lib.softwarePapers(paper: paper.id)
        if !entries.isEmpty {
            Card(title: "Software") {
                ForEach(Array(entries.enumerated()), id: \.element.id) { i, e in
                    let work = cited.first { $0.id.hasSuffix("~sw-" + e.id) }
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text([e.name, e.version].filter { !$0.isEmpty }.joined(separator: " ")).font(.callout.weight(.medium))
                            Text(Self.details(e, key: work?.citeKey ?? "")).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                        }
                        Spacer(minLength: 8)
                        if copied == e.id { Image(systemName: "checkmark").foregroundStyle(.secondary) }
                        Menu {
                            if let work {
                                Button("Copy Citation (APA)") { copyText(model.citation(work.id, .apa)); copied = e.id }
                                Button("Copy \\cite{\(work.citeKey)}") { model.copyLatexCite([work.id]); copied = e.id }
                                Button("Copy BibTeX") { copyText(model.lib.exportBibtex(ids: [work.id])); copied = e.id }
                            }
                            Divider()
                            Button("Edit…") { editing = e }
                            Button("Delete", role: .destructive) { remove(i) }
                        } label: { Image(systemName: "ellipsis.circle") }
                            .menuStyle(.borderlessButton)
                            .fixedSize()
                            .accessibilityLabel("Software version options")
                    }
                }
                AddSoftwareVersionButton(paper: paper)
            }
            .sheet(item: $editing) { e in
                SoftwareVersionEditor(paper: paper, entry: e).environmentObject(model)
            }
        }
    }

    /// "used 12 Mar 2026 · 10.5281/zenodo.7552986 · \cite{…}"
    static func details(_ e: SoftwareVersion, key: String) -> String {
        var parts: [String] = []
        if !e.used.isEmpty { parts.append("used " + Self.shownDate(e.used)) }
        if !e.doi.isEmpty { parts.append(e.doi) } else if !e.url.isEmpty { parts.append(e.url) }
        if !key.isEmpty { parts.append(key) }
        return parts.joined(separator: " · ")
    }

    static func shownDate(_ iso: String) -> String {
        guard let d = SoftwareVersionEditor.isoDay.date(from: iso) else { return iso }
        return d.formatted(date: .abbreviated, time: .omitted)
    }

    private func remove(_ i: Int) {
        var entries = model.lib.softwareVersions(paper: paper.id)
        guard entries.indices.contains(i) else { return }
        entries.remove(at: i)
        _ = model.setSoftwareVersions(paper.id, entries)
    }
}

/// "Add Software Version…": for a paper that describes software, the release that was used.
struct AddSoftwareVersionButton: View {
    @EnvironmentObject var model: LibraryModel
    let paper: Paper
    @State private var adding = false

    var body: some View {
        Button { adding = true } label: { Label("Add Software Version…", systemImage: "shippingbox") }
            .buttonStyle(.borderless)
            .font(.callout)
            .help("Keep the exact version of the software this paper describes, to cite it next to the paper")
            .sheet(isPresented: $adding) {
                SoftwareVersionEditor(paper: paper, entry: nil).environmentObject(model)
            }
    }
}

extension SoftwareVersion: @retroactive Identifiable {}

/// Add or edit one software version.
struct SoftwareVersionEditor: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    let paper: Paper
    /// nil: a new one.
    let entry: SoftwareVersion?
    @State private var e = SoftwareVersion(id: "", name: "", version: "", doi: "", url: "", used: "", released: "", authors: [], publisher: "")
    @State private var used = Date()
    @State private var authors = ""
    @State private var problem: String?
    @State private var loaded = false

    static let isoDay: DateFormatter = {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd"
        return f
    }()

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $e.name, prompt: Text("Scanpy"))
                    TextField("Version", text: $e.version, prompt: Text("1.9.3"))
                    DatePicker("Used on", selection: $used, displayedComponents: .date)
                } footer: {
                    Text("The release you used, to cite next to “\(paper.meta.title)”.")
                }
                Section("Where it is") {
                    TextField("DOI", text: $e.doi, prompt: Text("10.5281/zenodo.…"))
                    TextField("Link", text: $e.url, prompt: Text("https://github.com/…"))
                    TextField("Publisher", text: $e.publisher, prompt: Text("Zenodo"))
                    TextField("Release date", text: $e.released, prompt: Text("2023-01-18 or 2023"))
                }
                Section {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Authors, one per line (empty: the paper's)").font(.caption).foregroundStyle(.secondary)
                        TextEditor(text: $authors).frame(minHeight: 60).font(.body)
                    }
                }
                if let problem { Text(problem).font(.caption).foregroundStyle(.red) }
            }
            .formStyle(.grouped)
            #if os(iOS)
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            #endif
            .navigationTitle(entry == nil ? "Add Software Version" : "Edit Software Version")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(entry == nil ? "Add" : "Save") { save() }
                        .disabled(e.name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 460, idealWidth: 500, minHeight: 480)
        #endif
        .onAppear {
            guard !loaded else { return }
            loaded = true
            if let entry {
                e = entry
                authors = entry.authors.joined(separator: "\n")
                if let d = Self.isoDay.date(from: entry.used) { used = d }
            }
        }
    }

    private func save() {
        var v = e
        v.used = Self.isoDay.string(from: used)
        v.authors = authors.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        var entries = model.lib.softwareVersions(paper: paper.id)
        if let i = entries.firstIndex(where: { $0.id == v.id && !v.id.isEmpty }) { entries[i] = v } else { entries.append(v) }
        if let p = model.setSoftwareVersions(paper.id, entries) { problem = p } else { dismiss() }
    }
}

extension LibraryModel {
    /// Replaces the paper's software versions; returns why it couldn't, or nil.
    func setSoftwareVersions(_ id: String, _ entries: [SoftwareVersion]) -> String? {
        do {
            _ = try lib.setSoftwareVersions(paper: id, entries: entries)
            reload()
            return nil
        } catch {
            return error.readable
        }
    }
}
