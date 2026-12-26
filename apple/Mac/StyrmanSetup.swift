import SwiftUI
import AppKit

/// Set Up with Styrman…: makes a folder (a git repository, ~/Lunta Agent by default) where Claude Code or Codex,
/// started from the phone with Styrman, works on the library through lunta-mcp only, with Styrman forms for common
/// jobs (reading list, journal club…). The files are in StyrmanTemplate.swift. Lunta can't accept the forms: the
/// owner runs `styr forms accept` in the folder once, in Terminal.
struct StyrmanSetupView: View {
    @AppStorage("styrmanAgentFolder") private var folderPath = StyrmanSetupView.defaultFolder.path
    @State private var state: FolderState = .new
    @State private var result: [String] = []
    @State private var working = false
    @State private var message: String?

    enum FolderState: Equatable {
        case new
        /// Lunta's forms are there, at this version (the oldest of them)
        case setUp(formsVersion: Int)
    }

    static var defaultFolder: URL { FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Lunta Agent") }
    private var folder: URL { URL(fileURLWithPath: folderPath, isDirectory: true) }
    private var command: String { "cd \"\(folder.path)\" && styr forms accept" }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 12) {
                Image(systemName: "iphone.and.arrow.forward").font(.system(size: 30)).foregroundStyle(Color.luntaTeal)
                VStack(alignment: .leading, spacing: 3) {
                    Text("Set Up with Styrman").font(.title2.weight(.semibold))
                    Text("Lunta makes a folder for agent sessions you start from your phone with Styrman. Claude Code or Codex started there can only use Lunta's tools: it works on your papers and can't run commands or change files.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    Text("It comes with forms for common jobs: a reading list, checking references, journal club, missing papers, a summary of your highlights and a review draft.")
                        .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }

            HStack {
                Image(systemName: "folder").foregroundStyle(Color.luntaTeal)
                Text(folder.path).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                Spacer()
                Button("Choose…") { chooseFolder() }.disabled(working)
            }
            .padding(10)
            .background(.background.secondary, in: RoundedRectangle(cornerRadius: 8))

            switch state {
            case .new:
                HStack {
                    Spacer()
                    if working { ProgressView().controlSize(.small) }
                    Button("Set Up") { Task { await setUp(formsOnly: false) } }
                        .buttonStyle(.borderedProminent).tint(.luntaTealFill).disabled(working)
                }
            case .setUp(let v):
                if !result.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Written:").font(.callout.weight(.medium))
                        ForEach(result, id: \.self) { Text($0).font(.caption.monospaced()).foregroundStyle(.secondary) }
                    }
                } else if v < StyrmanTemplate.formsVersion {
                    HStack(alignment: .firstTextBaseline) {
                        Text("This Lunta has newer forms. Updating replaces Lunta's forms in the folder; you accept them again in Terminal.")
                            .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                        Spacer()
                        if working { ProgressView().controlSize(.small) }
                        Button("Update Forms") { Task { await setUp(formsOnly: true) } }
                            .buttonStyle(.borderedProminent).tint(.luntaTealFill).disabled(working)
                    }
                } else {
                    Text("This folder is set up.").font(.callout).foregroundStyle(.secondary)
                }
                acceptStep
            }

            if let message { Text(message).font(.callout).foregroundStyle(Color.luntaCopper).fixedSize(horizontal: false, vertical: true) }
            Divider()
            // Lunta's own Agent panel (Window › Agent), paired with Styrman for this folder
            AgentConnectionSettings()
            Text("Styrman runs the agents on this Mac. What they read is sent to the AI service you use, as with anything you share with it.")
                .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
        .padding(22)
        .frame(width: 560)
        .onAppear { refresh() }
        .onChange(of: folderPath) { refresh() }
    }

    private var acceptStep: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Accept the forms once, in Terminal:").font(.callout.weight(.medium))
            Text(command).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                .padding(8).frame(maxWidth: .infinity, alignment: .leading)
                .background(.background.secondary, in: RoundedRectangle(cornerRadius: 6))
            HStack {
                Button("Copy") { copyToPasteboard(command) }
                Button("Open Terminal") { openTerminal() }
            }
            Text("Then open Forms in Styrman on your phone.").font(.callout).foregroundStyle(.secondary)
        }
    }

    // MARK: actions

    private func chooseFolder() {
        let p = NSOpenPanel()
        p.canChooseDirectories = true
        p.canChooseFiles = false
        p.canCreateDirectories = true
        p.allowsMultipleSelection = false
        p.prompt = "Choose"
        p.message = "Choose a folder for agent sessions (a new or empty one is best)"
        p.directoryURL = folder.deletingLastPathComponent()
        if p.runModal() == .OK, let url = p.url { folderPath = url.path }
    }

    private func openTerminal() {
        guard let terminal = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.Terminal") else { return }
        NSWorkspace.shared.open([folder], withApplicationAt: terminal, configuration: NSWorkspace.OpenConfiguration())
    }

    private func refresh() {
        result = []
        message = nil
        if let v = Self.formsVersion(in: folder) {
            state = .setUp(formsVersion: v)
            // the app moved (another install, a renamed copy): point the agents at this one's server; no acceptance
            // is needed for these files
            Task { await Self.refreshServer(in: folder) }
        } else {
            state = .new
        }
    }

    /// The oldest version among Lunta's forms in the folder; nil when it has none.
    static func formsVersion(in folder: URL) -> Int? {
        let versions = StyrmanTemplate.forms.compactMap { f -> Int? in
            guard let text = try? String(contentsOf: folder.appendingPathComponent(f.path), encoding: .utf8) else { return nil }
            return StyrmanTemplate.version(ofForm: text)
        }
        return versions.min()
    }

    private func setUp(formsOnly: Bool) async {
        working = true
        message = nil
        do {
            let written = try Self.write(in: folder, formsOnly: formsOnly)
            try await Self.commit(written, in: folder,
                                  message: formsOnly ? "Lunta forms v\(StyrmanTemplate.formsVersion)"
                                                     : "Lunta agent folder for Styrman (forms v\(StyrmanTemplate.formsVersion))")
            state = .setUp(formsVersion: StyrmanTemplate.formsVersion)
            result = written
        } catch {
            message = error.readable
        }
        working = false
    }

    // MARK: files

    /// Writes the folder's files and returns their paths (relative to the folder). The forms are always written;
    /// the guides and Claude's settings only when missing (the owner may have changed them); .mcp.json and Codex's
    /// config get Lunta's server merged into what is there.
    static func write(in folder: URL, formsOnly: Bool) throws -> [String] {
        let fm = FileManager.default
        var written: [String] = []
        func put(_ path: String, _ text: String, keep: Bool = false) throws {
            let url = folder.appendingPathComponent(path)
            if keep && fm.fileExists(atPath: url.path) { return }
            try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try (text.hasSuffix("\n") ? text : text + "\n").write(to: url, atomically: true, encoding: .utf8)
            written.append(path)
        }
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        for f in StyrmanTemplate.forms {
            // a file of the owner's own under one of Lunta's names is left alone
            let url = folder.appendingPathComponent(f.path)
            if let old = try? String(contentsOf: url, encoding: .utf8), StyrmanTemplate.version(ofForm: old) == nil { continue }
            try put(f.path, f.toml)
        }
        if formsOnly { return written }
        try put("CLAUDE.md", StyrmanTemplate.agentGuide, keep: true)
        try put("AGENTS.md", StyrmanTemplate.agentGuide, keep: true)
        try put(".claude/settings.json", StyrmanTemplate.claudeSettings, keep: true)
        try put(".gitignore", StyrmanTemplate.gitignore, keep: true)
        written += try writeServer(in: folder)
        return written
    }

    /// .mcp.json and .codex/config.toml with Lunta's server; the paths written.
    static func writeServer(in folder: URL) throws -> [String] {
        let fm = FileManager.default
        let server = AgentConnectView.server.path
        var written: [String] = []
        let mcp = folder.appendingPathComponent(".mcp.json")
        let old = try? Data(contentsOf: mcp)
        guard let data = StyrmanTemplate.mcpJSON(server: server, merging: old) else {
            throw NSError(domain: "Lunta", code: 1, userInfo: [NSLocalizedDescriptionKey: ".mcp.json in this folder isn't valid JSON; not changing it."])
        }
        if data != old {
            try data.write(to: mcp, options: .atomic)
            written.append(".mcp.json")
        }
        let codex = folder.appendingPathComponent(".codex/config.toml")
        let text: String
        if let existing = try? String(contentsOf: codex, encoding: .utf8) {
            text = AgentConnectView.codexConfig(existing, server: server)
        } else {
            text = StyrmanTemplate.codexConfig(server: server)
        }
        if text != (try? String(contentsOf: codex, encoding: .utf8)) {
            try fm.createDirectory(at: codex.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: codex, atomically: true, encoding: .utf8)
            written.append(".codex/config.toml")
        }
        return written
    }

    static func refreshServer(in folder: URL) async {
        guard let written = try? writeServer(in: folder), !written.isEmpty else { return }
        try? await commit(written, in: folder, message: "Lunta's agent server moved")
    }

    // MARK: git

    enum StyrmanSetupError: LocalizedError {
        case noCommandLineTools
        var errorDescription: String? {
            "Styrman needs the folder to be a git repository, and git comes with Apple's command line tools. "
            + "Install them (run xcode-select --install in Terminal), then choose Set Up again."
        }
    }

    static let git = "/usr/bin/git"

    /// Commits the files (git init first if the folder isn't a repository yet), so Styrman sees a checkout with
    /// them in it. Nothing to commit is fine.
    static func commit(_ paths: [String], in folder: URL, message: String) async throws {
        guard !paths.isEmpty else { return }
        let dir = folder.path
        // without Apple's command line tools /usr/bin/git is only the installer's stub: no repository, and
        // Styrman would never find the forms
        if (try? await AgentConnectView.run("/usr/bin/xcode-select", ["-p"])) == nil {
            throw StyrmanSetupError.noCommandLineTools
        }
        if !FileManager.default.fileExists(atPath: folder.appendingPathComponent(".git").path) {
            try await AgentConnectView.run(git, ["-C", dir, "init"])
        }
        try await AgentConnectView.run(git, ["-C", dir, "add", "--"] + paths)
        // exits 1 when something is staged
        if (try? await AgentConnectView.run(git, ["-C", dir, "diff", "--cached", "--quiet", "--"] + paths)) != nil { return }
        // the owner's name and email if git has them, else Lunta's; never a signing prompt for Lunta's own commit
        var config = ["-c", "commit.gpgsign=false"]
        let email = (try? await AgentConnectView.run(git, ["-C", dir, "config", "user.email"]))?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if email.isEmpty { config += ["-c", "user.name=Lunta", "-c", "user.email=lunta@localhost"] }
        try await AgentConnectView.run(git, ["-C", dir] + config + ["commit", "--quiet", "-m", message, "--"] + paths)
    }
}
