import SwiftUI
#if os(macOS)
import AppKit
#else
import UIKit
#endif

// The Agent panel's look: Styrman's session view (its ios/Styrman/Views/Theme.swift), so the panel reads as the
// Styrman app does on the same Mac and phone: warm paper neutrals in light mode and near-black in dark (it follows
// the appearance, as Styrman does), ink controls, amber for what waits on you, red for errors and Deny, an agent's
// own colour for its avatar and its working dot, and the terminal's monospaced type for the conversation and the
// message box. Lunta's teal stays for Lunta's own things in it: paper links and the paper chips.

enum AgentLook {
    private static func dyn(_ light: UInt32, _ dark: UInt32) -> Color {
        #if os(macOS)
        Color(nsColor: NSColor(name: nil) { a in
            hex(a.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light)
        })
        #else
        Color(UIColor { hex($0.userInterfaceStyle == .dark ? dark : light) })
        #endif
    }

    #if os(macOS)
    private static func hex(_ v: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat((v >> 16) & 0xFF) / 255, green: CGFloat((v >> 8) & 0xFF) / 255, blue: CGFloat(v & 0xFF) / 255, alpha: 1)
    }
    #else
    private static func hex(_ v: UInt32) -> UIColor {
        UIColor(red: CGFloat((v >> 16) & 0xFF) / 255, green: CGFloat((v >> 8) & 0xFF) / 255, blue: CGFloat(v & 0xFF) / 255, alpha: 1)
    }
    #endif

    /// The page everything sits on.
    static let canvas = dyn(0xFAF9F5, 0x141413)
    /// Cards, the session list, the message box.
    static let surface = dyn(0xFFFFFF, 0x242423)
    /// The owner's messages and quiet fills (secondary buttons, options).
    static let bubble = dyn(0xF0EEE6, 0x31302E)
    static let hairline = dyn(0xE5E3DA, 0x3C3B38)
    static let textPrimary = dyn(0x141413, 0xF5F4EE)
    static let textSecondary = dyn(0x73726C, 0xA3A19A)
    static let codeFill = dyn(0xEDEBE3, 0x2D2C2A)
    /// Blocked on you: an approval or a question.
    static let attention = dyn(0xA86400, 0xFFCF83)
    static let error = dyn(0xC93B3B, 0xF06A6A)
    static let live = dyn(0x2EA043, 0x3FB950)
    /// A solid main button: near-black in light mode, near-white in dark.
    static let solid = dyn(0x15181C, 0xF2F2F4)
    static let onSolid = dyn(0xFFFFFF, 0x15181C)

    static let controlRadius: CGFloat = 10
    static let cardRadius: CGFloat = 18
    static let composerRadius: CGFloat = 20

    /// The conversation's and the message box's type: Styrman's terminal look (small on the phone, larger on the Mac).
    static var mono: Font {
        #if os(macOS)
        .system(.callout, design: .monospaced)
        #else
        .system(.footnote, design: .monospaced)
        #endif
    }
    static let monoSmall = Font.system(.caption, design: .monospaced)

    /// Claude warm orange, Codex green (Styrman's agent colours, readable on their own tint).
    static func color(_ agent: String) -> Color {
        switch agent {
        case "claude": return dyn(0xB4532A, 0xF0936B)
        case "codex": return dyn(0x0F7B5A, 0x4CC79A)
        default: return dyn(0x5E6168, 0xA6A9B0)
        }
    }

    static func symbol(_ agent: String) -> String {
        switch agent {
        case "claude": return "asterisk"
        case "codex": return "chevron.left.forwardslash.chevron.right"
        default: return "terminal"
        }
    }

    /// "now", "4m", "22h", "3d", "2w": short, as Styrman's list has it.
    static func ago(_ date: Date, now: Date = .now) -> String {
        let s = max(0, Int(now.timeIntervalSince(date)))
        switch s {
        case ..<60: return "now"
        case ..<3600: return "\(s / 60)m"
        case ..<86_400: return "\(s / 3600)h"
        case ..<(86_400 * 7): return "\(s / 86_400)d"
        default: return "\(s / (86_400 * 7))w"
        }
    }

    /// An option's long wording made short, with a command in backticks under it (Styrman's OptionLabel):
    /// "Yes, and don't ask again for commands that start with `git log`" → ("Always allow commands starting with", "git log").
    static func optionLabel(_ label: String) -> (head: String, code: String?) {
        var head = label
        var code: String?
        if let open = label.firstIndex(of: "`"), let close = label[label.index(after: open)...].firstIndex(of: "`") {
            code = String(label[label.index(after: open)..<close])
            head = String(label[..<open]).trimmingCharacters(in: .whitespaces)
        }
        let rewrites: [(String, String)] = [
            ("Yes, and don't ask again for commands that start with", "Always allow commands starting with"),
            ("Yes, and don't ask again for these files", "Always allow edits to these files"),
            ("Yes, and don't ask again", "Always allow"),
            ("Yes, proceed", "Allow once"),
            ("No, and tell Codex what to do differently", "Deny and tell Codex what to do"),
        ]
        for (from, to) in rewrites where head.hasPrefix(from) {
            head = to + head.dropFirst(from.count)
            break
        }
        return (head.isEmpty ? label : head, code)
    }
}

// MARK: cards and buttons

/// Styrman's one card: surface fill, a 1 pt hairline, no shadow, and a 3 pt amber bar at the leading edge while it
/// waits on you.
struct AgentCard: ViewModifier {
    var accentBar: Color? = nil
    var radius: CGFloat = AgentLook.cardRadius
    var filled = true

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        content
            .background(filled ? AgentLook.surface : Color.clear, in: shape)
            .overlay(shape.strokeBorder(AgentLook.hairline, lineWidth: 1))
            .overlay(alignment: .leading) {
                if let accentBar { Rectangle().fill(accentBar).frame(width: 3) }
            }
            .clipShape(shape)
    }
}

extension View {
    func agentCard(accentBar: Color? = nil, radius: CGFloat = AgentLook.cardRadius, filled: Bool = true) -> some View {
        modifier(AgentCard(accentBar: accentBar, radius: radius, filled: filled))
    }
}

/// The tallest tap target: 44 pt on the phone and iPad, a Mac-sized 32 on the Mac.
enum AgentMetrics {
    #if os(macOS)
    static let tap: CGFloat = 32
    #else
    static let tap: CGFloat = 44
    #endif
}

/// Styrman's solid main button (near-black, or near-white in dark mode).
struct AgentPrimaryButtonStyle: ButtonStyle {
    var fullWidth = false
    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: AgentLook.controlRadius, style: .continuous)
        configuration.label
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AgentLook.onSolid)
            .padding(.horizontal, 12).padding(.vertical, 8)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: AgentMetrics.tap)
            .background(AgentLook.solid, in: shape)
            .opacity(configuration.isPressed ? 0.82 : 1)
            .contentShape(shape)
    }
}

/// Styrman's quiet button: bubble fill, ink text.
struct AgentSecondaryButtonStyle: ButtonStyle {
    var fullWidth = false
    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: AgentLook.controlRadius, style: .continuous)
        configuration.label
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AgentLook.textPrimary)
            .padding(.horizontal, 12).padding(.vertical, 8)
            .frame(maxWidth: fullWidth ? .infinity : nil, minHeight: AgentMetrics.tap)
            .background(AgentLook.bubble, in: shape)
            .opacity(configuration.isPressed ? 0.78 : 1)
            .contentShape(shape)
    }
}

/// A chat bubble: round, with a smaller corner at the bottom on the speaker's side (Styrman's BubbleShape).
struct AgentBubbleShape: Shape {
    let mine: Bool
    func path(in r: CGRect) -> Path {
        let big: CGFloat = 18, small: CGFloat = 6
        return UnevenRoundedRectangle(topLeadingRadius: big, bottomLeadingRadius: mine ? big : small,
                                      bottomTrailingRadius: mine ? small : big, topTrailingRadius: big,
                                      style: .continuous).path(in: r)
    }
}

// MARK: agents and status

/// The rounded-square agent avatar of Styrman's session cards and header.
struct AgentAvatar: View {
    let agent: String
    var size: CGFloat = 36
    var radius: CGFloat = 10
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let c = AgentLook.color(agent)
        Image(systemName: AgentLook.symbol(agent))
            .font(size <= 30 ? .caption.weight(.semibold) : .body.weight(.semibold))
            .foregroundStyle(c)
            .frame(width: size, height: size)
            .background(c.opacity(scheme == .dark ? 0.22 : 0.15), in: RoundedRectangle(cornerRadius: radius, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// A dot in the agent's colour that breathes while it works (Styrman's working mark; still with Reduce Motion).
struct AgentWorkingDot: View {
    let color: Color
    var size: CGFloat = 8
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 20, paused: reduceMotion)) { ctx in
            let t = ctx.date.timeIntervalSinceReferenceDate
            Circle().fill(color)
                .frame(width: size, height: size)
                .opacity(reduceMotion ? 1 : 0.45 + 0.55 * (0.5 + 0.5 * sin(t * 2 * .pi / 1.4)))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// A session's status as Styrman's list shows it: Working (a pill with the agent's dot), Needs approval (amber),
/// Error (red); a finished turn waiting for the next prompt is quiet (Answered), and so is Done.
struct AgentStatusPill: View {
    let status: String
    let agent: String
    var running = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        switch running && status != "needs_approval" && status != "error" ? "working" : status {
        case "working":
            HStack(spacing: 5) {
                AgentWorkingDot(color: AgentLook.color(agent), size: 7)
                Text("Working").lineLimit(1)
            }
            .font(.caption.weight(.medium))
            .foregroundStyle(AgentLook.textPrimary)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(AgentLook.bubble, in: Capsule())
        case "needs_approval":
            HStack(spacing: 4) {
                Image(systemName: "hand.raised.fill").font(.caption2.weight(.medium))
                ViewThatFits(in: .horizontal) {
                    Text("Needs you").lineLimit(1).fixedSize()
                    Text("Approve").lineLimit(1).fixedSize()
                }
            }
            .font(.caption.weight(.semibold))
            .foregroundStyle(AgentLook.attention)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(AgentLook.attention.opacity(scheme == .dark ? 0.20 : 0.14), in: Capsule())
        case "error":
            HStack(spacing: 4) {
                Image(systemName: "exclamationmark.circle.fill").font(.caption2.weight(.medium))
                Text("Error").lineLimit(1).fixedSize()
            }
            .font(.caption.weight(.semibold))
            .foregroundStyle(AgentLook.error)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(AgentLook.error.opacity(scheme == .dark ? 0.22 : 0.14), in: Capsule())
        case "done":
            Text("Done").font(.caption.weight(.medium)).foregroundStyle(AgentLook.textSecondary).lineLimit(1)
        default:
            // waiting: answered, your turn
            Text("Answered").font(.caption.weight(.medium)).foregroundStyle(AgentLook.textSecondary).lineLimit(1)
        }
    }

    static func label(_ status: String, running: Bool) -> String {
        if status == "needs_approval" { return "Needs you" }
        if status == "error" { return "Error" }
        if running || status == "working" { return "Working" }
        return status == "done" ? "Done" : "Answered"
    }
}

/// Section titles of Styrman's list: the name, then the count, quiet.
struct AgentSectionTitle: View {
    let title: String
    let count: Int
    var body: some View {
        HStack(spacing: 6) {
            Text(title).font(.footnote.weight(.semibold)).foregroundStyle(AgentLook.textSecondary)
            Text("\(count)").font(.footnote).monospacedDigit().foregroundStyle(AgentLook.textSecondary.opacity(0.7))
            Spacer()
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

// MARK: images

#if os(macOS)
typealias AgentPlatformImage = NSImage
extension Image {
    init(agentImage: NSImage) { self.init(nsImage: agentImage) }
}
#else
typealias AgentPlatformImage = UIImage
extension Image {
    init(agentImage: UIImage) { self.init(uiImage: agentImage) }
}
#endif
