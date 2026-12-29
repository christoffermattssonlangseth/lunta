import SwiftUI
import LuntaCore

// Proposed changes: changes an AI agent (lunta-mcp's propose_changes) asks the user to approve,
// instead of making them. The core (core/src/proposals.rs) keeps each as proposals/<id>.json in
// the library folder; Apply checks every change again and writes those that still fit as the
// agent's, so Agent Changes lists them with Undo. Mac: the sheet opens from the agent's
// lunta://proposal?id=… link, and Agent Changes lists the proposals waiting.

/// A proposal to review: what the agent asks for, each change with what it would do, Apply and
/// Reject. Changes can be left out one by one.
struct AgentProposalSheet: View {
    let proposalID: String
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @State private var proposal: AgentProposal?
    @State private var failure: String?
    @State private var leftOut: Set<UInt32> = []
    @State private var working = false
    @State private var done: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let p = proposal {
                header(p).padding()
                Divider()
                List {
                    ForEach(p.changes, id: \.index) { c in row(c, waiting: p.status == "waiting") }
                }
                Divider()
                footer(p).padding()
            } else if let f = failure {
                Text(f).foregroundStyle(.secondary).padding()
                HStack { Spacer(); Button("OK") { dismiss() }.keyboardShortcut(.defaultAction) }.padding()
            } else {
                ProgressView().padding(40)
            }
        }
        #if os(macOS)
        .frame(minWidth: 560, idealWidth: 620, minHeight: 420, idealHeight: 560)
        #endif
        .task { load() }
    }

    private func header(_ p: AgentProposal) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(p.status == "waiting" ? "An AI Agent Proposes Changes" : "Proposed Changes").font(.headline)
            if !p.reason.isEmpty { Text(p.reason) }
            Text(caption(p)).font(.caption).foregroundStyle(.secondary)
        }
    }

    private func caption(_ p: AgentProposal) -> String {
        let when = Date(timeIntervalSince1970: TimeInterval(p.at) / 1000).formatted(date: .abbreviated, time: .shortened)
        let n = p.changes.count
        let changes = "\(n) change\(n == 1 ? "" : "s"), proposed \(when)"
        switch p.status {
        case "applied": return changes + ". Applied; Agent Changes lists what was changed, with Undo."
        case "rejected": return changes + ". Rejected: nothing was changed."
        default: return changes + ". Nothing has changed yet. Lunta checks each change again when you apply it."
        }
    }

    private func row(_ c: AgentProposedChange, waiting: Bool) -> some View {
        HStack(alignment: .top, spacing: 10) {
            if waiting {
                Toggle("", isOn: Binding(get: { !leftOut.contains(c.index) && c.problem.isEmpty },
                                         set: { on in if on { leftOut.remove(c.index) } else { leftOut.insert(c.index) } }))
                    .labelsHidden()
                    #if os(macOS)
                    .toggleStyle(.checkbox)
                    #endif
                    .disabled(!c.problem.isEmpty)
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(c.summary)
                if !c.before.isEmpty || !c.after.isEmpty { beforeAfter(c).font(.caption).foregroundStyle(.secondary) }
                if waiting, !c.problem.isEmpty {
                    Text(c.problem).font(.caption).foregroundStyle(.orange)
                } else if !waiting, !c.outcome.isEmpty, c.outcome != "applied" {
                    Text(c.outcome).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .padding(.vertical, 2)
    }

    @ViewBuilder private func beforeAfter(_ c: AgentProposedChange) -> some View {
        if c.before.isEmpty {
            Text(c.after).lineLimit(4)
        } else if c.after.isEmpty {
            Text("Was: \(c.before)").lineLimit(4)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                Text("Now: \(c.before)").lineLimit(4)
                Text("Proposed: \(c.after)").lineLimit(4)
            }
        }
    }

    private func footer(_ p: AgentProposal) -> some View {
        HStack {
            if let d = done { Text(d).font(.callout).foregroundStyle(.secondary) }
            Spacer()
            if p.status == "waiting" {
                Button("Reject") { reject(p) }.disabled(working)
                Button("Later") { dismiss() }.keyboardShortcut(.cancelAction)
                let n = chosen(p).count
                Button(n == p.changes.count ? "Apply" : "Apply \(n)") { apply(p) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(working || n == 0)
            } else {
                Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }
    }

    private func chosen(_ p: AgentProposal) -> [UInt32] {
        p.changes.filter { $0.problem.isEmpty && !leftOut.contains($0.index) }.map(\.index)
    }

    private func load() {
        do {
            proposal = try model.lib.agentProposal(id: proposalID)
        } catch {
            failure = "Lunta can’t find this proposal in the library. It may have been removed, or it belongs to another library."
        }
    }

    private func apply(_ p: AgentProposal) {
        working = true
        defer { working = false }
        do {
            let r = try model.lib.applyAgentProposal(id: p.id, only: chosen(p))
            model.reload()
            let left = r.skipped.filter { $0.reason != "Left out" }.count
            done = "\(r.applied) change\(r.applied == 1 ? "" : "s") applied" + (left > 0 ? ", \(left) left as \(left == 1 ? "it was" : "they were")." : ".")
            load()
        } catch {
            done = "Apply didn’t work: \(error.localizedDescription)"
        }
    }

    private func reject(_ p: AgentProposal) {
        do {
            try model.lib.rejectAgentProposal(id: p.id)
            dismiss()
        } catch {
            done = "Reject didn’t work: \(error.localizedDescription)"
        }
    }
}

/// The proposals waiting for the user, at the top of Agent Changes.
struct AgentProposalsSection: View {
    @EnvironmentObject var model: LibraryModel
    let proposals: [AgentProposal]
    @State private var reviewing: ReviewRequest?

    struct ReviewRequest: Identifiable { let id: String }

    var body: some View {
        if !proposals.isEmpty {
            Section {
                ForEach(proposals, id: \.id) { p in
                    HStack(alignment: .firstTextBaseline) {
                        Image(systemName: "sparkles").foregroundStyle(Color.luntaTeal).frame(width: 20)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(p.reason.isEmpty ? "Proposed changes" : p.reason)
                            Text("\(p.changes.count) change\(p.changes.count == 1 ? "" : "s")").font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Review…") { reviewing = ReviewRequest(id: p.id) }
                            #if os(iOS)
                            .buttonStyle(.borderless)
                            #endif
                    }
                }
            } header: {
                Text("Waiting for You")
            }
            .sheet(item: $reviewing) { r in AgentProposalSheet(proposalID: r.id).environmentObject(model) }
        }
    }
}
