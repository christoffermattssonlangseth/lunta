// Asking for a summary of the whole paper, and the note that says one is being written
// (PaperSummary.swift writes it and keeps it in the paper).

import SwiftUI
import LuntaCore

/// Where the reader says what they want the summary for, before it is written.
struct SummaryAskSheet: View {
    @ObservedObject var controller: ReaderController
    /// The model that writes it (the Ask panel's engine).
    let engine: AskEngine
    @Environment(\.dismiss) private var dismiss
    @State private var focus = ""
    @FocusState private var typing: Bool

    private var existing: [Annotation] { controller.paperSummaries() }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Presenting Figure 7 at a journal club", text: $focus, axis: .vertical)
                        .lineLimit(1...4)
                        .focused($typing)
                        .accessibilityIdentifier("summary-focus")
                } header: {
                    Text("What do you want it for?")
                } footer: {
                    Text("Optional. The summary covers the whole paper, and gives what you ask about the most room. It is kept in this paper, folded at the top of the reading view, and goes to your other devices.")
                }
                if let a = existing.first {
                    Section("Already here") {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(a.prefix.isEmpty ? "A summary of this paper" : a.prefix)
                                .font(.callout)
                            Text("Written by \(a.color) · \(ReaderController.summaryDate.string(from: a.writtenAt))")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        Text("A new one is added; the reading view shows the newest.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Summarise this paper")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Summarise") {
                        controller.summarisePaper(focus: focus, with: engine)
                        dismiss()
                    }
                    .accessibilityIdentifier("summary-go")
                }
            }
            .onAppear { typing = true }
        }
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 300)
        #endif
    }
}

/// The paper's summary on the paper's own page, under the abstract: its first section, with the
/// rest a tap away. The reading view shows the same summary folded at its top (PaperSummary.swift);
/// it is not listed with the reader's own highlights and notes.
struct PaperSummarySection: View {
    @EnvironmentObject var model: LibraryModel
    let paperID: String
    @State private var open = false
    @State private var removing = false

    /// The newest summary of this paper, as the reading view shows.
    private var summary: Annotation? {
        model.annotations(paperID).filter { $0.isPaperSummary }.max(by: { $0.created < $1.created })
    }

    /// Shown while folded: the first heading and the paragraph under it.
    private static let folded = 2

    var body: some View {
        if let a = summary {
            let blocks = summaryBlocks(a.note)
            Card(title: "Summary") {
                VStack(alignment: .leading, spacing: 9) {
                    if !a.prefix.isEmpty {
                        Text(a.prefix).font(.callout.weight(.medium)).foregroundStyle(.secondary)
                    }
                    ForEach(Array((open ? blocks : Array(blocks.prefix(Self.folded))).enumerated()), id: \.offset) { _, b in
                        if b.heading {
                            Text(b.text).font(.headline).padding(.top, 4)
                        } else {
                            Text(b.text).font(.callout).lineSpacing(3)
                        }
                    }
                    if blocks.count > Self.folded {
                        Button(open ? "Show less" : "Read the whole summary") { open.toggle() }
                            .font(.callout).buttonStyle(.plain).foregroundStyle(Color.luntaTeal)
                            .accessibilityIdentifier("summary-more")
                    }
                    HStack(spacing: 8) {
                        Text("Written by \(a.color) · \(ReaderController.summaryDate.string(from: a.writtenAt))")
                            .font(.caption).foregroundStyle(.secondary)
                        Spacer(minLength: 0)
                        Button("Remove") { removing = true }
                            .font(.caption).buttonStyle(.plain).foregroundStyle(.secondary)
                    }
                    .padding(.top, 2)
                }
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .accessibilityIdentifier("paper-summary")
            .confirmationDialog("Remove this summary?", isPresented: $removing, titleVisibility: .visible) {
                Button("Remove", role: .destructive) {
                    model.deleteAnnotation(a)
                    // a reader open on this paper shows its short summary card again (Summary.swift)
                    NotificationCenter.default.post(name: .luntaPaperSummaryChanged, object: paperID)
                }
                Button("Keep it", role: .cancel) {}
            } message: {
                Text("It goes from this paper on all your devices. A new one can be written in the reading view.")
            }
        }
    }
}

/// A paragraph of a summary: the model writes "## Heading" and blank-line paragraphs.
struct SummaryBlock { var text: String; var heading: Bool }

func summaryBlocks(_ text: String) -> [SummaryBlock] {
    text.components(separatedBy: "\n\n").compactMap { raw in
        let p = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !p.isEmpty else { return nil }
        if p.hasPrefix("#") {
            return SummaryBlock(text: p.drop(while: { $0 == "#" }).trimmingCharacters(in: .whitespaces), heading: true)
        }
        return SummaryBlock(text: p, heading: false)
    }
}

/// The summary a model wrote, read on its own (the card in the reading view is folded; this is
/// what Highlights & Notes and the banner's Show open).
struct PaperSummarySheet: View {
    let annotation: Annotation
    var onRemove: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if !annotation.prefix.isEmpty {
                        Text(annotation.prefix).font(.callout).foregroundStyle(.secondary)
                    }
                    ForEach(Array(blocks.enumerated()), id: \.offset) { _, b in
                        if b.heading {
                            Text(b.text).font(.headline).padding(.top, 6)
                        } else {
                            Text(b.text).font(.body)
                        }
                    }
                    Text("Written by \(annotation.color), a language model, from this paper. It can be wrong: check it against the paper.")
                        .font(.caption).foregroundStyle(.secondary).padding(.top, 10)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
                .padding()
            }
            .navigationTitle("Summary")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .destructiveAction) {
                    Button("Remove", role: .destructive) { onRemove(); dismiss() }
                }
            }
        }
    }

    private var blocks: [SummaryBlock] { summaryBlocks(annotation.note) }
}
