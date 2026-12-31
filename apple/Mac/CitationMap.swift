// Citation Map… on the Mac (issue #3): the sheet, with the details of the paper selected in a
// panel at the side. The map's state, drawing, list and details are Shared/CitationMapViews.swift (with
// the iPhone and iPad); here are opening it from a menu and the scroll wheel over the map.

import SwiftUI
import AppKit
import LuntaCore

// MARK: - Opening it from a menu

struct CitationMapRequest: Identifiable {
    let paperID: String
    var id: String { paperID }
}

@MainActor
final class CitationMapUI: ObservableObject {
    static let shared = CitationMapUI()
    @Published var request: CitationMapRequest?

    func open(_ paperID: String) { request = CitationMapRequest(paperID: paperID) }
}

/// The Citation Map sheet on the library window (opened from a paper's menu).
struct CitationMapPresenter: ViewModifier {
    @EnvironmentObject var model: LibraryModel
    @ObservedObject private var ui = CitationMapUI.shared

    func body(content: Content) -> some View {
        content.sheet(item: $ui.request) { r in CitationMapSheet(paperID: r.paperID).environmentObject(model) }
    }
}

extension View {
    func citationMapSheet() -> some View { modifier(CitationMapPresenter()) }
}

// MARK: - The sheet

struct CitationMapSheet: View {
    let paperID: String
    @EnvironmentObject var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openWindow) private var openWindow
    @StateObject private var state: CitationMapState

    init(paperID: String) {
        self.paperID = paperID
        _state = StateObject(wrappedValue: CitationMapState(paperID: paperID))
    }

    var body: some View {
        NavigationStack {
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    CitationMapContent(state: state, open: open)
                    CitationMapFooter(state: state)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                Divider()
                CitationMapDetails(state: state, open: open)
                    .frame(width: 300)
            }
            .navigationTitle("Citation Map")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
                }
                ToolbarItem(placement: .principal) {
                    Picker("View", selection: $state.mode) {
                        ForEach(CitationMapMode.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .accessibilityIdentifier("citationMap.mode")
                }
                ToolbarItem(placement: .automatic) {
                    Toggle("Show Similar Papers", isOn: $state.showSimilar)
                        .toggleStyle(.checkbox)
                        .help("Papers OpenAlex lists as similar: they are not citations")
                        .accessibilityIdentifier("citationMap.similar")
                }
                ToolbarItem(placement: .automatic) {
                    Button { Task { await state.lookUp(refresh: true) } } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                        .disabled(state.looking || state.exploring != nil)
                        .help("Ask OpenAlex again (the map starts again from this paper)")
                }
            }
        }
        .frame(minWidth: 960, idealWidth: 1120, minHeight: 640, idealHeight: 780)
        .accessibilityIdentifier("citation-map-sheet")
        .task { state.library = model; await state.lookUp(refresh: false) }
        .task(id: "\(state.revision)-\(state.showSimilar)-\(state.mode.rawValue)") { await state.relayout() }
    }

    private func open(_ id: String) { openWindow(value: id) }
}

// MARK: - Scroll wheel and trackpad scrolling over the map

/// Scroll events over this view, to pan and zoom the map (SwiftUI has no scroll-wheel gesture on
/// macOS 15). A local event monitor sees them before the window does; events elsewhere pass on.
struct ScrollWheelCatcher: NSViewRepresentable {
    let onScroll: (NSEvent, CGPoint) -> Void

    final class Catcher: NSView {
        var onScroll: ((NSEvent, CGPoint) -> Void)?
        private var monitor: Any?
        override var isFlipped: Bool { true }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor); self.monitor = nil }
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] e in
                guard let self, let w = self.window, e.window === w else { return e }
                let p = self.convert(e.locationInWindow, from: nil)
                guard self.bounds.contains(p) else { return e }
                self.onScroll?(e, p)
                return nil
            }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }   // clicks go to the map

        deinit { if let monitor { NSEvent.removeMonitor(monitor) } }
    }

    func makeNSView(context: Context) -> Catcher {
        let v = Catcher()
        v.onScroll = onScroll
        return v
    }

    func updateNSView(_ v: Catcher, context: Context) { v.onScroll = onScroll }
}
