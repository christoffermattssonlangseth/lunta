import SwiftUI
import LuntaCore

// Review: a few older highlights a day to read again (the core's review.rs). Highlights come up a
// week after they were made, a few a day; Keep brings one back after 1, 3, 7, 21, then every 60
// days, Done with This One ends it. The state is in the change log, so it syncs. The Mac shows
// Review in the library window's sidebar, the iPhone and iPad among the library's places, each
// with today's count.

extension LibraryModel {
    /// Cards a day (Review's ⋯ menu; 5 unless changed).
    static var reviewPerDay: Int {
        let n = UserDefaults.standard.integer(forKey: "reviewPerDay")
        return n > 0 ? n : 5
    }

    nonisolated static func ms(_ d: Date) -> Int64 { Int64((d.timeIntervalSince1970 * 1000).rounded()) }

    /// Today's cards (the start of today in this device's time zone).
    func reviewDay() -> ReviewDay {
        let now = Date()
        return lib.reviewToday(now: Self.ms(now), dayStart: Self.ms(Calendar.current.startOfDay(for: now)), limit: UInt32(Self.reviewPerDay))
    }

    /// The sidebar's count: cards left today.
    func updateReviewCount() {
        let n = reviewDay().cards.count
        if n != reviewCount { reviewCount = n }
    }

    /// Keep (comes back later) or Done with This One (never again), with Undo.
    func review(_ card: ReviewCard, keep: Bool, undo: UndoManager?) {
        let now = Date()
        let id = card.annotation.id
        do {
            let old = keep
                ? try lib.reviewKeep(annotation: id, now: Self.ms(now), dayStart: Self.ms(Calendar.current.startOfDay(for: now)))
                : try lib.reviewDone(annotation: id, now: Self.ms(now))
            registerReviewUndo(id, back: old, name: keep ? "Keep" : "Done with This One", undo: undo)
        } catch {
            errorMessage = "Couldn't save it: \(error.readable)"
        }
        updateReviewCount()
    }
}

extension LibraryModel {
    /// Undo (and then Redo) of a review: the highlight's state put back.
    fileprivate func registerReviewUndo(_ id: String, back state: ReviewState, name: String, undo: UndoManager?) {
        undo?.registerUndo(withTarget: self) { m in
            MainActor.assumeIsolated {
                let now = m.lib.reviewState(annotation: id)
                do { try m.lib.setReviewState(annotation: id, state: state) } catch { m.errorMessage = error.readable; return }
                m.registerReviewUndo(id, back: now, name: name, undo: undo)
                m.objectWillChange.send()
                m.updateReviewCount()
            }
        }
        undo?.setActionName(name)
    }
}

/// Today's highlights to review, one card each.
struct ReviewScreen: View {
    @EnvironmentObject var model: LibraryModel
    @Environment(\.undoManager) private var undo
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    @AppStorage("reviewPerDay") private var perDay = 5
    @State private var day: ReviewDay?

    var body: some View {
        Group {
            if let day, !day.cards.isEmpty {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        Text(header(day)).font(.subheadline).foregroundStyle(.secondary)
                        ForEach(day.cards, id: \.annotation.id) { c in
                            ReviewCardView(card: c,
                                           keep: { act(c, keep: true) },
                                           done: { act(c, keep: false) },
                                           open: { open(c) })
                        }
                    }
                    .padding()
                    .frame(maxWidth: 640, alignment: .leading)
                    .frame(maxWidth: .infinity)
                }
            } else if let day, day.reviewedToday > 0 {
                ContentUnavailableView("All Reviewed for Today", systemImage: "checkmark.circle",
                                       description: Text("More highlights come back tomorrow."))
            } else if day != nil {
                ContentUnavailableView("Nothing to Review Yet", systemImage: "arrow.triangle.2.circlepath",
                                       description: Text("Your highlights come back here a week after you make them, \(perDay) a day. Keep one to see it again after 1, 3, 7, 21 and then every 60 days."))
            } else {
                ProgressView()
            }
        }
        .navigationTitle("Review")
        .toolbar {
            ToolbarItem {
                Menu {
                    Picker("Highlights a Day", selection: $perDay) {
                        ForEach([3, 5, 10, 20], id: \.self) { Text("\($0) a Day").tag($0) }
                    }
                } label: { Label("Highlights a Day", systemImage: "ellipsis.circle") }
                .help("How many highlights come back each day")
            }
        }
        .onAppear(perform: load)
        .onChange(of: perDay) { _, _ in load() }
        // a review on another device, an Undo, a highlight changed
        .onReceive(model.objectWillChange) { _ in
            Task { @MainActor in load() }
        }
    }

    private func header(_ d: ReviewDay) -> String {
        let n = d.cards.count
        return n == 1 ? "1 highlight to read again today" : "\(n) highlights to read again today"
    }

    private func load() {
        let d = model.reviewDay()
        if d != day { withAnimation(.snappy) { day = d } }
        if d.cards.count != model.reviewCount { model.reviewCount = d.cards.count }
    }

    private func act(_ c: ReviewCard, keep: Bool) {
        model.review(c, keep: keep, undo: undo)
        load()
    }

    /// The paper at the highlight, in its reader.
    private func open(_ c: ReviewCard) {
        let paper = c.annotation.paperId
        #if os(macOS)
        HighlightJump.request(paper: paper, annotation: c.annotation.id)
        openWindow(value: paper)
        #else
        ReadPaper.post(paper)
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(400))
            HighlightJump.request(paper: paper, annotation: c.annotation.id)
        }
        #endif
    }
}

/// One highlight: its words, the note, the paper, and Keep / Done with This One / Open in Paper.
struct ReviewCardView: View {
    let card: ReviewCard
    let keep: () -> Void
    let done: () -> Void
    let open: () -> Void

    private var tint: Color { HighlightColor(rawValue: card.annotation.color)?.color ?? .yellow }

    var body: some View {
        let a = card.annotation
        VStack(alignment: .leading, spacing: 10) {
            if !a.quote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Text("“\(a.quote.trimmingCharacters(in: .whitespacesAndNewlines))”")
                    .font(.body)
                    .textSelection(.enabled)
                    .padding(.leading, 10)
                    .overlay(alignment: .leading) { RoundedRectangle(cornerRadius: 1.5).fill(tint).frame(width: 3) }
            }
            if !a.note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Label { Text(a.note).textSelection(.enabled) } icon: { Image(systemName: "note.text") }
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(card.paperLabel).font(.footnote.weight(.semibold))
                Text(card.paperTitle.isEmpty ? "Untitled" : card.paperTitle).font(.footnote).foregroundStyle(.secondary).lineLimit(2)
            }
            // the full labels when they fit on one line, else short ones (an iPad mini's column): never wrapped
            ViewThatFits(in: .horizontal) {
                buttons(short: false)
                buttons(short: true)
            }
            .controlSize(.small)
            .labelStyle(.titleAndIcon)
        }
        .padding(14)
        .background(RoundedRectangle(cornerRadius: 12).fill(.background.secondary))
        .accessibilityElement(children: .contain)
    }

    private func buttons(short: Bool) -> some View {
        HStack(spacing: 10) {
            Button(action: keep) { Label("Keep", systemImage: "arrow.uturn.forward") }
                .buttonStyle(.borderedProminent)
                .help(card.kept == 0 ? "See it again tomorrow" : "See it again later")
            Button(action: done) { Label(short ? "Done" : "Done with This One", systemImage: "checkmark") }
                .buttonStyle(.bordered)
                .help("Don't show it again")
                .accessibilityLabel("Done with This One")
            Spacer(minLength: 0)
            Button(action: open) { Label(short ? "Open" : "Open in Paper", systemImage: "doc.text") }
                .buttonStyle(.borderless)
                .accessibilityLabel("Open in Paper")
        }
        .lineLimit(1)
        .fixedSize(horizontal: false, vertical: true)
    }
}
