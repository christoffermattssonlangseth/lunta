import SwiftUI
import UniformTypeIdentifiers
#if os(iOS)
import PhotosUI
import UIKit
#else
import AppKit
#endif

/// A file or photo picked for the next message, sent to the Mac (StyrmanClient.upload) when the message goes.
struct AgentAttachment: Identifiable, Equatable {
    let id = UUID()
    let name: String
    let data: Data
    let isImage: Bool

    /// Styrman's limit for a file with a message (docs/apps.md; video, which may be 100 MB, isn't offered here)
    static let maxBytes = 25 * 1024 * 1024
}

/// The message box (Styrman's MessageField and Composer): one rounded box with the text on top, growing to eight
/// lines, the picked files as chips above it, and under it + (attach), the agent for a new session, and the round
/// Send button, or Stop while the agent works and nothing is typed.
struct AgentComposer: View {
    @Binding var text: String
    @Binding var attachments: [AgentAttachment]
    var focused: FocusState<Bool>.Binding
    let placeholder: String
    /// The agent for a new session (a menu in the box), nil in a session
    var agent: Binding<AgentKind>? = nil
    var agents: [AgentKind] = []
    var canAttach = true
    var canStop = false
    var sending = false
    var disabled = false
    let onSend: () -> Void
    var onStop: () -> Void = {}
    var onError: (String) -> Void = { _ in }

    @State private var pickingFiles = false
    #if os(iOS)
    @State private var pickingPhotos = false
    @State private var photoItems: [PhotosPickerItem] = []
    #endif

    private var hasText: Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    private var canSend: Bool { (hasText || !attachments.isEmpty) && !sending && !disabled }
    private var showsStop: Bool { canStop && !hasText && attachments.isEmpty && !sending }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if !attachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(attachments) { a in
                            AttachmentChip(attachment: a) { attachments.removeAll { $0.id == a.id } }
                        }
                    }
                    .padding(.vertical, 2)
                }
                .padding(.horizontal, 10).padding(.top, 8)
            }
            TextField(placeholder, text: $text, axis: .vertical)
                .textFieldStyle(.plain)
                .font(AgentLook.mono)
                .foregroundStyle(AgentLook.textPrimary)
                .lineLimit(1...8)
                .focused(focused)
                .disabled(disabled)
                .onSubmit { if canSend { onSend() } }
                .padding(.horizontal, 14).padding(.top, attachments.isEmpty ? 11 : 4).padding(.bottom, 2)
                .accessibilityLabel(agent == nil ? "Message to the agent" : "First message for a new session")
            HStack(alignment: .center, spacing: 4) {
                if canAttach { attachButton }
                if let agent, agents.count > 1 {
                    Menu {
                        ForEach(agents) { a in
                            Button { agent.wrappedValue = a } label: {
                                if a == agent.wrappedValue { Label(a.name, systemImage: "checkmark") } else { Text(a.name) }
                            }
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Text(agent.wrappedValue.name).lineLimit(1)
                            Image(systemName: "chevron.up.chevron.down").font(.caption2)
                        }
                        .font(.callout.weight(.medium))
                        .padding(.horizontal, 6)
                        .frame(minHeight: 34)
                        .contentShape(Rectangle())
                    }
                    .menuStyle(.button)
                    .buttonStyle(.plain)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .foregroundStyle(AgentLook.color(agent.wrappedValue.rawValue))
                    .accessibilityLabel("Agent: \(agent.wrappedValue.name)")
                }
                Spacer(minLength: 0)
                if showsStop {
                    Button(action: onStop) {
                        Image(systemName: "stop.fill")
                            .font(.caption.weight(.bold))
                            .foregroundStyle(AgentLook.onSolid)
                            .frame(width: 32, height: 32)
                            .background(AgentLook.solid, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Stop")
                    #if os(macOS)
                    .keyboardShortcut(.cancelAction)
                    #endif
                } else {
                    Button(action: onSend) {
                        Group {
                            if sending {
                                ProgressView().controlSize(.small).tint(AgentLook.onSolid)
                            } else {
                                Image(systemName: "arrow.up").font(.subheadline.weight(.semibold))
                            }
                        }
                        .foregroundStyle(canSend || sending ? AgentLook.onSolid : AgentLook.textSecondary)
                        .frame(width: 32, height: 32)
                        .background(canSend || sending ? AgentLook.solid : AgentLook.bubble, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .disabled(!canSend)
                    .accessibilityLabel(agent == nil ? "Send" : "Start Session")
                }
            }
            .padding(.horizontal, 6).padding(.bottom, 6)
        }
        // a tap in the box that isn't a control goes to the text
        .contentShape(RoundedRectangle(cornerRadius: AgentLook.composerRadius, style: .continuous))
        .onTapGesture { if !disabled { focused.wrappedValue = true } }
        .background(AgentLook.surface, in: RoundedRectangle(cornerRadius: AgentLook.composerRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: AgentLook.composerRadius, style: .continuous).strokeBorder(AgentLook.hairline, lineWidth: 1))
        .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { r in
            switch r {
            case .success(let urls): for u in urls { addFile(u) }
            case .failure(let e): onError(e.localizedDescription)
            }
        }
        #if os(iOS)
        .photosPicker(isPresented: $pickingPhotos, selection: $photoItems, maxSelectionCount: 5, matching: .images)
        .onChange(of: photoItems) { _, items in
            guard !items.isEmpty else { return }
            photoItems = []
            Task {
                for item in items {
                    guard let data = try? await item.loadTransferable(type: Data.self),
                          let jpeg = UIImage(data: data)?.jpegData(compressionQuality: 0.85) else {
                        onError("Lunta couldn't read a photo.")
                        continue
                    }
                    add(AgentAttachment(name: unique("photo.jpg"), data: jpeg, isImage: true))
                }
            }
        }
        #endif
    }

    @ViewBuilder private var attachButton: some View {
        let label = Image(systemName: "plus")
            .font(.body.weight(.medium))
            .frame(width: 34, height: 34)
            .contentShape(Rectangle())
        #if os(iOS)
        Menu {
            // a PhotosPicker inside a Menu often never opens (the menu closes first): opened from outside
            Button { pickingPhotos = true } label: { Label("Photos", systemImage: "photo.on.rectangle") }
            Button { pickingFiles = true } label: { Label("Files", systemImage: "folder") }
        } label: { label }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .foregroundStyle(AgentLook.textSecondary)
        .disabled(disabled || sending || attachments.count >= AgentAttachedFiles.limit)
        .accessibilityLabel("Attach images or files")
        #else
        Button { pickingFiles = true } label: { label }
            .buttonStyle(.plain)
            .foregroundStyle(AgentLook.textSecondary)
            .disabled(disabled || sending || attachments.count >= AgentAttachedFiles.limit)
            .help("Attach images or files")
            .accessibilityLabel("Attach images or files")
        #endif
    }

    private func addFile(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let name = url.lastPathComponent
        guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else {
            onError("Lunta couldn't read \(name).")
            return
        }
        let type = UTType(filenameExtension: url.pathExtension)
        add(AgentAttachment(name: unique(name), data: data, isImage: type?.conforms(to: .image) == true))
    }

    private func add(_ a: AgentAttachment) {
        guard a.data.count <= AgentAttachment.maxBytes else {
            onError("\(a.name) is too large to send (25 MB at most).")
            return
        }
        guard attachments.count < AgentAttachedFiles.limit else {
            onError("At most \(AgentAttachedFiles.limit) files go with one message.")
            return
        }
        attachments.append(a)
    }

    /// "photo.jpg", then "photo-2.jpg": names in one message don't repeat.
    private func unique(_ name: String) -> String {
        let taken = Set(attachments.map(\.name))
        guard taken.contains(name) else { return name }
        let base = (name as NSString).deletingPathExtension, ext = (name as NSString).pathExtension
        var n = 2
        while taken.contains(ext.isEmpty ? "\(base)-\(n)" : "\(base)-\(n).\(ext)") { n += 1 }
        return ext.isEmpty ? "\(base)-\(n)" : "\(base)-\(n).\(ext)"
    }
}

private struct AttachmentChip: View {
    let attachment: AgentAttachment
    let remove: () -> Void

    var body: some View {
        HStack(spacing: 6) {
            if attachment.isImage, let img = AgentPlatformImage(data: attachment.data) {
                Image(agentImage: img).resizable().scaledToFill()
                    .frame(width: 30, height: 30).clipShape(RoundedRectangle(cornerRadius: 6))
            } else {
                Image(systemName: "doc").frame(width: 30, height: 30)
                    .background(AgentLook.codeFill, in: RoundedRectangle(cornerRadius: 6))
            }
            Text(attachment.name).font(.caption).lineLimit(1).frame(maxWidth: 120)
            Button(action: remove) { Image(systemName: "xmark.circle.fill").foregroundStyle(AgentLook.textSecondary) }
                .buttonStyle(.plain)
                .accessibilityLabel("Remove \(attachment.name)")
        }
        .padding(.leading, 4).padding(.trailing, 8).padding(.vertical, 4)
        .background(AgentLook.bubble, in: Capsule())
    }
}
