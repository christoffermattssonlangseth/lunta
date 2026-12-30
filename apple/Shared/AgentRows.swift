import SwiftUI
import QuickLook
#if os(macOS)
import AppKit
#else
import UIKit
#endif

// The Agent panel's rows, as Styrman's session view draws them (AgentLook.swift has the colours): session cards for
// the list, and in a conversation the owner's messages in bubbles, the agent's replies with their paper chips,
// compact tool rows, the files it showed as thumbnails, and the approval and question cards.

// MARK: session list

/// One session in the list (Styrman's SessionCard): the agent's avatar, the title, and under it the status, how
/// long ago and the agent.
struct AgentSessionCard: View {
    let session: AgentSession
    let running: Bool
    let needsYou: Bool

    var body: some View {
        let done = session.status == "done"
        HStack(alignment: .center, spacing: 12) {
            AgentAvatar(agent: session.agent, size: 36, radius: 10).opacity(done ? 0.72 : 1)
            VStack(alignment: .leading, spacing: 4) {
                Text(session.title.map(Self.plain) ?? "\(session.agentName) session")
                    .font(.headline.weight(.semibold))
                    .foregroundStyle(done ? AgentLook.textSecondary : AgentLook.textPrimary)
                    .lineLimit(1)
                HStack(spacing: 6) {
                    AgentStatusPill(status: needsYou ? "needs_approval" : session.status, agent: session.agent, running: running)
                        .fixedSize()
                    Text("·").font(.caption).foregroundStyle(AgentLook.textSecondary.opacity(0.6))
                    TimelineView(.periodic(from: session.updatedDate, by: 60)) { ctx in
                        Text(AgentLook.ago(session.updatedDate, now: ctx.date))
                            .font(.caption).monospacedDigit().foregroundStyle(AgentLook.textSecondary)
                            .lineLimit(1).fixedSize()
                    }
                    Text("·").font(.caption).foregroundStyle(AgentLook.textSecondary.opacity(0.6))
                    Text(session.agentName).font(.caption).foregroundStyle(AgentLook.color(session.agent)).lineLimit(1)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(session.title.map(Self.plain) ?? "\(session.agentName) session"), \(session.agentName), "
                            + AgentStatusPill.label(needsYou ? "needs_approval" : session.status, running: running))
        .accessibilityHint("Opens the session")
        .accessibilityAddTraits(.isButton)
    }

    /// A title as its words ("**Fix** `x`" → "Fix x"), on one line.
    static func plain(_ s: String) -> String {
        let one = s.replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
        let a = try? AttributedString(markdown: one, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
        return a.map { String($0.characters) } ?? one
    }
}

// MARK: conversation

struct AgentItemView: View {
    let item: AgentTranscript.Item
    let session: String
    let agent: String
    /// The request pinned above the message box: here only a line pointing at it.
    var pinned: String?

    var body: some View {
        switch item {
        case let .user(_, text, local):
            AgentUserRow(text: text, local: local)
        case let .assistant(_, text, final):
            AgentReplyRow(text: text, final: final)
        case let .tool(_, title, status):
            AgentToolRow(title: title, status: status, agent: agent)
                .padding(.vertical, -4)
        case let .approval(id, title, detail, choices, outcome):
            let request = String(id.dropFirst(2))
            if outcome == nil, request == pinned {
                AgentWaitingBelow()
            } else {
                AgentApprovalCard(request: request, session: session, title: title, detail: detail, choices: choices, outcome: outcome)
            }
        case let .question(id, title, questions, outcome):
            let request = String(id.dropFirst(2))
            if outcome == nil, request == pinned {
                AgentWaitingBelow()
            } else {
                AgentQuestionCard(request: request, session: session, agent: agent, title: title, questions: questions, outcome: outcome)
            }
        case let .file(_, name, mime, url):
            AgentFileRow(name: name, mime: mime, url: url)
        case let .notice(_, text):
            let warning = text.hasPrefix("The turn failed")
            Label(text, systemImage: warning ? "exclamationmark.triangle" : "bell")
                .font(.footnote)
                .foregroundStyle(warning ? AgentLook.error : AgentLook.textSecondary)
        }
    }
}

/// In the conversation, where an open request is: its card is pinned above the message box.
private struct AgentWaitingBelow: View {
    var body: some View {
        Label("Waiting for your answer below", systemImage: "hand.raised.fill")
            .font(.caption.weight(.medium)).foregroundStyle(AgentLook.attention)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10).padding(.vertical, 6)
            .background(AgentLook.attention.opacity(0.10), in: RoundedRectangle(cornerRadius: AgentLook.controlRadius, style: .continuous))
    }
}

/// The owner's message: a bubble on the right, the files that went with it as chips above it.
private struct AgentUserRow: View {
    let text: String
    let local: Bool

    var body: some View {
        let parts = AgentAttachedFiles.split(text)
        let words = parts?.text ?? text
        HStack {
            Spacer(minLength: 48)
            VStack(alignment: .trailing, spacing: 4) {
                if let files = parts?.files, !files.isEmpty { AgentAttachedChips(files: files) }
                if !words.isEmpty {
                    Text(AgentMarkdown.attributed(words))
                        .font(AgentLook.mono)
                        .foregroundStyle(AgentLook.textPrimary)
                        .textSelection(.enabled)
                        .padding(.horizontal, 14).padding(.vertical, 9)
                        .background(AgentLook.bubble, in: AgentBubbleShape(mine: true))
                }
                if local {
                    Text("Sending…").font(.caption2).foregroundStyle(AgentLook.textSecondary)
                }
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("You: \(words)")
    }
}

/// Files that went with a message, as small chips.
private struct AgentAttachedChips: View {
    let files: [String]
    var body: some View {
        WrapLayout(spacing: 6) {
            ForEach(Array(files.enumerated()), id: \.offset) { _, f in
                let image = ["png", "jpg", "jpeg", "gif", "webp", "heic"].contains((f as NSString).pathExtension.lowercased())
                Label(f, systemImage: image ? "photo" : "doc")
                    .font(.caption).lineLimit(1)
                    .foregroundStyle(AgentLook.textPrimary)
                    .padding(.horizontal, 8).padding(.vertical, 4)
                    .background(AgentLook.codeFill, in: Capsule())
            }
        }
    }
}

/// The agent's reply: its text, the papers it links as Lunta paper chips, and Copy under it.
private struct AgentReplyRow: View {
    let text: String
    let final: Bool
    @State private var copied = false

    var body: some View {
        let a = AgentMarkdown.attributed(text)
        let papers = AgentMarkdown.papers(in: a)
        VStack(alignment: .leading, spacing: 6) {
            Text(a)
                .font(AgentLook.mono)
                .foregroundStyle(AgentLook.textPrimary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !papers.isEmpty { AgentPaperChips(papers: papers) }
            if final {
                Button {
                    AgentPasteboard.copy(text)
                    copied = true
                    Task { try? await Task.sleep(for: .seconds(1.5)); copied = false }
                } label: {
                    Image(systemName: copied ? "checkmark" : "doc.on.doc")
                        .font(.footnote.weight(.medium))
                        .frame(width: 32, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(AgentLook.textSecondary)
                .padding(.leading, -8)
                .accessibilityLabel(copied ? "Copied" : "Copy")
            }
        }
    }
}

/// The papers a reply links (lunta://open?id=…), as Lunta's chips: a tap opens the paper.
struct AgentPaperChips: View {
    let papers: [AgentMarkdown.PaperLink]
    @Environment(\.openURL) private var openURL

    var body: some View {
        WrapLayout(spacing: 6) {
            ForEach(papers, id: \.url) { p in
                Button { openURL(p.url) } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "doc.text").imageScale(.small)
                        Text(p.title).lineLimit(1).truncationMode(.tail)
                    }
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Color.luntaTeal)
                    .padding(.horizontal, 9).padding(.vertical, 5)
                    .background(Capsule().fill(Color.luntaTeal.opacity(0.13)))
                    .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Open \(p.title)")
                .accessibilityHint("Opens the paper in Lunta")
            }
        }
    }
}

/// A tool the agent used: one compact monospaced line, with a dot for how it went (the agent's colour while it
/// runs, green done, red failed).
private struct AgentToolRow: View {
    let title: String
    let status: String
    let agent: String

    var body: some View {
        HStack(alignment: .center, spacing: 6) {
            Image(systemName: Self.symbol(title))
                .font(.caption).foregroundStyle(AgentLook.textSecondary).frame(width: 14)
            Text(title)
                .font(AgentLook.monoSmall)
                .foregroundStyle(status == "failed" ? AgentLook.error : AgentLook.textSecondary)
                .lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 4)
            switch status {
            case "completed": Circle().fill(AgentLook.live).frame(width: 7, height: 7)
            case "failed": Circle().fill(AgentLook.error).frame(width: 7, height: 7)
            default: AgentWorkingDot(color: AgentLook.color(agent), size: 7)
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(AgentLook.surface, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(title), \(Self.spoken(status))")
    }

    static func spoken(_ status: String) -> String {
        switch status {
        case "completed": return "done"
        case "failed": return "failed"
        case "pending": return "waiting"
        default: return "running"
        }
    }

    /// Styrman's tool symbols, from the summary's first word (the wire gives only a title).
    static func symbol(_ title: String) -> String {
        let t = title.lowercased()
        if t.hasPrefix("run") || t.hasPrefix("$") || t.hasPrefix("bash") || t.hasPrefix("exec") { return "terminal" }
        if t.hasPrefix("read") || t.hasPrefix("view") || t.hasPrefix("open") { return "doc.text" }
        if t.hasPrefix("edit") || t.hasPrefix("write") || t.hasPrefix("update") || t.hasPrefix("create") { return "pencil" }
        if t.hasPrefix("delete") || t.hasPrefix("remove") { return "trash" }
        if t.hasPrefix("search") || t.hasPrefix("grep") || t.hasPrefix("find") || t.hasPrefix("glob") || t.hasPrefix("list") { return "magnifyingglass" }
        if t.hasPrefix("fetch") || t.hasPrefix("web") || t.contains("http") { return "globe" }
        if t.contains("lunta") || t.contains("mcp") { return "puzzlepiece.extension" }
        if t.hasPrefix("plan") || t.hasPrefix("todo") || t.hasPrefix("think") { return "list.bullet.clipboard" }
        return "wrench.and.screwdriver"
    }
}

/// While the agent works: its dot and a sailing word in its colour, as Styrman's working row.
struct AgentWorkingRow: View {
    let agent: String
    let starting: Bool

    var body: some View {
        HStack(spacing: 8) {
            AgentWorkingDot(color: AgentLook.color(agent), size: 9)
            Text(starting ? "Starting…" : "Under way…")
                .font(.subheadline)
                .foregroundStyle(AgentLook.color(agent))
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(starting ? "Starting the session" : "The agent is working")
    }
}

// MARK: prompts

/// What an answer came to, for a card that is closed.
enum AgentOutcome {
    static func text(_ outcome: String) -> String {
        switch outcome {
        case "allow": return "Allowed"
        case "deny": return "Denied"
        case "answered": return "Answered"
        case "cancelled": return "No longer asked"
        default: return outcome.capitalized
        }
    }
}

/// An approval (Styrman's PermissionCard): what the agent asks to do, then every choice Styrman sent, in its order,
/// as full-width buttons. The first Allow is the solid one, other allows are quiet, a Deny is outlined red. Without
/// choices (mail access, a goal's review reserve), it says to answer in Styrman. `pinned`: above the message box.
struct AgentApprovalCard: View {
    let request: String
    let session: String
    let title: String
    let detail: String?
    let choices: [AgentChoice]
    let outcome: String?
    var pinned = false
    @ObservedObject private var client = StyrmanClient.shared
    /// The choice just sent (its index), until the Mac says it was answered
    @State private var sent: Int?
    @State private var showAll = false

    private var open: Bool { outcome == nil }
    private var canAnswer: Bool { client.connection == .connected }
    /// The first allow is Styrman's "allow once": the solid button
    private var primary: Int? { choices.firstIndex { $0.decision == .allow } }

    var body: some View {
        VStack(alignment: .leading, spacing: pinned ? 8 : 12) {
            HStack(spacing: 6) {
                Image(systemName: "hand.raised.fill").font(.caption.weight(.medium)).foregroundStyle(AgentLook.attention)
                Text(open ? "Allow this?" : "Permission")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(open ? AgentLook.textPrimary : AgentLook.textSecondary)
                Spacer()
                if pinned && open && !choices.isEmpty {
                    Text("or answer in Styrman").font(.caption2).foregroundStyle(AgentLook.textSecondary.opacity(0.7))
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)

            what

            if open {
                if choices.isEmpty {
                    Label("Answer this in Styrman on your phone.", systemImage: "iphone")
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(AgentLook.textSecondary)
                        .padding(.horizontal, 12).padding(.vertical, 10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(AgentLook.bubble, in: RoundedRectangle(cornerRadius: AgentLook.controlRadius, style: .continuous))
                } else {
                    if !canAnswer {
                        Text("Reconnect to answer from here.").font(.footnote).foregroundStyle(AgentLook.textSecondary)
                    }
                    VStack(spacing: 8) {
                        ForEach(Array(choices.enumerated()), id: \.offset) { i, c in option(i, c) }
                    }
                }
            } else if let outcome {
                Text(AgentOutcome.text(outcome)).font(.footnote).foregroundStyle(AgentLook.textSecondary)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .agentCard(accentBar: open ? AgentLook.attention : nil, filled: open)
        .accessibilityElement(children: .contain)
    }

    /// The request: the title, and what it would run or change in a small monospaced well.
    @ViewBuilder private var what: some View {
        let limit = pinned ? 3 : 6
        Text(title)
            .font(.callout.weight(.medium))
            .foregroundStyle(AgentLook.textPrimary)
            .lineLimit(showAll ? nil : (pinned ? 3 : 5))
            .textSelection(.enabled)
        if let detail, !detail.isEmpty, detail != title {
            Text(detail)
                .font(AgentLook.monoSmall)
                .foregroundStyle(AgentLook.textPrimary)
                .lineLimit(showAll ? nil : limit)
                .textSelection(.enabled)
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(AgentLook.codeFill, in: RoundedRectangle(cornerRadius: AgentLook.controlRadius, style: .continuous))
            // you must be able to see what you approve
            if !showAll, detail.split(separator: "\n", omittingEmptySubsequences: false).count > limit || detail.count > limit * 60 {
                Button("Show all") { showAll = true }.font(.caption).buttonStyle(.borderless)
            }
        }
    }

    private func option(_ i: Int, _ c: AgentChoice) -> some View {
        let (head, code) = AgentLook.optionLabel(c.label)
        let deny = c.decision == .deny
        let solid = i == primary
        let shape = RoundedRectangle(cornerRadius: AgentLook.controlRadius, style: .continuous)
        return Button { answer(i, c) } label: {
            HStack(alignment: .center, spacing: 10) {
                Group {
                    if sent == i {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: deny ? "xmark" : solid ? "checkmark" : "checkmark.seal").font(.callout.weight(.medium))
                    }
                }
                .frame(width: 20)
                VStack(alignment: .leading, spacing: 2) {
                    Text(head).font(.subheadline.weight(.semibold)).lineLimit(2)
                    if let code {
                        Text(code).font(AgentLook.monoSmall).lineLimit(1).truncationMode(.middle).opacity(0.8)
                    }
                }
                Spacer(minLength: 0)
            }
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 12).padding(.vertical, 8)
            .frame(maxWidth: .infinity, minHeight: AgentMetrics.tap, alignment: .leading)
            .foregroundStyle(solid ? AgentLook.onSolid : deny ? AgentLook.error : AgentLook.textPrimary)
            .background(solid ? AnyShapeStyle(AgentLook.solid) : AnyShapeStyle(deny ? Color.clear : AgentLook.bubble), in: shape)
            .overlay(shape.strokeBorder(deny ? AgentLook.error.opacity(0.65) : .clear, lineWidth: 1))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(sent != nil || !canAnswer)
        .opacity(sent != nil && sent != i ? 0.5 : 1)
        .accessibilityLabel(code.map { "\(head) \($0)" } ?? head)
    }

    private func answer(_ i: Int, _ c: AgentChoice) {
        sent = i
        client.answer(request, in: session, c.decision)
        // the card closes when the Mac says it was answered; if it hasn't after 10 s, the buttons work again
        Task {
            try? await Task.sleep(for: .seconds(10))
            if client.transcripts[session]?.openRequests.contains(request) == true, sent == i { sent = nil }
        }
    }
}

/// The agent's multiple-choice question (Styrman's QuestionCard): each question with its options, a field for
/// something else, and Send answers. One question with one choice goes as soon as it's tapped.
struct AgentQuestionCard: View {
    let request: String
    let session: String
    let agent: String
    let title: String
    let questions: [AgentQuestion]
    let outcome: String?
    var pinned = false
    @ObservedObject private var client = StyrmanClient.shared
    @State private var picked: [Int: Set<Int>] = [:]
    @State private var other: [Int: String] = [:]
    @State private var sending = false

    private var open: Bool { outcome == nil }
    private var canAnswer: Bool { client.connection == .connected }
    private var oneTap: Bool { questions.count == 1 && !questions[0].multiSelect }
    private var agentName: String { AgentKind(rawValue: agent)?.name ?? "The agent" }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 6) {
                Image(systemName: "questionmark.bubble.fill").font(.caption).foregroundStyle(AgentLook.attention)
                Text(open ? "\(agentName) asks" : "Question")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(open ? AgentLook.textPrimary : AgentLook.textSecondary)
                Spacer()
                if pinned && open {
                    Text("or answer in Styrman").font(.caption2).foregroundStyle(AgentLook.textSecondary.opacity(0.7))
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            if open {
                if questions.isEmpty {
                    Text(title).font(.callout).foregroundStyle(AgentLook.textPrimary)
                    Label("Answer this in Styrman on your phone.", systemImage: "iphone")
                        .font(.footnote.weight(.medium)).foregroundStyle(AgentLook.textSecondary)
                } else {
                    VStack(alignment: .leading, spacing: 16) {
                        ForEach(Array(questions.enumerated()), id: \.offset) { i, q in question(i, q) }
                    }
                    if !canAnswer {
                        Text("Reconnect to answer from here.").font(.footnote).foregroundStyle(AgentLook.textSecondary)
                    } else if !oneTap {
                        Button(action: send) {
                            HStack {
                                if sending { ProgressView().controlSize(.small) }
                                Text("Send answers")
                            }
                        }
                        .buttonStyle(AgentPrimaryButtonStyle(fullWidth: true))
                        .disabled(sending || answers.count < questions.count)
                        .opacity(answers.count < questions.count ? 0.5 : 1)
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 4) {
                    if let q = questions.first { Text(q.question).font(.footnote).foregroundStyle(AgentLook.textSecondary).lineLimit(3) }
                    if let outcome { Text(AgentOutcome.text(outcome)).font(.footnote).foregroundStyle(AgentLook.textSecondary) }
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .agentCard(accentBar: open ? AgentLook.attention : nil, radius: 16, filled: open)
        .accessibilityElement(children: .contain)
    }

    private func question(_ i: Int, _ q: AgentQuestion) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            if let h = q.header, !h.isEmpty {
                Text(h.uppercased()).font(.caption2.weight(.semibold)).foregroundStyle(AgentLook.textSecondary)
            }
            Text(q.question).font(.callout).foregroundStyle(AgentLook.textPrimary).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if q.multiSelect { Text("Pick any").font(.caption).foregroundStyle(AgentLook.textSecondary) }
            ForEach(Array(q.options.enumerated()), id: \.offset) { j, o in
                let on = picked[i, default: []].contains(j)
                Button { toggle(i, j, multi: q.multiSelect) } label: {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: q.multiSelect ? (on ? "checkmark.square.fill" : "square")
                                                        : (on ? "largecircle.fill.circle" : "circle"))
                            .font(.callout).foregroundStyle(on ? AgentLook.textPrimary : AgentLook.textSecondary)
                            .frame(width: 20)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(o.label).font(.callout.weight(.semibold)).foregroundStyle(AgentLook.textPrimary)
                            if let d = o.description, !d.isEmpty {
                                Text(d).font(.footnote).foregroundStyle(AgentLook.textSecondary)
                            }
                        }
                        Spacer(minLength: 0)
                        if sending && on && oneTap { ProgressView().controlSize(.small) }
                    }
                    .multilineTextAlignment(.leading)
                    .padding(.horizontal, 12).padding(.vertical, 10)
                    .frame(minHeight: AgentMetrics.tap)
                    .background(on ? AgentLook.textPrimary.opacity(0.12) : AgentLook.bubble,
                                in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(!canAnswer || sending)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
            TextField("Something else…", text: Binding(get: { other[i] ?? "" }, set: { other[i] = $0 }), axis: .vertical)
                .textFieldStyle(.plain)
                .font(.callout)
                .padding(.horizontal, 12).padding(.vertical, 10)
                .background(AgentLook.bubble, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .disabled(!canAnswer || sending)
                .submitLabel(.send)
                .onSubmit { if oneTap, !(other[i] ?? "").trimmingCharacters(in: .whitespaces).isEmpty { send() } }
        }
    }

    private func toggle(_ i: Int, _ j: Int, multi: Bool) {
        if multi {
            picked[i, default: []].formSymmetricDifference([j])
        } else {
            picked[i] = [j]
            other[i] = nil
            if oneTap { send() }
        }
    }

    /// Question → answer (docs/apps.md: the chosen label, or the list of labels for a multiple choice).
    private var answers: [String: AgentAnswer] {
        var out: [String: AgentAnswer] = [:]
        for (i, q) in questions.enumerated() {
            var parts = picked[i, default: []].sorted().compactMap { q.options.indices.contains($0) ? q.options[$0].label : nil }
            let typed = (other[i] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !typed.isEmpty { parts = q.multiSelect ? parts + [typed] : [typed] }
            guard !parts.isEmpty else { continue }
            out[q.question] = q.multiSelect ? .labels(parts) : .label(parts[0])
        }
        return out
    }

    private func send() {
        let a = answers
        guard !a.isEmpty, !sending else { return }
        sending = true
        client.answer(request, in: session, .allow, answers: a)
        Task {
            try? await Task.sleep(for: .seconds(10))
            if client.transcripts[session]?.openRequests.contains(request) == true { sending = false }
        }
    }
}

// MARK: files

/// An image or PDF the agent showed (`styr show`): an image inline, a PDF as a card; a tap opens it in Quick Look.
struct AgentFileRow: View {
    let name: String
    let mime: String
    let url: String
    @ObservedObject private var client = StyrmanClient.shared
    @State private var image: AgentPlatformImage?
    @State private var local: URL?
    @State private var preview: URL?
    @State private var loading = false
    @State private var failed: String?

    private var isImage: Bool { mime.hasPrefix("image/") }
    private var offered: Bool { !url.isEmpty && (client.features.isEmpty || client.features.contains("files")) }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button(action: open) {
                if isImage, let image {
                    Image(agentImage: image)
                        .resizable().scaledToFit()
                        .frame(maxWidth: .infinity, maxHeight: 360, alignment: .leading)
                        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(AgentLook.hairline))
                } else if isImage, failed == nil, offered {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(AgentLook.codeFill)
                        .frame(maxWidth: .infinity).frame(height: 200)
                        .overlay(ProgressView())
                } else {
                    card
                }
            }
            .buttonStyle(.plain)
            .disabled(!offered)
            .accessibilityLabel(name)
            .accessibilityHint("Opens it in Quick Look")
            if let failed { Text(failed).font(.caption).foregroundStyle(AgentLook.textSecondary) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .task(id: url) { if isImage, offered { await loadImage() } }
        .quickLookPreview($preview)
    }

    private var card: some View {
        HStack(spacing: 12) {
            Image(systemName: mime == "application/pdf" ? "doc.richtext" : isImage ? "photo" : "doc.text")
                .font(.title2).foregroundStyle(AgentLook.textSecondary)
                .frame(width: 44, height: 44)
                .background(AgentLook.codeFill, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.subheadline.weight(.medium)).foregroundStyle(AgentLook.textPrimary).lineLimit(1)
                Text(mime == "application/pdf" ? "PDF" : isImage ? "Image" : mime)
                    .font(.caption).foregroundStyle(AgentLook.textSecondary)
            }
            Spacer(minLength: 0)
            if loading { ProgressView().controlSize(.small) }
            else { Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(AgentLook.textSecondary.opacity(0.7)) }
        }
        .padding(10)
        .background(AgentLook.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(AgentLook.hairline))
    }

    private func fetch() async throws -> URL {
        if let local, FileManager.default.fileExists(atPath: local.path) { return local }
        let u = try await client.download(url, name: name)
        local = u
        return u
    }

    private func loadImage() async {
        do {
            let file = try await fetch()
            // decoding a big image is slow: off the main thread, at screen size
            let img = await Task.detached { Self.thumbnail(file) }.value
            if let img { image = img; failed = nil } else { failed = "Lunta couldn't show this image." }
        } catch {
            failed = error.localizedDescription
        }
    }

    nonisolated private static func thumbnail(_ file: URL) -> AgentPlatformImage? {
        #if os(macOS)
        return NSImage(contentsOf: file)
        #else
        guard let i = UIImage(contentsOfFile: file.path) else { return nil }
        return i.preparingThumbnail(of: CGSize(width: 1200, height: 1200)) ?? i
        #endif
    }

    private func open() {
        loading = true; failed = nil
        Task {
            do { preview = try await fetch() } catch { failed = error.localizedDescription }
            loading = false
        }
    }
}

// MARK: text

enum AgentMarkdown {
    struct PaperLink: Equatable { var title: String; var url: URL }

    /// Markdown (inline, line breaks kept): bare lunta://open links made tappable, paper links in Lunta's teal and
    /// other links underlined.
    static func attributed(_ text: String) -> AttributedString {
        let opts = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var a = (try? AttributedString(markdown: text, options: opts)) ?? AttributedString(text)
        let plain = String(a.characters)
        var from = a.startIndex
        for m in plain.matches(of: /lunta:\/\/open\?[A-Za-z0-9_\-.~%&=]+/) {
            let link = String(m.output)
            guard let url = URL(string: link), StyrmanLinks.paperLink(url) != nil,
                  let r = a[from...].range(of: link) else { continue }
            from = r.upperBound
            if a[r].runs.allSatisfy({ $0.link == nil }) { a[r].link = url }
        }
        for (link, range) in a.runs[\.link] {
            guard let url = link else { continue }
            if StyrmanLinks.paperLink(url) != nil {
                a[range].foregroundColor = .luntaTeal
            } else {
                a[range].underlineStyle = .single
            }
        }
        return a
    }

    /// The papers linked in a reply, once each, with the link's words as the chip's title.
    static func papers(in a: AttributedString) -> [PaperLink] {
        var out: [PaperLink] = []
        var ids: Set<String> = []
        for (link, range) in a.runs[\.link] {
            guard let url = link, let p = StyrmanLinks.paperLink(url), !ids.contains(p.id) else { continue }
            ids.insert(p.id)
            var title = String(a[range].characters).trimmingCharacters(in: .whitespacesAndNewlines)
            if title.hasPrefix("lunta://") || title.isEmpty { title = "Open paper" }
            out.append(PaperLink(title: title, url: url))
        }
        return out
    }
}

enum AgentPasteboard {
    static func copy(_ s: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(s, forType: .string)
        #else
        UIPasteboard.general.string = s
        #endif
    }
}
