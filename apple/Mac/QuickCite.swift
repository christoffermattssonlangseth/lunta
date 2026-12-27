import AppKit
import ApplicationServices
import Carbon.HIToolbox
import SwiftUI
import LuntaCore

/// Quick Cite in any app: a shortcut of the user's choosing (Settings, off by default) opens a small
/// search panel over whatever app is in front; picking papers puts their citation on the
/// clipboard in the chosen form (`[@key]`, `@key`, `\cite{key}`, "(Smith et al., 2021)",
/// `Library.citeAs`) and, when Lunta may (Accessibility), pastes it into that app and puts the
/// clipboard back as it was. Without that permission the citation is only copied, and the panel
/// says so. Nothing leaves the Mac.
@MainActor
final class QuickCite: ObservableObject {
    static let shared = QuickCite()

    static let enabledKey = "quickCiteEnabled"
    static let keyCodeKey = "quickCiteKeyCode"
    static let modifiersKey = "quickCiteModifiers"
    static let keyNameKey = "quickCiteKeyName"
    static let formKey = "quickCiteForm"
    /// ⌃⌥⌘C until the user records another.
    static let defaultKeyCode = UInt32(kVK_ANSI_C)
    static let defaultModifiers = UInt32(controlKey | optionKey | cmdKey)

    enum Form: String, CaseIterable, Identifiable {
        case pandoc, at, latex, authorYear
        var id: String { rawValue }
        var title: String {
            switch self {
            case .pandoc: "[@key]  Pandoc, Quarto, Obsidian"
            case .at: "@key  Typst"
            case .latex: "\\cite{key}  LaTeX"
            case .authorYear: "(Smith et al., 2021)"
            }
        }
        var short: String {
            switch self {
            case .pandoc: "[@key]"
            case .at: "@key"
            case .latex: "\\cite"
            case .authorYear: "(Author, Year)"
            }
        }
        var core: CiteForm {
            switch self {
            case .pandoc: .pandoc
            case .at: .atKey
            case .latex: .latex
            case .authorYear: .authorYear
            }
        }
    }

    weak var model: LibraryModel?

    // the panel's state
    @Published var query = "" { didSet { search() } }
    @Published var hits: [Paper] = []
    @Published var selected = 0
    @Published var picked: [Paper] = []
    @Published var message: String?
    @Published var form: Form = Form(rawValue: UserDefaults.standard.string(forKey: QuickCite.formKey) ?? "") ?? .pandoc {
        didSet { UserDefaults.standard.set(form.rawValue, forKey: Self.formKey) }
    }

    private var panel: QuickCitePanel?
    private var hotKey: EventHotKeyRef?
    private var handler: EventHandlerRef?
    private var searchTask: Task<Void, Never>?

    private init() {}

    var enabled: Bool { UserDefaults.standard.bool(forKey: Self.enabledKey) }
    var keyCode: UInt32 {
        UserDefaults.standard.object(forKey: Self.keyCodeKey) == nil ? Self.defaultKeyCode : UInt32(UserDefaults.standard.integer(forKey: Self.keyCodeKey))
    }
    var modifiers: UInt32 {
        UserDefaults.standard.object(forKey: Self.modifiersKey) == nil ? Self.defaultModifiers : UInt32(UserDefaults.standard.integer(forKey: Self.modifiersKey))
    }

    /// "⌃⌥⌘C"
    var shortcutName: String {
        Self.name(keyName: UserDefaults.standard.string(forKey: Self.keyNameKey) ?? "C", modifiers: modifiers)
    }

    static func name(keyName: String, modifiers: UInt32) -> String {
        var s = ""
        if modifiers & UInt32(controlKey) != 0 { s += "⌃" }
        if modifiers & UInt32(optionKey) != 0 { s += "⌥" }
        if modifiers & UInt32(shiftKey) != 0 { s += "⇧" }
        if modifiers & UInt32(cmdKey) != 0 { s += "⌘" }
        return s + keyName
    }

    static func carbonModifiers(_ f: NSEvent.ModifierFlags) -> UInt32 {
        var m: UInt32 = 0
        if f.contains(.command) { m |= UInt32(cmdKey) }
        if f.contains(.option) { m |= UInt32(optionKey) }
        if f.contains(.control) { m |= UInt32(controlKey) }
        if f.contains(.shift) { m |= UInt32(shiftKey) }
        return m
    }

    /// Registers the shortcut if Quick Cite is on (at launch and when the setting changes).
    func applySetting() {
        unregister()
        guard enabled else { return }
        if handler == nil {
            var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
            InstallEventHandler(GetApplicationEventTarget(), { _, _, _ in
                Task { @MainActor in QuickCite.shared.open() }
                return noErr
            }, 1, &spec, nil, &handler)
        }
        let id = EventHotKeyID(signature: OSType(0x4C_4E_43_54), id: 1)   // "LNCT"
        RegisterEventHotKey(keyCode, modifiers, id, GetApplicationEventTarget(), 0, &hotKey)
    }

    private func unregister() {
        if let hotKey { UnregisterEventHotKey(hotKey) }
        hotKey = nil
    }

    func setShortcut(keyCode: UInt32, modifiers: UInt32, keyName: String) {
        let d = UserDefaults.standard
        d.set(Int(keyCode), forKey: Self.keyCodeKey)
        d.set(Int(modifiers), forKey: Self.modifiersKey)
        d.set(keyName, forKey: Self.keyNameKey)
        applySetting()
    }

    // ---- the panel ----

    func open() {
        guard model != nil else { return }
        if let panel, panel.isVisible { close(); return }
        query = ""
        picked = []
        message = nil
        hits = []
        selected = 0
        let p = panel ?? makePanel()
        panel = p
        let screen = NSScreen.screens.first { NSMouseInRect(NSEvent.mouseLocation, $0.frame, false) } ?? NSScreen.main
        if let f = screen?.visibleFrame {
            p.setFrameOrigin(NSPoint(x: f.midX - p.frame.width / 2, y: f.minY + f.height * 0.62))
        }
        p.makeKeyAndOrderFront(nil)
    }

    func close() {
        panel?.orderOut(nil)
        searchTask?.cancel()
    }

    private func makePanel() -> QuickCitePanel {
        let p = QuickCitePanel(contentRect: NSRect(x: 0, y: 0, width: 560, height: 360),
                               styleMask: [.nonactivatingPanel, .titled, .fullSizeContentView], backing: .buffered, defer: false)
        p.titleVisibility = .hidden
        p.titlebarAppearsTransparent = true
        p.isMovableByWindowBackground = true
        p.level = .floating
        p.hidesOnDeactivate = false
        p.isReleasedWhenClosed = false
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        p.standardWindowButton(.closeButton)?.isHidden = true
        p.standardWindowButton(.miniaturizeButton)?.isHidden = true
        p.standardWindowButton(.zoomButton)?.isHidden = true
        p.contentView = NSHostingView(rootView: QuickCiteView(cite: self))
        p.onResign = { [weak self] in self?.close() }
        return p
    }

    private func search() {
        searchTask?.cancel()
        let q = query.trimmingCharacters(in: .whitespaces)
        guard let lib = model?.lib, !q.isEmpty else { hits = []; selected = 0; return }
        searchTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 120_000_000)
            guard !Task.isCancelled else { return }
            let found = await Task.detached { ((try? lib.search(query: q, limit: 8)) ?? []).map(\.paper) }.value
            guard !Task.isCancelled, let self, self.query.trimmingCharacters(in: .whitespaces) == q else { return }
            self.hits = found
            self.selected = 0
        }
    }

    func move(_ by: Int) {
        guard !hits.isEmpty else { return }
        selected = max(0, min(hits.count - 1, selected + by))
    }

    /// Tab: adds the highlighted paper to the citation and clears the search for the next one.
    func add() {
        guard hits.indices.contains(selected) else { return }
        let p = hits[selected]
        if !picked.contains(where: { $0.id == p.id }) { picked.append(p) }
        query = ""
    }

    func remove(_ p: Paper) { picked.removeAll { $0.id == p.id } }

    /// Return (or a click): cites the papers added so far and the highlighted one.
    func cite(_ paper: Paper? = nil) {
        guard let model else { return }
        var papers = picked
        if let p = paper ?? (hits.indices.contains(selected) ? hits[selected] : nil), !papers.contains(where: { $0.id == p.id }) {
            papers.append(p)
        }
        guard !papers.isEmpty else { return }
        let text = model.lib.citeAs(ids: papers.map(\.id), form: form.core)
        guard !text.isEmpty else { return }
        if AXIsProcessTrusted() {
            close()
            Self.paste(text)
        } else {
            let pb = NSPasteboard.general
            pb.clearContents()
            pb.setString(text, forType: .string)
            message = "Copied \(text) — paste it with ⌘V. To have Lunta paste it, allow it in Settings › Quick Cite."
            picked = []
            Task { [weak self] in
                try? await Task.sleep(nanoseconds: 2_500_000_000)
                guard let self, self.message != nil else { return }
                self.close()
            }
        }
    }

    /// Puts the text on the clipboard, types ⌘V into the front app, then puts back what the
    /// clipboard had (unless something else has been copied meanwhile).
    static func paste(_ text: String) {
        let pb = NSPasteboard.general
        let saved: [NSPasteboardItem] = (pb.pasteboardItems ?? []).map { item in
            let copy = NSPasteboardItem()
            for t in item.types { if let d = item.data(forType: t) { copy.setData(d, forType: t) } }
            return copy
        }
        pb.clearContents()
        pb.setString(text, forType: .string)
        let ours = pb.changeCount
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
            let src = CGEventSource(stateID: .combinedSessionState)
            let v = CGKeyCode(kVK_ANSI_V)
            let down = CGEvent(keyboardEventSource: src, virtualKey: v, keyDown: true)
            let up = CGEvent(keyboardEventSource: src, virtualKey: v, keyDown: false)
            down?.flags = .maskCommand
            up?.flags = .maskCommand
            down?.post(tap: .cghidEventTap)
            up?.post(tap: .cghidEventTap)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
                guard pb.changeCount == ours, !saved.isEmpty else { return }
                pb.clearContents()
                pb.writeObjects(saved)
            }
        }
    }

    /// Asks macOS to let Lunta paste (the system's Accessibility prompt), on the user's action only.
    static func askToPaste() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        if !AXIsProcessTrustedWithOptions(opts),
           let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }
}

/// A panel that takes typing without bringing Lunta to the front (so the paste goes to the app
/// the user was writing in), and goes away when it loses the keyboard.
final class QuickCitePanel: NSPanel {
    var onResign: (() -> Void)?
    override var canBecomeKey: Bool { true }
    override func resignKey() {
        super.resignKey()
        onResign?()
    }
    override func cancelOperation(_ sender: Any?) { orderOut(nil) }
}

struct QuickCiteView: View {
    @ObservedObject var cite: QuickCite
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Image(systemName: "quote.opening").foregroundStyle(.secondary)
                TextField("Cite a paper: title, author, year…", text: $cite.query)
                    .textFieldStyle(.plain)
                    .font(.title3)
                    .focused($focused)
                    .onSubmit { cite.cite() }
                    .onKeyPress(.downArrow) { cite.move(1); return .handled }
                    .onKeyPress(.upArrow) { cite.move(-1); return .handled }
                    .onKeyPress(.tab) { cite.add(); return .handled }
                    .onKeyPress(.escape) { cite.close(); return .handled }
                Picker("", selection: $cite.form) {
                    ForEach(QuickCite.Form.allCases) { Text($0.short).tag($0) }
                }
                .labelsHidden()
                .fixedSize()
                .help("How the citation is written")
            }
            if !cite.picked.isEmpty {
                HStack(spacing: 6) {
                    ForEach(cite.picked, id: \.id) { p in
                        HStack(spacing: 3) {
                            Text(p.citeKey.isEmpty ? p.meta.title : p.citeKey).lineLimit(1)
                            Button { cite.remove(p) } label: { Image(systemName: "xmark.circle.fill") }.buttonStyle(.plain)
                        }
                        .font(.caption)
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(Capsule().fill(Color.accentColor.opacity(0.15)))
                    }
                }
            }
            Divider()
            if let m = cite.message {
                Text(m).font(.callout).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
            } else if cite.hits.isEmpty {
                Text(cite.query.isEmpty ? "Return cites the highlighted paper; Tab adds it and finds another." : "No papers found.")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                ForEach(Array(cite.hits.enumerated()), id: \.element.id) { i, p in
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.meta.title).lineLimit(1)
                        Text([authors(p), p.meta.date.prefix(4).description, p.citeKey].filter { !$0.isEmpty }.joined(separator: " · "))
                            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    .padding(.horizontal, 6).padding(.vertical, 3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 5).fill(i == cite.selected ? Color.accentColor.opacity(0.2) : .clear))
                    .contentShape(Rectangle())
                    .onTapGesture { cite.cite(p) }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .frame(width: 560, height: 360, alignment: .top)
        .onAppear { focused = true }
    }

    private func authors(_ p: Paper) -> String {
        guard let first = p.meta.authors.first else { return "" }
        let fam = familyName(name: first)
        return p.meta.authors.count > 2 ? "\(fam) et al." : p.meta.authors.map { familyName(name: $0) }.joined(separator: " & ")
    }
}

/// Settings › Quick Cite: on or off (off at first), the shortcut, the form, and permission to paste.
struct QuickCiteSetting: View {
    @AppStorage(QuickCite.enabledKey) private var enabled = false
    @ObservedObject private var cite = QuickCite.shared
    @State private var recording = false
    @State private var monitor: Any?
    @State private var trusted = AXIsProcessTrusted()
    @State private var shortcut = QuickCite.shared.shortcutName

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Toggle("Quick Cite in any app", isOn: $enabled)
                .onChange(of: enabled) { QuickCite.shared.applySetting() }
            if enabled {
                HStack {
                    Text("Shortcut:")
                    Button(recording ? "Type the Shortcut…" : shortcut) { recording ? stopRecording() : record() }
                }
                Picker("Cite as", selection: $cite.form) {
                    ForEach(QuickCite.Form.allCases) { Text($0.title).tag($0) }
                }
                if trusted {
                    Text("Lunta pastes the citation where you are typing.").font(.caption).foregroundStyle(.secondary)
                } else {
                    HStack {
                        Text("The citation is copied; paste it with ⌘V.").font(.caption).foregroundStyle(.secondary)
                        Button("Let Lunta Paste…") { QuickCite.askToPaste() }
                    }
                }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in trusted = AXIsProcessTrusted() }
        .onDisappear { stopRecording() }
    }

    static let explanation = "The shortcut opens a search over the app you are writing in (Pages, Mail, a Markdown or Typst editor); pick a paper and its citation goes where you are typing. Return cites, Tab adds another paper. Pasting needs Accessibility permission; without it the citation is copied."

    private func record() {
        recording = true
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { e in
            if e.keyCode == UInt16(kVK_Escape) { stopRecording(); return nil }
            let m = QuickCite.carbonModifiers(e.modifierFlags)
            // needs ⌘, ⌥ or ⌃, so typing isn't taken over
            guard m & UInt32(cmdKey | optionKey | controlKey) != 0 else { return nil }
            let name = (e.charactersIgnoringModifiers ?? "").uppercased()
            QuickCite.shared.setShortcut(keyCode: UInt32(e.keyCode), modifiers: m, keyName: name.isEmpty ? "#\(e.keyCode)" : name)
            shortcut = QuickCite.shared.shortcutName
            stopRecording()
            return nil
        }
    }

    private func stopRecording() {
        recording = false
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }
}
