import SwiftUI

/// Colours from the Lunta logo.
extension Color {
    /// The brand teal for text, icons and tints: #2a6478, and a lighter teal in dark mode (#7ab8cc,
    /// as the reading view's links there): the logo's teal on a dark background is about 2.6:1, this
    /// 7.7:1 on the dark system background (#1c1c1e), 6.3:1 on #2c2c2e and 5.2:1 on #3a3a3c.
    static let luntaTeal = Color.adaptive(light: (0.165, 0.392, 0.471), dark: (0.478, 0.722, 0.800))
    /// The teal behind white text (filled buttons, badges): #2a6478 in both modes, 6.6:1 with white.
    static let luntaTealFill = Color(red: 0.165, green: 0.392, blue: 0.471)
    static let luntaCopper = Color(red: 0.761, green: 0.439, blue: 0.239)   // #c2703d
    static let luntaHighlight = Color(red: 0.949, green: 0.706, blue: 0.353) // #f2b45a

    /// A colour for light and dark appearance (RGB 0–1).
    static func adaptive(light l: (Double, Double, Double), dark d: (Double, Double, Double)) -> Color {
        #if os(macOS)
        Color(NSColor(name: nil) { a in
            let c = a.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? d : l
            return NSColor(srgbRed: c.0, green: c.1, blue: c.2, alpha: 1)
        })
        #else
        Color(UIColor { t in
            let c = t.userInterfaceStyle == .dark ? d : l
            return UIColor(red: c.0, green: c.1, blue: c.2, alpha: 1)
        })
        #endif
    }
}

/// Small rounded badge: "Reading view", "PDF", "3 notes", journal names.
/// Always one line at its full width, unless `truncates`: then it shortens with "…" to the width it
/// is given (a journal name or tag, which can be wider than an iPhone).
struct Pill: View {
    let text: String
    var icon: String?
    var color: Color = .luntaTeal
    var truncates = false

    var body: some View {
        HStack(spacing: 3) {
            if let icon { Image(systemName: icon).imageScale(.small) }
            if !text.isEmpty { Text(text).lineLimit(1).truncationMode(.tail) }
        }
        .fixedSize(horizontal: !truncates, vertical: true)
        .font(.caption2.weight(.semibold))
        .padding(.horizontal, 6).padding(.vertical, 2)
        .foregroundStyle(color)
        .background(Capsule().fill(color.opacity(0.13)))
    }
}

/// Rounded section used in the detail pane.
struct Card<Content: View>: View {
    let title: String
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title.uppercased()).font(.caption.weight(.semibold)).foregroundStyle(.secondary).tracking(0.6)
            content
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(.background.secondary))
    }
}
