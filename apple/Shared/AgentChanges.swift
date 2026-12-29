import SwiftUI
import LuntaCore
import Combine

// Agent Changes: what AI agents (Claude, Codex… through lunta-mcp) changed in the library, from
// their own change logs, in runs (one session of work each), and Undo for one change or a run.
// The core (core/src/agent_changes.rs) lists them and undoes them by writing, as this device,
// what was there before; a change made again since is left as it is and said so.
// Mac: Lunta › Agent Changes… (and Connect AI Agents). iPhone and iPad: the library's last
// section, while the library has agent changes. Changes an agent proposed rather than made wait
// at the top (AgentProposals.swift).

struct AgentChangesView: View {
    @EnvironmentObject var model: LibraryModel
    @State private var runs: [AgentRun] = []
    @State private var proposals: [AgentProposal] = []
    @State private var loaded = false
    @State private var working: String?
    @State private var report: UndoReport?

    struct UndoReport: Identifiable {
        let id = UUID()
        let title: String
        let message: String
    }

    var body: some View {
        List {
            AgentProposalsSection(proposals: proposals)
            if loaded && runs.isEmpty {
                Text("No agent has changed this library yet. Changes an agent makes (tags, folders, notes, details, papers added) are listed here, with Undo.")
                    .foregroundStyle(.secondary)
            }
            ForEach(runs, id: \.id) { run in
                Section {
                    ForEach(run.changes, id: \.id) { c in row(c) }
                } header: {
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(when(run))
                            if !run.summary.isEmpty {
                                Text(run.summary).font(.caption).foregroundStyle(.secondary).textCase(nil)
                            }
                        }
                        Spacer()
                        if run.changes.count > 1 {
                            Button(working == run.id ? "Undoing…" : "Undo All") { undoRun(run) }
                                .disabled(!run.canUndo || working != nil)
                                .font(.callout).textCase(nil)
                        }
                    }
                }
            }
        }
        .navigationTitle("Agent Changes")
        .task { load() }
        .refreshable { load() }
        .onReceive(model.objectWillChange.debounce(for: .seconds(1), scheduler: RunLoop.main)) { _ in
            if working == nil { load() }
        }
        .alert(report?.title ?? "", isPresented: Binding(get: { report != nil }, set: { if !$0 { report = nil } }), presenting: report) { _ in
            Button("OK") {}
        } message: { r in
            Text(r.message)
        }
        #if os(macOS)
        .frame(minWidth: 560, minHeight: 480)
        #endif
    }

    private func row(_ c: AgentChange) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: icon(c.kind)).foregroundStyle(Color.luntaTeal).frame(width: 20)
            VStack(alignment: .leading, spacing: 4) {
                Text(c.summary).strikethrough(c.state == .undone, color: .secondary)
                if !c.before.isEmpty || !c.after.isEmpty {
                    beforeAfter(c).font(.caption).foregroundStyle(.secondary)
                }
                Text(c.at.date.formatted(date: .omitted, time: .shortened)).font(.caption2).foregroundStyle(.tertiary)
            }
            Spacer(minLength: 8)
            switch c.state {
            case .canUndo:
                Button(working == c.id ? "Undoing…" : "Undo") { undo(c) }
                    .disabled(working != nil)
                    #if os(iOS)
                    .buttonStyle(.borderless)
                    #endif
            case .undone:
                Text("Undone").font(.caption).foregroundStyle(.secondary)
            case .changedSince:
                Text("Changed since").font(.caption).foregroundStyle(.secondary)
                    .help("This was changed again after the agent changed it, so Undo leaves it as it is.")
            case .cantUndo:
                Text("Can’t be undone").font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 2)
    }

    @ViewBuilder private func beforeAfter(_ c: AgentChange) -> some View {
        if c.before.isEmpty {
            Text(c.after).lineLimit(4)
        } else if c.after.isEmpty {
            Text("Was: \(c.before)").lineLimit(4)
        } else if !c.before.contains("\n") && !c.after.contains("\n") {
            Text("\(c.before) → \(c.after)").lineLimit(4)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                Text("Before: \(c.before)").lineLimit(6)
                Text("After: \(c.after)").lineLimit(6)
            }
        }
    }

    private func icon(_ kind: String) -> String {
        switch kind {
        case "added": return "plus.circle"
        case "details": return "pencil"
        case "tag": return "tag"
        case "folder", "folders": return "folder"
        case "mark": return "checkmark.circle"
        case "note": return "highlighter"
        case "deleted": return "trash"
        case "link": return "link"
        case "pdf": return "doc"
        default: return "sparkles"
        }
    }

    private func when(_ run: AgentRun) -> String {
        let start = run.start.date, end = run.end.date
        let day = start.formatted(date: .abbreviated, time: .shortened)
        if Calendar.current.isDate(start, inSameDayAs: end), end.timeIntervalSince(start) >= 60 {
            return "\(day) – \(end.formatted(date: .omitted, time: .shortened))"
        }
        return day
    }

    private func load() {
        runs = (try? model.lib.agentChanges(maxRuns: 100)) ?? []
        proposals = model.lib.agentProposals(decided: false)
        loaded = true
    }

    private func undo(_ c: AgentChange) {
        working = c.id
        finish(title: "Undo", Result { try model.lib.undoAgentChanges(ids: [c.id]) })
    }

    private func undoRun(_ run: AgentRun) {
        working = run.id
        finish(title: "Undo All", Result { try model.lib.undoAgentRun(run: run.id) })
    }

    private func finish(title: String, _ result: Result<AgentUndoResult, Error>) {
        working = nil
        switch result {
        case .success(let r):
            model.reload()
            load()
            if !r.skipped.isEmpty {
                let lines = r.skipped.map { s in s.summary.isEmpty ? s.reason : "\(s.summary): \(s.reason.lowercasedFirst)." }
                let undone = r.undone.count
                report = UndoReport(
                    title: undone == 0 ? "Nothing Was Undone" : "\(undone) Change\(undone == 1 ? "" : "s") Undone",
                    message: "Left as they are:\n" + lines.joined(separator: "\n"))
            }
        case .failure(let e):
            report = UndoReport(title: "\(title) Didn’t Work", message: e.localizedDescription)
        }
    }
}

private extension Int64 {
    /// Unix ms → Date
    var date: Date { Date(timeIntervalSince1970: TimeInterval(self) / 1000) }
}

private extension String {
    var lowercasedFirst: String { prefix(1).lowercased() + dropFirst() }
}
