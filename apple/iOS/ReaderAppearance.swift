import SwiftUI

/// "Viewer Options": everything about how the paper looks and pages, in one small sheet with live changes
/// (instead of submenus in the reader's ⋯ menu, where each change took three taps).
struct ReaderAppearanceSheet: View {
    @Binding var fontScale: Double
    @Binding var paged: Bool
    @Binding var themeRaw: String
    @AppStorage(FigureSetting.key) private var cards = true
    @ObservedObject private var voice = PhoneVoice.shared
    @ObservedObject private var styrman = StyrmanClient.shared
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(spacing: 16) {
                        Button { fontScale = ReaderTextSize.step(fontScale, by: -1) } label: {
                            Image(systemName: "textformat.size.smaller").frame(maxWidth: .infinity, minHeight: 36)
                        }
                        .disabled(ReaderTextSize.atSmallest(fontScale))
                        .accessibilityLabel("Smaller Text")
                        Text("\(Int((fontScale * 100).rounded()))%").monospacedDigit().foregroundStyle(.secondary)
                        Button { fontScale = ReaderTextSize.step(fontScale, by: 1) } label: {
                            Image(systemName: "textformat.size.larger").frame(maxWidth: .infinity, minHeight: 36)
                        }
                        .disabled(ReaderTextSize.atLargest(fontScale))
                        .accessibilityLabel("Larger Text")
                    }
                    .buttonStyle(.borderless)
                    .font(.title3)
                } header: {
                    Text("Text Size")
                } footer: {
                    // (the reading text follows the system's text size too: ReaderTextSize.scaled)
                    let system = ReaderTextSize.systemFactor(typeSize)
                    if abs(system - 1) > 0.01 {
                        Text("The text also follows the text size set in Settings (\(Int((system * 100).rounded()))%).")
                    }
                }
                Section("Theme") {
                    HStack(spacing: 10) {
                        ForEach(ReaderTheme.allCases) { t in
                            Button { themeRaw = t.rawValue } label: {
                                VStack(spacing: 4) {
                                    ThemeSwatch(theme: t)
                                        .overlay(RoundedRectangle(cornerRadius: 5)
                                            .strokeBorder(themeRaw == t.rawValue ? Color.accentColor : .clear, lineWidth: 2.5))
                                    // (five in a row: on a small iPhone with larger text, "Automatic" would break mid-word)
                                    Text(t.name).font(.caption2).foregroundStyle(themeRaw == t.rawValue ? .primary : .secondary)
                                        .lineLimit(1).minimumScaleFactor(0.6)
                                }
                                .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.plain).pointerCue()
                            .accessibilityAddTraits(themeRaw == t.rawValue ? .isSelected : [])
                        }
                    }
                }
                Section {
                    Picker("Layout", selection: $paged) {
                        Text("Scroll").tag(false)
                        Text("Turn Pages").tag(true)
                    }
                    .pickerStyle(.segmented)
                    Picker("Figures", selection: $cards) {
                        Text("Figures as Cards").tag(true)
                        Text("Figures in Full").tag(false)
                    }
                    .pickerStyle(.segmented)
                }
                Section {
                    SummarySettingToggle()
                } footer: {
                    Text(SummarySettingToggle.explanation)
                }
                Section {
                    ExplainModelSetting()
                    ExplainAboutMeSetting()
                } header: {
                    Text("Explanations")
                } footer: {
                    Text(ExplainModelSetting.explanation + "\n\n" + ExplainAboutMeSetting.explanation)
                }
                // paired: the Mac and Disconnect; Styrman here but not paired: the short checklist and Connect
                if AgentAvailability.offered { Section {
                    AgentConnectionSettings()   // AgentPanel.swift
                } header: {
                    Text("Agent on Your Mac")
                } footer: {
                    Text("Agent (in the ⋯ menu) chats with Claude or Codex on your Mac through Styrman, in your Lunta agent folder.")
                } }
                Section("Listening") {
                    Picker("Natural Voice", selection: Binding(get: { voice.voice }, set: { voice.voice = $0 })) {
                        ForEach(PhoneVoice.voices, id: \.id) { Text($0.name).tag($0.id) }
                    }
                }
            }
            .navigationTitle("Viewer Options")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}

extension ReaderTextSize {
    /// The system's text size (Dynamic Type) as a factor of its default (Large): what body text is
    /// at that size over its default 17 pt (0.82 at the smallest, 3.1 at the largest accessibility size).
    static func systemFactor(_ size: DynamicTypeSize) -> Double {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
        return Double(UIFontMetrics(forTextStyle: .body).scaledValue(for: 17, compatibleWith: traits) / 17)
    }

    /// The reading view's text scale: the reader's own (`scale`, 0.7–2.2) times the system's text
    /// size, kept to 0.5–4 (beyond that a line holds a word or two).
    static func scaled(_ scale: Double, by size: DynamicTypeSize) -> Double {
        min(4, max(0.5, ((scale * systemFactor(size)) * 100).rounded() / 100))
    }
}
