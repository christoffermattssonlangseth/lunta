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
/// Styrman (StyrmanClient.swift). It looks and works like Styrman's own session view (AgentLook.swift, AgentRows.swift,
/// AgentComposer.swift): the folder's sessions as cards, New Session with Claude or Codex, and a session's
/// conversation with the agent's approvals and questions pinned above the message box, every choice Styrman sends a
/// button there. The agents have Lunta's tools (lunta-mcp), so they search, read and organise the library; their
/// replies link papers as lunta://open?id=…, which open here.
struct AgentPanel: View {
    var paper: AgentPaper? = nil
    /// A paper link in a reply was tapped (paper id, highlight id). Default: Lunta opens the paper.
    var onPaper: ((String, String?) -> Void)? = nil

    enum Route: Equatable {
        case list
        case new
        /// A session, or `pending:<echo>` while one started here waits for its id
        case session(String)
    }

    @ObservedObject private var client = StyrmanClient.shared
    @State private var route: Route?
    @State private var draft = ""
    @State private var attachments: [AgentAttachment] = []
    @State private var sending = false
    @AppStorage("agentPanelAgent") private var agentRaw = AgentKind.claude.rawValue
    @State private var confirmingDisconnect = false
    @State private var panelHeight: CGFloat = 600
    @State private var pinnedHeight: CGFloat = 0
    @FocusState private var focused: Bool

    /// Opened from a paper: straight to a new session about it; otherwise the sessions.
    private var current: Route { route ?? (paper == nil ? .list : .new) }

    private var allowedAgents: [AgentKind] { client.pairing?.allowedAgents ?? AgentKind.allCases }

    private var agent: AgentKind {
        if let a = AgentKind(rawValue: agentRaw), allowedAgents.contains(a) { return a }
        return allowedAgents.first ?? .claude
    }

    private var agentBinding: Binding<AgentKind> { Binding(get: { agent }, set: { agentRaw = $0.rawValue }) }

    private var selected: String? { if case .session(let id) = current { return id } else { return nil } }

    var body: some View {
        VStack(spacing: 0) {
            header
            Rectangle().fill(AgentLook.hairline).frame(height: 1)
            if client.pairing == nil {
                AgentPairingView()
            } else {
                switch current {
                case .list: sessionList
                case .new: newSession
                case .session(let id): conversation(id)
                }
            }
        }
        .background(AgentLook.canvas)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { panelHeight = $0 }
        .onAppear {
            client.appeared()
            if draft.isEmpty, let paper { draft = StyrmanLinks.aboutPaper(title: paper.title, id: paper.id) }
            if let selected, !selected.hasPrefix("pending:") { client.watch(selected) }
        }
        .onDisappear {
            if let selected { client.unwatch(selected) }
            client.disappeared()
        }
        .onChange(of: client.startedSession) { _, s in
            guard let s, selected == StyrmanClient.pendingKey(s.echo) else { return }
            route = .session(s.session)
            client.watch(s.session)
        }
        .onChange(of: client.pairing == nil) { _, unpaired in if unpaired { route = nil } }
        .confirmationDialog("Disconnect from \(client.pairing?.host ?? "your Mac")?", isPresented: $confirmingDisconnect) {
            Button("Disconnect", role: .destructive) { client.unpair() }
        } message: {
            Text(AgentConnectionSettings.disconnectMessage(client.pairing))
        }
    }

    // MARK: header

    /// Styrman's session header: the agent's avatar, the title, and under it the Mac and the folder (and in a session
    /// its status); New Session and the ⋯ menu at the end.
    private var header: some View {
        HStack(spacing: 8) {
            if current != .list, client.pairing != nil {
                Button { go(.list) } label: {
                    Image(systemName: "chevron.left").font(.body.weight(.semibold))
                        .frame(width: 28, height: 32).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(AgentLook.textPrimary)
                .accessibilityLabel("All Sessions")
            }
            AgentAvatar(agent: headerAgent, size: 28, radius: 8)
            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(AgentLook.textPrimary)
                    .lineLimit(1)
                HStack(spacing: 4) {
                    Text(subtitle).foregroundStyle(connectionTrouble ? AgentLook.error : AgentLook.textSecondary).lineLimit(1)
                    if let status = sessionStatus {
                        Text("·").foregroundStyle(AgentLook.textSecondary.opacity(0.6))
                        Text(status.text).foregroundStyle(status.color).lineLimit(1).fixedSize()
                    }
                }
                .font(.caption2.weight(.medium))
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 4)
            if client.pairing != nil {
                if current != .new {
                    Button { go(.new) } label: {
                        Image(systemName: "square.and.pencil").font(.body.weight(.medium))
                            .frame(width: 32, height: 32).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(AgentLook.textPrimary)
                    .help("New Session")
                    .accessibilityLabel("New Session")
                }
                Menu {
                    Button("New Session", systemImage: "square.and.pencil") { go(.new) }
                    if let selected, !selected.hasPrefix("pending:"), client.isRunning(selected) {
                        Button("Stop the Agent", systemImage: "stop.circle") { client.stop(selected) }
                    }
                    Button("Refresh", systemImage: "arrow.clockwise") { client.retry() }
                    Divider()
                    Button("Disconnect…", systemImage: "xmark.circle", role: .destructive) { confirmingDisconnect = true }
                } label: {
                    Image(systemName: "ellipsis").font(.body.weight(.semibold))
                        .frame(width: 32, height: 32).contentShape(Rectangle())
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                .fixedSize()
                .foregroundStyle(AgentLook.textPrimary)
                .accessibilityLabel("Agent Options")
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(AgentLook.canvas)
    }

    private var session: AgentSession? { selected.flatMap { id in client.sessions.first { $0.id == id } } }

    private var headerAgent: String {
        switch current {
        case .list: return ""
        case .new: return agent.rawValue
        case .session: return session?.agent ?? agent.rawValue
        }
    }

    private var title: String {
        switch current {
        case .list: return "Agent"
        case .new: return "New Session"
        case .session(let id):
            if let s = session { return s.title.map(AgentSessionCard.plain) ?? "\(s.agentName) session" }
            return id.hasPrefix("pending:") ? "New session" : "Session"
        }
    }

    private var connectionTrouble: Bool { if case .failed = client.connection { return true } else { return false } }

    /// "my-mac · ~/Lunta Agent"
    private var subtitle: String {
        guard let p = client.pairing else { return "Claude or Codex on your Mac" }
        switch client.connection {
        case .connected: return "\(p.host) · \(p.displayDir)"
        case .connecting, .off: return "Connecting to \(p.host)…"
        case .failed: return "Not connected"
        }
    }

    private var sessionStatus: (text: String, color: Color)? {
        guard let id = selected, client.connection == .connected else { return nil }
        if id.hasPrefix("pending:") { return ("Starting", AgentLook.textSecondary) }
        let open = !(client.transcripts[id]?.openRequests.isEmpty ?? true)
        let status = open ? "needs_approval" : session?.status ?? "waiting"
        let text = AgentStatusPill.label(status, running: client.isRunning(id))
        let color = status == "needs_approval" ? AgentLook.attention : status == "error" ? AgentLook.error : AgentLook.textSecondary
        return (text, color)
    }

    private func go(_ r: Route) {
        if let selected, r != current { client.unwatch(selected) }
        if case .session(let id) = r, !id.hasPrefix("pending:"), r != current { client.watch(id) }
        route = r
        if r == .list { client.refresh() }
    }

    // MARK: banners

    @ViewBuilder private var banners: some View {
        if case .failed(let why) = client.connection {
            VStack(alignment: .leading, spacing: 8) {
                Label(why, systemImage: "exclamationmark.triangle.fill")
                    .font(.footnote.weight(.medium)).foregroundStyle(AgentLook.error)
                    .fixedSize(horizontal: false, vertical: true)
                Button("Try Again") { client.retry() }.buttonStyle(AgentSecondaryButtonStyle())
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .agentCard(accentBar: AgentLook.error)
        }
        if let n = client.notice {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Label(n, systemImage: "info.circle").font(.footnote).foregroundStyle(AgentLook.textPrimary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                Button { client.notice = nil } label: { Image(systemName: "xmark").font(.caption.weight(.semibold)) }
                    .buttonStyle(.plain).foregroundStyle(AgentLook.textSecondary)
                    .accessibilityLabel("Dismiss")
            }
            .padding(.horizontal, 12).padding(.vertical, 9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(AgentLook.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(AgentLook.hairline))
        }
    }

    // MARK: sessions

    /// Styrman's list: what needs you first, then what's working, then the rest; each group a card of sessions.
    private var sessionList: some View {
        let groups = sessionGroups
        return VStack(spacing: 0) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    banners
                    if client.sessions.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text(client.connection == .connected ? "No sessions yet" : "Sessions")
                                .font(.subheadline.weight(.semibold)).foregroundStyle(AgentLook.textPrimary)
                            Text(client.connection == .connected
                                 ? "Start one with Claude or Codex in \(client.pairing?.displayDir ?? "the folder"). The agent works on your library with Lunta's tools, and its answers link the papers."
                                 : "The sessions in \(client.pairing?.displayDir ?? "the folder") appear here.")
                                .font(.footnote).foregroundStyle(AgentLook.textSecondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .padding(14)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .agentCard()
                    }
                    ForEach(groups, id: \.title) { g in
                        AgentSectionTitle(title: g.title, count: g.sessions.count).padding(.top, 8).padding(.horizontal, 4)
                        VStack(spacing: 0) {
                            ForEach(Array(g.sessions.enumerated()), id: \.element.id) { i, s in
                                if i > 0 { Rectangle().fill(AgentLook.hairline).frame(height: 1).padding(.leading, 62) }
                                Button { go(.session(s.id)) } label: {
                                    AgentSessionCard(session: s, running: client.isRunning(s.id), needsYou: needsYou(s))
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .agentCard()
                    }
                }
                .padding(14)
                .frame(maxWidth: 720)
                .frame(maxWidth: .infinity)
            }
            .frame(maxHeight: .infinity)
            .task {
                // another device (or the Mac) may start one: keep the list fresh while it is shown
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(20))
                    if !Task.isCancelled, client.connection == .connected { client.refresh() }
                }
            }
            Button { go(.new) } label: { Label("New Session", systemImage: "square.and.pencil") }
                .buttonStyle(AgentPrimaryButtonStyle(fullWidth: true))
                .padding(.horizontal, 14).padding(.top, 6).padding(.bottom, 10)
                .frame(maxWidth: 720)
                .frame(maxWidth: .infinity)
                .background(AgentLook.canvas)
        }
    }

    private func needsYou(_ s: AgentSession) -> Bool {
        s.status == "needs_approval" || !(client.transcripts[s.id]?.openRequests.isEmpty ?? true)
    }

    private struct SessionGroup { var title: String; var sessions: [AgentSession] }

    private var sessionGroups: [SessionGroup] {
        var needs: [AgentSession] = [], working: [AgentSession] = [], answered: [AgentSession] = [], done: [AgentSession] = []
        for s in client.sessions {
            if needsYou(s) || s.status == "error" { needs.append(s) }
            else if client.isRunning(s.id) || s.status == "working" { working.append(s) }
            else if s.status == "done" { done.append(s) }
            else { answered.append(s) }
        }
        return [SessionGroup(title: "Needs you", sessions: needs), SessionGroup(title: "Working", sessions: working),
                SessionGroup(title: "Answered", sessions: answered), SessionGroup(title: "Done", sessions: done)]
            .filter { !$0.sessions.isEmpty }
    }

    // MARK: new session

    /// Styrman's New Session: the agent (Claude or Codex, as this pairing allows), where it runs, and the first message.
    private var newSession: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    banners
                    AgentSectionTitle(title: "Agent", count: allowedAgents.count).padding(.top, 4).padding(.horizontal, 4)
                    HStack(spacing: 8) {
                        ForEach(allowedAgents) { a in
                            let on = a == agent
                            Button { agentRaw = a.rawValue } label: {
                                HStack(spacing: 10) {
                                    AgentAvatar(agent: a.rawValue, size: 30, radius: 9)
                                    Text(a.name).font(.subheadline.weight(.semibold)).foregroundStyle(AgentLook.textPrimary)
                                    Spacer(minLength: 0)
                                    Image(systemName: on ? "checkmark.circle.fill" : "circle")
                                        .foregroundStyle(on ? AgentLook.color(a.rawValue) : AgentLook.textSecondary)
                                }
                                .padding(10)
                                .frame(maxWidth: .infinity, minHeight: AgentMetrics.tap)
                                .background(AgentLook.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    .strokeBorder(on ? AgentLook.color(a.rawValue) : AgentLook.hairline, lineWidth: on ? 1.5 : 1))
                                .contentShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(a.name)
                            .accessibilityAddTraits(on ? .isSelected : [])
                        }
                    }
                    Text("Where").font(.footnote.weight(.semibold)).foregroundStyle(AgentLook.textSecondary)
                        .padding(.top, 10).padding(.horizontal, 4)
                    HStack(spacing: 10) {
                        Image(systemName: "folder").foregroundStyle(AgentLook.textSecondary).frame(width: 20)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(client.pairing?.displayDir ?? "~/Lunta Agent").font(AgentLook.mono).foregroundStyle(AgentLook.textPrimary)
                            Text("on \(client.pairing?.host ?? "your Mac")").font(.caption).foregroundStyle(AgentLook.textSecondary)
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(12)
                    .agentCard(radius: 14)
                    Text("The agent works on your library with Lunta's tools: it searches and reads your papers, adds notes and tags, and links the papers it mentions. Lunta can start sessions only in this folder.")
                        .font(.footnote).foregroundStyle(AgentLook.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 4).padding(.top, 4)
                }
                .padding(14)
                .frame(maxWidth: 720)
                .frame(maxWidth: .infinity)
            }
            .frame(maxHeight: .infinity)
            .scrollDismissesKeyboard(.interactively)
            composer(nil)
        }
    }

    // MARK: conversation

    private func conversation(_ id: String) -> some View {
        let t = client.transcripts[id] ?? AgentTranscript()
        let pending = id.hasPrefix("pending:")
        let running = client.isRunning(id) || pending
        let agentName = session?.agent ?? agent.rawValue
        let open = pinnedRequest(t)
        return VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        banners
                        ForEach(t.items) { item in
                            AgentItemView(item: item, session: id, agent: agentName, pinned: open?.request).id(item.id)
                        }
                        if running { AgentWorkingRow(agent: agentName, starting: pending).id("busy") }
                    }
                    .padding(14)
                    .frame(maxWidth: 720)
                    .frame(maxWidth: .infinity)
                }
                .frame(maxHeight: .infinity)
                .scrollDismissesKeyboard(.interactively)
                .environment(\.openURL, OpenURLAction { url in handleLink(url) })
                .onChange(of: t.items.last) { _, _ in
                    if let last = t.items.last { withAnimation(.snappy(duration: 0.2)) { proxy.scrollTo(last.id, anchor: .bottom) } }
                }
                .onChange(of: focused) { _, f in
                    if f, let last = t.items.last { proxy.scrollTo(last.id, anchor: .bottom) }
                }
                .onAppear { if let last = t.items.last { proxy.scrollTo(last.id, anchor: .bottom) } }
            }
            bottomBar(id, open: open, running: running && !pending)
        }
    }

    /// The request the bar above the message box shows: the latest one still open.
    private func pinnedRequest(_ t: AgentTranscript) -> (request: String, item: AgentTranscript.Item)? {
        for item in t.items.reversed() {
            switch item {
            case let .approval(id, _, _, _, nil), let .question(id, _, _, nil): return (String(id.dropFirst(2)), item)
            default: continue
            }
        }
        return nil
    }

    /// The open request pinned above the message box, always on screen: on a short screen (the keyboard up on an
    /// iPhone) it scrolls inside itself, never pushed off; then the message box.
    private func bottomBar(_ id: String, open: (request: String, item: AgentTranscript.Item)?, running: Bool) -> some View {
        let agentName = session?.agent ?? agent.rawValue
        return VStack(spacing: 0) {
            if let open {
                let cap = max(170, panelHeight * 0.55)
                ScrollView {
                    Group {
                        switch open.item {
                        case let .approval(_, title, detail, choices, _):
                            AgentApprovalCard(request: open.request, session: id, title: title, detail: detail,
                                              choices: choices, outcome: nil, pinned: true)
                        case let .question(_, title, questions, _):
                            AgentQuestionCard(request: open.request, session: id, agent: agentName, title: title,
                                              questions: questions, outcome: nil, pinned: true)
                        default: EmptyView()
                        }
                    }
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { pinnedHeight = $0 }
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(height: min(pinnedHeight > 0 ? pinnedHeight : cap, cap))
                // a new request is a new card: "sending" doesn't carry over
                .id(open.request)
                .frame(maxWidth: 560)
                .padding(.horizontal, 12).padding(.top, 8).padding(.bottom, 4)
                .frame(maxWidth: .infinity)
                .background(AgentLook.canvas)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            composer(id, running: running)
        }
        .animation(.snappy(duration: 0.2), value: open?.request)
        #if os(iOS)
        // a prompt that arrives while typing: the keyboard goes down so all of it, and its buttons, show
        .onChange(of: open?.request) { old, new in
            if new != nil, new != old, UIDevice.current.userInterfaceIdiom == .phone || panelHeight < 520 { focused = false }
        }
        #endif
    }

    // MARK: composer

    private func composer(_ session: String?, running: Bool = false) -> some View {
        let pending = session?.hasPrefix("pending:") == true
        return AgentComposer(
            text: $draft,
            attachments: $attachments,
            focused: $focused,
            placeholder: session == nil ? "Ask \(agent.name) on \(client.pairing?.host ?? "your Mac")…"
                                        : "Reply to \(AgentKind(rawValue: self.session?.agent ?? "")?.name ?? "the agent")…",
            agent: session == nil ? agentBinding : nil,
            agents: allowedAgents,
            canAttach: client.takesFiles,
            canStop: running,
            sending: sending,
            disabled: pending,
            onSend: send,
            onStop: { if let session { client.stop(session) } },
            onError: { client.notice = $0 })
        .padding(.horizontal, 12).padding(.top, 4).padding(.bottom, 8)
        .frame(maxWidth: 720 + 24)
        .frame(maxWidth: .infinity)
        .background(AgentLook.canvas)
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let files = attachments
        guard (!text.isEmpty || !files.isEmpty), !sending else { return }
        if let selected, selected.hasPrefix("pending:") { return }
        let target = selected
        let kind = agent
        if files.isEmpty {
            draft = ""
            deliver(text, files: [], to: target, agent: kind)
            return
        }
        // the files go to the Mac first, then the message names them
        sending = true
        Task {
            var uploaded: [StyrmanClient.Uploaded] = []
            do {
                for f in files { uploaded.append(try await client.upload(f.data, name: f.name)) }
            } catch {
                client.notice = error.localizedDescription
                sending = false
                return
            }
            sending = false
            draft = ""
            attachments = []
            deliver(text, files: uploaded, to: target, agent: kind)
        }
    }

    private func deliver(_ text: String, files: [StyrmanClient.Uploaded], to target: String?, agent kind: AgentKind) {
        if let target {
            client.send(text, to: target, files: files)
        } else {
            let echo = client.start(kind, prompt: text, files: files)
            go(.session(StyrmanClient.pendingKey(echo)))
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
