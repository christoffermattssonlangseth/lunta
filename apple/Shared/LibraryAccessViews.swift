import SwiftUI
import LuntaCore

/// On a paper's page while it has no PDF: "Open with Library Access" through the library's link
/// (LibraryAccess.swift), or, before one is set, "Read It Through Your Library…" to set it.
struct LibraryAccessRow: View {
    let paper: Paper
    @AppStorage(LibraryAccess.key) private var link = ""
    @State private var editing = false

    var body: some View {
        if !paper.hasPdf, LibraryAccess.target(doi: paper.meta.doi, url: paper.meta.url) != nil {
            VStack(alignment: .leading, spacing: 6) {
                if let url = LibraryAccess.link(link, doi: paper.meta.doi, url: paper.meta.url) {
                    HStack(spacing: 10) {
                        Button { FreeToReadNote.open(url) } label: { Label("Open with Library Access", systemImage: "building.columns") }
                            .buttonStyle(.bordered).tint(.luntaTeal)
                        Button("Change…") { editing = true }
                            .buttonStyle(.borderless).font(.caption)
                    }
                    Text(FreeToReadNote.howToAdd)
                        .font(.caption).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    Button { editing = true } label: { Label("Read It Through Your Library…", systemImage: "building.columns") }
                        .buttonStyle(.borderless).font(.callout).tint(.luntaTeal)
                }
            }
            .sheet(isPresented: $editing) { LibraryAccessSheet() }
        }
    }
}

/// The library's link: a field, what it is and where to find it.
struct LibraryAccessSetting: View {
    @AppStorage(LibraryAccess.key) private var link = ""
    static let explanation = "Your university library's link for reading journals from outside the campus (often called EZproxy, OpenAthens or off-campus access), from the library's website. For example https://login.ezproxy.university.edu/login?url= . Papers without a PDF then get Open with Library Access: the journal's page opens in your browser through the library, where you sign in as usual. The link stays on this device."

    var body: some View {
        TextField("Library link", text: $link, prompt: Text("https://login.ezproxy.university.edu/login?url="))
            .textContentType(.URL)
            #if os(iOS)
            .keyboardType(.URL)
            .textInputAutocapitalization(.never)
            #endif
            .autocorrectionDisabled()
        if !link.trimmingCharacters(in: .whitespaces).isEmpty, !LibraryAccess.valid(link) {
            Text("Use the whole link, starting with https://")
                .font(.caption).foregroundStyle(.red)
        }
    }
}

struct LibraryAccessSheet: View {
    @Environment(\.dismiss) private var dismiss
    @AppStorage(LibraryAccess.key) private var link = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LibraryAccessSetting()
                } footer: {
                    Text(LibraryAccessSetting.explanation)
                }
                if !link.isEmpty {
                    Section { Button("Remove Library Link", role: .destructive) { link = ""; dismiss() } }
                }
            }
            .navigationTitle("Library Access")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        #if os(macOS)
        .frame(width: 440, height: 300)
        #endif
    }
}
