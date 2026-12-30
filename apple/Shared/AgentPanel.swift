import SwiftUI
import QuickLook
#if os(macOS)
import AppKit
#endif

/// Whether Lunta shows the Agent panel at all. Lunta is complete without Styrman (Ask is its own assistant), so the
/// Agent items (the readers' menus, Window › Agent) are there only once this device is paired with a Mac: never an
/// empty panel. Where Styrman is installed but not paired, the way to connect is only where one looks for it (the
/// Mac's Set Up with Styrman…, the iPhone and iPad's library ⋯ menu, Agent on Your Mac…): a short checklist and Connect to Your Mac….
/// Without Styrman, nothing points at it.
enum AgentAvailability {
    /// The Agent panel's items: paired with a Mac.
    @MainActor static var available: Bool { StyrmanClient.shared.pairing != nil }
    /// The settings row (connect or disconnect): paired, or Styrman is on this device.
    @MainActor static var offered: Bool { available || AgentPairingView.hasStyrman() }
}

/// The paper an Agent panel was opened from: its composer starts with a link to it.
struct AgentPaper: Equatable {
    var id: String
    var title: String
}

/// The Agent panel: Claude or Codex running on the owner's Mac in the Lunta agent folder (~/Lunta Agent), through
/// Styrman (StyrmanClient.swift). The agents there have Lunta's tools (lunta-mcp), so they can search, read and
/// organise the library; their replies link papers as lunta://open?id=…, which open here.
struct AgentPanel: View {
    var paper: AgentPaper? = nil
    /// A paper link in a reply was tapped (paper id, highlight id). Default: Lunta opens the paper.
    var onPaper: ((String, String?) -> Void)? = nil

    @ObservedObject private var client = StyrmanClient.shared
    @State private var selected: String?
    @State private var draft = ""
    @AppStorage("agentPanelAgent") private var agentRaw = AgentKind.claude.rawValue
    @State private var confirmingDisconnect = false
    @FocusState private var focused: Bool

    private var agent: AgentKind {
        let allowed = client.pairing?.allowedAgents ?? AgentKind.allCases
        if let a = AgentKind(rawValue: agentRaw), allowed.contains(a) { return a }
        return allowed.first ?? .claude
    }

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            if client.pairing == nil {
                AgentPairingView()
            } else if let selected {
                conversation(selected)
                Divider()
                composer
            } else {
                sessionList
                Divider()
                composer
            }
        }
        .onAppear {
            client.appeared()
            if draft.isEmpty, let paper { draft = StyrmanLinks.aboutPaper(title: paper.title, id: paper.id) }
        }
        .onDisappear {
            if let selected { client.unwatch(selected) }
            client.disappeared()
        }
        .onChange(of: client.startedSession) { _, s in
            guard let s, selected == StyrmanClient.pendingKey(s.echo) else { return }
            selected = s.session
            client.watch(s.session)
        }
        .onChange(of: client.pairing == nil) { _, unpaired in if unpaired { selected = nil } }
        .confirmationDialog("Disconnect from \(client.pairing?.host ?? "your Mac")?", isPresented: $confirmingDisconnect) {
            Button("Disconnect", role: .destructive) { client.unpair() }
        } message: {
            Text(AgentConnectionSettings.disconnectMessage(client.pairing))
        }
    }

    // MARK: header

    private var header: some View {
        HStack(spacing: 8) {
            if selected != nil {
                Button { back() } label: { Image(systemName: "chevron.left") }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("All Sessions")
            }
            Image(systemName: "terminal").foregroundStyle(Color.luntaTeal)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.headline).lineLimit(1)
                Text(subtitle).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            if client.pairing != nil {
                Menu {
                    Button("New Session", systemImage: "square.and.pencil") { back() }
                        .disabled(selected == nil)
                    Button("Refresh", systemImage: "arrow.clockwise") { client.retry() }
                    Divider()
                    Button("Disconnect…", systemImage: "xmark.circle", role: .destructive) { confirmingDisconnect = true }
                } label: { Image(systemName: "ellipsis.circle") }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .accessibilityLabel("Agent Options")
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
    }

    private var title: String {
        if let selected, let s = client.sessions.first(where: { $0.id == selected }) { return s.title ?? "\(s.agentName) session" }
        if selected != nil { return "New session" }
        return "Agent"
    }

    private var subtitle: String {
        guard let p = client.pairing else { return "Claude or Codex on your Mac" }
        switch client.connection {
        case .connected: return "\(p.host) · \(p.displayDir)"
        case .connecting, .off: return "Connecting to \(p.host)…"
        case .failed: return "Not connected"
        }
    }

    private func back() {
        if let selected { client.unwatch(selected) }
        selected = nil
        client.refresh()
    }

    // MARK: connection state

    @ViewBuilder private var connectionBanner: some View {
        switch client.connection {
        case .failed(let why):
            banner(why, button: "Try Again") { client.retry() }
        default:
            EmptyView()
        }
        if let n = client.notice {
            HStack(alignment: .firstTextBaseline) {
                Label(n, systemImage: "info.circle").font(.caption).foregroundStyle(Color.luntaCopper)
                Spacer()
                Button { client.notice = nil } label: { Image(systemName: "xmark") }
                    .buttonStyle(.borderless).font(.caption).accessibilityLabel("Dismiss")
            }
        }
    }

    private func banner(_ text: String, button: String, action: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(text, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(Color.luntaCopper)
                .fixedSize(horizontal: false, vertical: true)
            Button(button, action: action).controlSize(.small)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.luntaCopper.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
    }

    // MARK: sessions

    private var sessionList: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 4) {
                connectionBanner
                if client.sessions.isEmpty {
                    Text(client.connection == .connected
                         ? "No sessions in \(client.pairing?.displayDir ?? "the folder") yet. Ask something below: the agent works on your library with Lunta's tools, and its answers link the papers."
                         : "Sessions in \(client.pairing?.displayDir ?? "the folder") appear here.")
                        .font(.callout).foregroundStyle(.secondary)
                        .padding(.vertical, 8)
                } else {
                    Text("Sessions").font(.caption.weight(.semibold)).foregroundStyle(.secondary).padding(.top, 4)
                    ForEach(client.sessions) { s in
                        Button { open(s.id) } label: { SessionRow(session: s, running: client.isRunning(s.id)) }
                            .buttonStyle(.plain)
                    }
                }
            }
            .padding(14)
        }
        .frame(maxHeight: .infinity)
        .task {
            // another device (or the Mac) may start one: keep the list fresh while it is shown
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(20))
                if !Task.isCancelled, client.connection == .connected { client.refresh() }
            }
        }
    }

    private func open(_ id: String) {
        selected = id
        client.watch(id)
    }

    // MARK: conversation

    private func conversation(_ id: String) -> some View {
        let t = client.transcripts[id] ?? AgentTranscript()
        let running = client.isRunning(id) || id.hasPrefix("pending:")
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    connectionBanner
                    ForEach(t.items) { item in
                        AgentItemView(item: item, session: id).id(item.id)
                    }
                    if running {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.small)
                            Text(id.hasPrefix("pending:") ? "Starting…" : "Working…").font(.caption).foregroundStyle(.secondary)
                        }
                        .id("busy")
                        .accessibilityElement(children: .combine)
                    }
                }
                .padding(14)
            }
            .frame(maxHeight: .infinity)
            .environment(\.openURL, OpenURLAction { url in handleLink(url) })
            .onChange(of: t.items.last) { _, _ in
                if let last = t.items.last { proxy.scrollTo(last.id, anchor: .bottom) }
            }
            .onAppear { if let last = t.items.last { proxy.scrollTo(last.id, anchor: .bottom) } }
        }
    }

    // MARK: composer

    private var composer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if selected == nil {
                // only the agents Styrman lets this pairing run
                let agents = client.pairing?.allowedAgents ?? AgentKind.allCases
                if agents.count > 1 {
                    Picker("Agent", selection: $agentRaw) {
                        ForEach(agents) { Text($0.name).tag($0.rawValue) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .accessibilityLabel("Agent for a new session")
                }
            }
            HStack(alignment: .bottom, spacing: 8) {
                TextField(placeholder, text: $draft, axis: .vertical)
                    .textFieldStyle(.plain)
                    .lineLimit(1...6)
                    .focused($focused)
                    .onSubmit(send)
                    .accessibilityLabel(selected == nil ? "Message for a new session" : "Message to the agent")
                if let selected, !selected.hasPrefix("pending:"), client.isRunning(selected), draft.isEmpty {
                    Button { client.stop(selected) } label: { Image(systemName: "stop.circle.fill").font(.title2) }
                        .buttonStyle(.plain).foregroundStyle(.secondary)
                        .accessibilityLabel("Stop")
                } else {
                    Button(action: send) { Image(systemName: "arrow.up.circle.fill").font(.title2) }
                        .buttonStyle(.plain).foregroundStyle(Color.luntaTeal)
                        .disabled(!canSend)
                        .accessibilityLabel(selected == nil ? "Start Session" : "Send")
                }
            }
        }
        .padding(12)
    }

    private var placeholder: String {
        selected == nil ? "Ask \(agent.name) on \(client.pairing?.host ?? "your Mac")…" : "Reply…"
    }

    private var canSend: Bool {
        guard !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        if let selected, selected.hasPrefix("pending:") { return false }
        return true
    }

    private func send() {
        guard canSend else { return }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = ""
        if let selected {
            client.send(text, to: selected)
        } else {
            let echo = client.start(agent, prompt: text)
            selected = StyrmanClient.pendingKey(echo)
        }
    }

    // MARK: links

    /// Paper links open in Lunta; web links in the browser; anything else from an agent's reply is not followed.
    private func handleLink(_ url: URL) -> OpenURLAction.Result {
        if let p = StyrmanLinks.paperLink(url) {
            if let onPaper { onPaper(p.id, p.highlight) } else { Self.openPaper(p.id, highlight: p.highlight) }
            return .handled
        }
        if let s = url.scheme?.lowercased(), ["http", "https", "mailto"].contains(s) { return .systemAction }
        return .discarded
    }

    /// Opens a paper (and shows a highlight in it) the way a lunta://open link from outside does.
    static func openPaper(_ id: String, highlight: String?) {
        if let highlight { HighlightJump.request(paper: id, annotation: highlight) }
        #if os(macOS)
        NotificationCenter.default.post(name: .luntaOpenPaper, object: id)
        #else
        if let url = URL(string: StyrmanLinks.paper(id)) { OpenFromOutside.shared.handle(url) }
        #endif
    }
}

// MARK: rows

private struct SessionRow: View {
    let session: AgentSession
    let running: Bool

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: session.agent == "codex" ? "chevron.left.forwardslash.chevron.right" : "sparkle")
                .foregroundStyle(Color.luntaTeal).frame(width: 20)
            VStack(alignment: .leading, spacing: 2) {
                Text(session.title ?? "\(session.agentName) session").font(.callout).lineLimit(2)
                HStack(spacing: 4) {
                    Text(session.agentName)
                    Text("·")
                    Text(session.updatedDate, style: .relative)
                }
                .font(.caption2).foregroundStyle(.secondary)
            }
            Spacer(minLength: 4)
            status
        }
        .padding(.vertical, 6).padding(.horizontal, 8)
        .background(Color.secondary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8))
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the session")
    }

    @ViewBuilder private var status: some View {
        switch session.status {
        case "needs_approval": Label("Needs you", systemImage: "hand.raised.fill").labelStyle(.titleAndIcon).font(.caption2).foregroundStyle(Color.luntaCopper)
        case "error": Image(systemName: "exclamationmark.triangle").foregroundStyle(Color.luntaCopper).accessibilityLabel("Failed")
        default:
            if running || session.status == "working" { ProgressView().controlSize(.mini).accessibilityLabel("Working") }
        }
    }
}

private struct AgentItemView: View {
    let item: AgentTranscript.Item
    let session: String
    @ObservedObject private var client = StyrmanClient.shared

    var body: some View {
        switch item {
        case let .user(_, text, local):
            HStack {
                Spacer(minLength: 30)
                Text(text)
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(Color.luntaTeal.opacity(0.14), in: RoundedRectangle(cornerRadius: 12))
                    .textSelection(.enabled)
                    .opacity(local ? 0.7 : 1)
            }
        case let .assistant(_, text, _):
            Text(Self.markdown(text))
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        case let .tool(_, title, status):
            Label {
                Text(title).lineLimit(1).truncationMode(.middle)
            } icon: {
                Image(systemName: status == "failed" ? "xmark.circle" : status == "completed" ? "checkmark.circle" : "gearshape")
            }
            .font(.caption).foregroundStyle(.secondary)
            .accessibilityLabel("\(title), \(status.replacingOccurrences(of: "_", with: " "))")
        case let .approval(id, title, detail, choices, outcome):
            ApprovalCard(request: String(id.dropFirst(2)), session: session, title: title, detail: detail, choices: choices, outcome: outcome)
        case let .question(id, title, questions, outcome):
            QuestionCard(request: String(id.dropFirst(2)), session: session, title: title, questions: questions, outcome: outcome)
        case let .file(_, name, mime, url):
            FileRow(name: name, mime: mime, url: url)
        case let .notice(_, text):
            Label(text, systemImage: "info.circle").font(.caption).foregroundStyle(Color.luntaCopper)
        }
    }

    /// Markdown (inline, line breaks kept), links in Lunta's colour.
    static func markdown(_ text: String) -> AttributedString {
        let opts = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        var a = (try? AttributedString(markdown: text, options: opts)) ?? AttributedString(text)
        // bare lunta://open links (not written as Markdown links) are tappable too
        let plain = String(a.characters)
        var from = a.startIndex
        for m in plain.matches(of: /lunta:\/\/open\?[A-Za-z0-9_\-.~%&=]+/) {
            let link = String(m.output)
            guard let url = URL(string: link), StyrmanLinks.paperLink(url) != nil,
                  let r = a[from...].range(of: link) else { continue }
            from = r.upperBound
            if a[r].runs.allSatisfy({ $0.link == nil }) { a[r].link = url }
        }
        for run in a.runs where run.link != nil {
            a[run.range].foregroundColor = .luntaTeal
        }
        return a
    }
}

private struct ApprovalCard: View {
    let request: String
    let session: String
    let title: String
    let detail: String?
    let choices: [AgentChoice]
    let outcome: String?
    @ObservedObject private var client = StyrmanClient.shared
    @State private var sent = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(title, systemImage: "hand.raised").font(.callout.weight(.medium))
            if let detail, !detail.isEmpty {
                Text(detail).font(.caption.monospaced()).lineLimit(8).textSelection(.enabled)
                    .padding(6).frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
            }
            if let outcome {
                Text(AgentOutcome.text(outcome)).font(.caption).foregroundStyle(.secondary)
            } else if choices.isEmpty {
                // mail access and a goal's review reserve: Styrman takes those answers only on the phone
                Label("Answer this in Styrman on your phone.", systemImage: "iphone").font(.caption).foregroundStyle(.secondary)
            } else {
                HStack {
                    ForEach(choices, id: \.label) { c in
                        if c.decision == .allow {
                            Button(c.label) { answer(c.decision) }
                                .buttonStyle(.borderedProminent).tint(.luntaTealFill).controlSize(.small)
                        } else {
                            Button(c.label) { answer(c.decision) }.controlSize(.small)
                        }
                    }
                    if sent { ProgressView().controlSize(.small) }
                }
                .disabled(sent)
            }
        }
        .padding(10)
        .background(Color.luntaCopper.opacity(0.08), in: RoundedRectangle(cornerRadius: 10))
        .accessibilityElement(children: .contain)
    }

    private func answer(_ d: AgentDecision) {
        sent = true
        client.answer(request, in: session, d)
    }
}

private struct QuestionCard: View {
    let request: String
    let session: String
    let title: String
    let questions: [AgentQuestion]
    let outcome: String?
    @ObservedObject private var client = StyrmanClient.shared
    @State private var picked: [String: Set<String>] = [:]
    @State private var sent = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(title, systemImage: "questionmark.bubble").font(.callout.weight(.medium))
            ForEach(questions, id: \.question) { q in
                VStack(alignment: .leading, spacing: 6) {
                    if let h = q.header, !h.isEmpty { Text(h.uppercased()).font(.caption2.weight(.semibold)).foregroundStyle(.secondary) }
                    Text(q.question).font(.callout).fixedSize(horizontal: false, vertical: true)
                    if outcome == nil {
                        ForEach(q.options, id: \.label) { o in
                            let on = picked[q.question]?.contains(o.label) == true
                            Button { toggle(q, o.label) } label: {
                                HStack(alignment: .firstTextBaseline, spacing: 6) {
                                    Image(systemName: on ? (q.multiSelect ? "checkmark.square.fill" : "largecircle.fill.circle")
                                                         : (q.multiSelect ? "square" : "circle"))
                                        .foregroundStyle(Color.luntaTeal)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(o.label).font(.callout)
                                        if let d = o.description, !d.isEmpty { Text(d).font(.caption).foregroundStyle(.secondary) }
                                    }
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(on ? .isSelected : [])
                        }
                    }
                }
            }
            if let outcome {
                Text(AgentOutcome.text(outcome)).font(.caption).foregroundStyle(.secondary)
            } else {
                HStack {
                    Button("Answer") { submit() }
                        .buttonStyle(.borderedProminent).tint(.luntaTealFill).controlSize(.small)
                        .disabled(!complete)
                    Button("Skip") { sent = true; client.answer(request, in: session, .deny) }.controlSize(.small)
                    if sent { ProgressView().controlSize(.small) }
                }
                .disabled(sent)
            }
        }
        .padding(10)
        .background(Color.luntaTeal.opacity(0.07), in: RoundedRectangle(cornerRadius: 10))
        .accessibilityElement(children: .contain)
    }

    private var complete: Bool { !questions.isEmpty && questions.allSatisfy { !(picked[$0.question] ?? []).isEmpty } }

    private func toggle(_ q: AgentQuestion, _ label: String) {
        var s = picked[q.question] ?? []
        if q.multiSelect { if s.contains(label) { s.remove(label) } else { s.insert(label) } } else { s = [label] }
        picked[q.question] = s
    }

    private func submit() {
        // question → the chosen label, or the list of labels for a multiple choice (docs/apps.md)
        var answers: [String: AgentAnswer] = [:]
        for q in questions {
            let chosen = q.options.map(\.label).filter { picked[q.question]?.contains($0) == true }
            answers[q.question] = q.multiSelect ? .labels(chosen) : .label(chosen.first ?? "")
        }
        sent = true
        client.answer(request, in: session, .allow, answers: answers)
    }
}

/// An image or PDF the agent showed: fetched from the Mac with the token, then shown in Quick Look.
private struct FileRow: View {
    let name: String
    let mime: String
    let url: String
    @ObservedObject private var client = StyrmanClient.shared
    @State private var preview: URL?
    @State private var loading = false
    @State private var failed: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button { open() } label: {
                HStack(spacing: 6) {
                    Label("Showed \(name)", systemImage: mime == "application/pdf" ? "doc.richtext" : "photo")
                    if loading { ProgressView().controlSize(.mini) }
                }
            }
            .buttonStyle(.borderless).font(.caption)
            .disabled(loading || url.isEmpty || (!client.features.isEmpty && !client.features.contains("files")))
            .accessibilityHint("Opens the file")
            if let failed { Text(failed).font(.caption2).foregroundStyle(Color.luntaCopper) }
        }
        .quickLookPreview($preview)
    }

    private func open() {
        loading = true; failed = nil
        Task {
            do { preview = try await client.download(url, name: name) } catch { failed = error.localizedDescription }
            loading = false
        }
    }
}

private enum AgentOutcome {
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

// MARK: pairing

/// Not paired: what the panel is, and Connect to Your Mac… (opens Styrman's Allow sheet). `compact`: the short
/// checklist for a settings row, without the panel's introduction.
struct AgentPairingView: View {
    var compact = false
    @ObservedObject private var client = StyrmanClient.shared
    @Environment(\.openURL) private var openURL
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    @AppStorage("styrmanAgentFolder") private var folderPath = StyrmanSetupView.defaultFolder.path
    #endif
    @State private var needsFolder = false

    var body: some View {
        if compact {
            content
        } else {
            ScrollView { content.padding(20) }.frame(maxHeight: .infinity)
        }
    }

    private var content: some View {
            VStack(alignment: .leading, spacing: compact ? 10 : 14) {
                if !compact {
                    Image(systemName: "terminal").font(.system(size: 34)).foregroundStyle(Color.luntaTeal)
                    Text("Claude and Codex on your Mac").font(.title3.weight(.semibold))
                    Text("Chat with Claude or Codex running on your Mac, in your Lunta agent folder. They work on your library with Lunta's tools: they search and read your papers, add notes and tags, and link the papers they mention. Styrman connects Lunta to your Mac.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                Text("Lunta can only start and follow sessions in that one folder; Styrman asks you to allow it first, and you can remove it there at any time.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                if !styrmanInstalled {
                    getStyrman
                } else {
                switch client.pairingState {
                case .waitingForStyrman:
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Waiting for Styrman: choose Allow there.").font(.callout)
                        Spacer()
                        Button("Cancel") { client.cancelPairing() }.controlSize(.small)
                    }
                    // Styrman doesn't call back when it refuses (it says why on its own screen)
                    Text("If Styrman said no, or didn't come back to Lunta, choose Cancel and connect again.")
                        .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                case .exchanging:
                    HStack(spacing: 8) { ProgressView().controlSize(.small); Text("Connecting to your Mac…").font(.callout) }
                case .failed(let why):
                    Label(why, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(Color.luntaCopper)
                        .fixedSize(horizontal: false, vertical: true)
                    connectButton
                case .idle:
                    connectButton
                }
                }
                #if os(macOS)
                if needsFolder {
                    Text("First set up the agent folder (\(StyrmanLinks.displayDir(folderPath))) with Set Up with Styrman….")
                        .font(.callout).foregroundStyle(Color.luntaCopper).fixedSize(horizontal: false, vertical: true)
                    Button("Set Up with Styrman…") { openWindow(id: "styrman") }
                }
                #endif
                if styrmanInstalled {
                    Text(Self.needs).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            .onAppear { styrmanInstalled = Self.hasStyrman() }
            #if os(iOS)
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in styrmanInstalled = Self.hasStyrman() }
            #else
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in styrmanInstalled = Self.hasStyrman() }
            #endif
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    @State private var styrmanInstalled = true

    #if os(macOS)
    static let needs = "Needs Styrman running on this Mac, and the agent folder made by Lunta › Set Up with Styrman…."
    #else
    static let needs = "Needs Styrman on this device and on your Mac, paired with each other, and on the Mac the agent folder made in Lunta (Lunta menu › Set Up with Styrman…). Your Mac needs to be awake."
    #endif

    /// Whether Styrman can take its links here (Lunta asks before offering Connect).
    static func hasStyrman() -> Bool {
        guard let url = URL(string: "styrman://pair-app") else { return false }
        #if os(macOS)
        return NSWorkspace.shared.urlForApplication(toOpen: url) != nil
        #else
        return UIApplication.shared.canOpenURL(url)
        #endif
    }

    /// Without Styrman: what it is, the steps, and where to get it; Ask works without it.
    private var getStyrman: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Styrman isn't on this \(Self.deviceName)").font(.headline)
            VStack(alignment: .leading, spacing: 6) {
                #if os(macOS)
                step(1, "Install Styrman on this Mac.")
                step(2, "Set up the agent folder: Lunta › Set Up with Styrman….")
                step(3, "Come back here and choose Connect to Your Mac.")
                #else
                step(1, "Install Styrman on your Mac and on this \(Self.deviceName), and pair them.")
                step(2, "On the Mac, in Lunta: Lunta menu › Set Up with Styrman….")
                step(3, "Come back here and choose Connect to Your Mac.")
                #endif
            }
            if let site = URL(string: "https://getstyrman.app") {
                Link(destination: site) { Label("Get Styrman", systemImage: "arrow.up.forward.app") }
                    .buttonStyle(.borderedProminent).tint(.luntaTealFill)
            }
            Text("No Mac, or rather not? Ask about this Paper answers with Lunta's own model, or Claude or ChatGPT with your API key.")
                .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func step(_ n: Int, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text("\(n)").font(.callout.monospacedDigit().weight(.semibold)).foregroundStyle(Color.luntaTeal)
            Text(text).font(.callout).fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }

    private static var deviceName: String {
        #if os(macOS)
        "Mac"
        #else
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #endif
    }

    private var connectButton: some View {
        Button { connect() } label: { Label("Connect to Your Mac…", systemImage: "link") }
            .buttonStyle(.borderedProminent).tint(.luntaTealFill)
    }

    private func connect() {
        #if os(macOS)
        // the folder must be a checkout for Styrman to accept it
        let dir = folderPath
        guard FileManager.default.fileExists(atPath: (dir as NSString).appendingPathComponent(".git")) else { needsFolder = true; return }
        needsFolder = false
        #else
        let dir = "~/Lunta Agent"
        #endif
        guard let link = client.pairLink(dir: dir) else { return }
        #if os(macOS)
        guard NSWorkspace.shared.urlForApplication(toOpen: link) != nil else {
            client.pairingFailed("Styrman isn't installed on this Mac. Install Styrman, then try again.")
            return
        }
        #endif
        openURL(link) { accepted in
            if !accepted { client.pairingFailed("Styrman isn't installed on this device. Install Styrman, pair it with your Mac, then try again.") }
        }
    }
}

// MARK: settings

/// Settings (the Mac's Set Up with Styrman window, the iPhone and iPad's library ⋯ menu, Agent on Your Mac…): the Agent panel's Mac.
struct AgentConnectionSettings: View {
    @ObservedObject private var client = StyrmanClient.shared
    @State private var confirming = false

    var body: some View {
        if let p = client.pairing {
            HStack(alignment: .firstTextBaseline) {
                Label("Connected to \(p.host) · \(p.displayDir)", systemImage: "terminal")
                    .lineLimit(2).truncationMode(.middle)
                Spacer()
                Button("Disconnect", role: .destructive) { confirming = true }
                    .accessibilityLabel("Disconnect the Agent panel from \(p.host)")
            }
            .confirmationDialog("Disconnect from \(p.host)?", isPresented: $confirming) {
                Button("Disconnect", role: .destructive) { client.unpair() }
            } message: {
                Text(Self.disconnectMessage(p))
            }
        } else {
            // not paired (Styrman is on this device, or this row isn't shown): the checklist and Connect
            AgentPairingView(compact: true)
        }
    }

    /// An app can't revoke its own token, so Disconnect forgets it here and says how to remove it on the Mac.
    static func disconnectMessage(_ p: StyrmanClient.Pairing?) -> String {
        let id = p?.id.map { " " + $0.suffix(8) } ?? ""
        return "Lunta forgets this pairing. Styrman on your Mac lists Lunta (app) · \(p?.displayDir ?? "~/Lunta Agent") with its devices until you revoke it there (styr devices revoke\(id)). To use the Agent panel again, connect again and allow it in Styrman."
    }
}
