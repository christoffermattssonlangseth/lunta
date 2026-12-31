// Citation Map… on the iPhone and iPad (issue #3): full screen on a phone, with the paper selected
// in a card at the bottom over the map; on an iPad a large sheet with the details in a panel at the
// side. Where the width is compact (an iPad's narrow window) the card; where it is regular (a large
// iPhone turned on its side) the panel. Pinch to zoom, drag to pan, tap a paper to select
// it, double-tap to zoom in. The map's state, drawing, list and details are
// Shared/CitationMapViews.swift and Shared/CitationMapLayout.swift (with the Mac). Opened from the
// reader's ⋯ menu and the Citations & Similar Papers card (ConnectedPapers.swift).

import SwiftUI
import LuntaCore

extension View {
    /// Shows a paper's Citation Map: full screen where the window is narrow (a phone), else a large
    /// sheet. `inReader`: opened from the paper's own reader, so Open on it only closes the map.
    func citationMap(isPresented: Binding<Bool>, paperID: String, inReader: Bool = false) -> some View {
        modifier(CitationMapPresenter(isPresented: isPresented, paperID: paperID, inReader: inReader))
    }
}

private struct CitationMapPresenter: ViewModifier {
    @Binding var isPresented: Bool
    let paperID: String
    let inReader: Bool
    @EnvironmentObject var model: LibraryModel

    /// (By device, not by the window's width: the view it is on stays the same view as an iPhone
    /// turns. In a narrow iPad window a page sheet fills the window anyway.)
    private var phone: Bool { UIDevice.current.userInterfaceIdiom == .phone }

    func body(content: Content) -> some View {
        content
            .fullScreenCover(isPresented: Binding(get: { phone && isPresented }, set: { isPresented = $0 })) { sheet }
            .sheet(isPresented: Binding(get: { !phone && isPresented }, set: { isPresented = $0 })) { sheet.presentationSizing(.page) }
    }

    private var sheet: some View {
        CitationMapSheet(paperID: paperID, inReader: inReader).environmentObject(model)
    }
}

struct CitationMapSheet: View {
    let paperID: String
    var inReader = false
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.horizontalSizeClass) private var sizeClass
    @StateObject private var state: CitationMapState
    @State private var cardHeight: CGFloat = 200

    init(paperID: String, inReader: Bool = false) {
        self.paperID = paperID
        self.inReader = inReader
        _state = StateObject(wrappedValue: CitationMapState(paperID: paperID))
    }

    var body: some View {
        NavigationStack {
            Group {
                if sizeClass == .regular {
                    HStack(spacing: 0) {
                        main
                        Divider()
                        CitationMapDetails(state: state, open: open,
                                           hint: "Tap a paper on the map to see it here. Explore Connections adds its own references and the works citing it.")
                            .frame(width: 320)
                    }
                } else {
                    GeometryReader { geo in
                        VStack(spacing: 0) {
                            main
                            card(maxHeight: min(300, geo.size.height * 0.4))
                        }
                    }
                }
            }
            .navigationTitle("Citation Map")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .principal) {
                    Picker("View", selection: $state.mode) {
                        ForEach(CitationMapMode.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .fixedSize()
                    .accessibilityIdentifier("citationMap.mode")
                }
                ToolbarItem(placement: .topBarLeading) {
                    Menu {
                        Toggle(isOn: $state.showSimilar) {
                            Label("Show Similar Papers", systemImage: "square.stack.3d.up")
                            Text("Papers OpenAlex lists as similar: they are not citations")
                        }
                        .accessibilityIdentifier("citationMap.similar")
                        Button { Task { await state.lookUp(refresh: true) } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                            .disabled(state.looking || state.exploring != nil)
                    } label: { Label("Options", systemImage: "ellipsis.circle") }
                    .accessibilityIdentifier("citationMap.options")
                }
            }
        }
        .accessibilityIdentifier("citation-map-sheet")
        .task { state.library = model; await state.lookUp(refresh: false) }
        .task(id: "\(state.revision)-\(state.showSimilar)-\(state.mode.rawValue)") { await state.relayout() }
    }

    private var main: some View {
        VStack(spacing: 0) {
            CitationMapContent(state: state, open: open)
            CitationMapFooter(state: state)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// The paper selected, in a card over the bottom of the map (a phone, or a narrow iPad window).
    @ViewBuilder private func card(maxHeight: CGFloat) -> some View {
        if let n = state.node(state.selected) {
            ZStack(alignment: .topTrailing) {
                ScrollView {
                    CitationMapPaperDetails(state: state, node: n, open: open)
                        .padding(16)
                        .padding(.trailing, 24)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { cardHeight = $0 }
                }
                .id(n.key)
                .defaultScrollAnchor(.top)
                .scrollBounceBehavior(.basedOnSize)
                Button { state.selected = nil } label: {
                    Image(systemName: "xmark.circle.fill").font(.title2).symbolRenderingMode(.hierarchical).foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .padding(10)
                .accessibilityLabel("Close Details")
            }
            // as tall as the details, up to about half a phone's map; longer ones scroll
            .frame(height: min(cardHeight, maxHeight))
            // solid, not a material: dimmed (secondary) text on a material inside a scroll view
            // could draw as nothing
            .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .shadow(color: .black.opacity(0.15), radius: 8, y: 2)
            .padding(.horizontal, 10)
            .padding(.bottom, 6)
            .accessibilityIdentifier("citationMap.details")
            .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }

    /// Reads the paper: the map closes and the library opens it (its own reader: only closes).
    private func open(_ id: String) {
        dismiss()
        guard !(inReader && id == paperID) else { return }
        Task { @MainActor in
            // after the cover or sheet has gone, so the library's stack pushes the reader
            try? await Task.sleep(for: .milliseconds(450))
            ReadPaper.post(id)
        }
    }
}
