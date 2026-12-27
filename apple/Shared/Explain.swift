// Explain: a passage the reader found unclear, explained by a language model and kept in the paper.
// "Explain" in the reading view's text selection menu (Highlights.swift) marks the passage, writes
// the explanation with the Assistant's model (Apple's, or the downloaded open model) from what the
// core gives it (core/src/explain.rs: the passage, the text around it, the title and abstract, and
// the reader's note on themselves), and saves it as an explanation (AnnotationKind.explanation),
// which syncs like a highlight. The reading view marks the passage (a faint tint and a small ✦ after
// it); tapping it opens the explanation in a sheet (ExplanationSheet), with Remove (undoable). The PDF
// doesn't show it. Export Comments includes it, marked as a language model's.

import Foundation
import LuntaCore

extension ReaderController {
    /// The reader's note on themselves (Settings), given to the model so explanations fit what they know.
    static let explainAboutMeKey = "explainAboutMe"

    /// Explains the selected passage and keeps the explanation in the paper.
    @MainActor
    func explainSelection(with engine: AskEngine) {
        Task { @MainActor in
            func log(_ s: String) { print("EXPLAIN " + s); fflush(stdout) }
            guard let model, !paperID.isEmpty else { log("no model or paper"); explainStatus = .failed("Lunta couldn't tell which paper this is. Close the paper and open it again."); return }
            guard let sel = await explainedSelection(log: log) else {
                explainStatus = .failed("Lunta couldn't find the selected passage in the paper's text. Try selecting a bit less, or one sentence.")
                return
            }
            log("selection \(sel.start) “\(sel.quote.prefix(60))”")
            // an equation's LaTeX, read while it's still selected
            let tex = ((try? await webView?.evaluateJavaScript("window.luntaEquationTeX ? luntaEquationTeX() : ''")) as? String) ?? ""
            if !tex.isEmpty { log("equation \(tex.prefix(80))") }
            // Claude or ChatGPT (Settings), once the reader has said this paper's text may go to them
            var provider = ExplainProvider.chosen
            // a paper kept away from AI goes to no cloud model; Lunta's model on the device may read it
            let kept = model.keptFromAI(paperID)
            if kept, provider != .lunta {
                explainStatus = .failed(provider.keptFromAIRefusal("explain it"))
                return
            }
            if provider != .lunta {
                var ok = ExplainConsent.answer(paperID)
                if ok == nil {
                    guard let reply = await askConsent(provider) else { return }   // cancelled (the selection is kept)
                    ExplainConsent.set(paperID, reply)
                    ok = reply
                }
                if ok != true { provider = .lunta }
            }
            if provider == .lunta, let why = engine.unavailableReason {
                log("unavailable: \(why)")
                explainStatus = .failed(why)
                return
            }
            if provider != .lunta, provider.apiKey == nil {
                explainStatus = .failed((provider.missingSetup ?? "Set up \(provider.name) in Settings › Explanations.") + " Then explain with \(provider.name).")
                return
            }
            let who = provider == .lunta ? engine.modelLabel : provider.label
            clearSelection()
            explainStatus = .working(who)
            // the passage marked as being explained (✦…), until the answer is in
            _ = try? await webView?.evaluateJavaScript("window.luntaExplaining && luntaExplaining(\(max(0, sel.start)), \(sel.quote.utf16.count), \(Self.jsString(who)))")
            let about = UserDefaults.standard.string(forKey: Self.explainAboutMeKey) ?? ""
            let answer: String?
            do {
                let req = try model.lib.explanationPrompt(paper: paperID, quote: sel.quote, start: UInt64(max(0, sel.start)), aboutMe: about, equation: tex)
                log("prompt \(req.prompt.count) chars, asking \(who)")
                if provider == .lunta {
                    answer = await engine.plainAnswer(req.prompt, instructions: req.instructions, onDeviceOnly: kept)?.trimmingCharacters(in: .whitespacesAndNewlines)
                } else {
                    answer = try await CloudExplainer.answer(provider, req)
                }
                log("answer \(answer?.count ?? -1) chars")
            } catch {
                log("failed: \(error)")
                showAnnotations(model.annotations(paperID))
                explainStatus = .failed(error.readable)
                return
            }
            guard let answer, !answer.isEmpty else {
                showAnnotations(model.annotations(paperID))   // (takes the ✦… away)
                explainStatus = .failed("The model gave no explanation of that passage. Try again, or select a shorter passage.")
                return
            }
            keepExplanation(answer, of: sel, by: who)
        }
    }

    /// Asks whether the paper's text may go to Claude or ChatGPT: true yes, false Lunta's own model
    /// instead, nil cancelled (the alert is ExplainingBanner's).
    @MainActor
    func askConsent(_ provider: ExplainProvider) async -> Bool? {
        answerConsent(nil)   // (one asked before and never answered)
        return await withCheckedContinuation { c in
            consentReply = { c.resume(returning: $0) }
            consentAsk = provider
        }
    }

    /// The alert's answer (once).
    @MainActor
    func answerConsent(_ ok: Bool?) {
        let reply = consentReply
        consentReply = nil
        consentAsk = nil
        reply?(ok)
    }

    /// Notes the selection when the text selection menu opens (Highlights.swift).
    func captureMenuSelection() {
        guard let webView else { return }
        webView.evaluateJavaScript("JSON.stringify([window.luntaSelection ? luntaSelection() : '', String(window.getSelection() || '')])") { [weak self] r, _ in
            guard let self, let s = r as? String, let d = s.data(using: .utf8),
                  let pair = try? JSONDecoder().decode([String].self, from: d), pair.count == 2 else { return }
            let sel = pair[0].data(using: .utf8).flatMap { try? JSONDecoder().decode(PageSelection.self, from: $0) }
            if sel != nil || !pair[1].trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                self.menuSelection = (sel, pair[1], Date())
            }
        }
    }

    /// The passage to explain: the page's selection; or the one noted when the menu opened; or,
    /// when the page can't place it, the selected text found in the paper's reading view by the core.
    @MainActor
    private func explainedSelection(log: (String) -> Void) async -> PageSelection? {
        let fresh = menuSelection.flatMap { Date().timeIntervalSince($0.at) < 120 ? $0 : nil }
        menuSelection = nil
        if let s = await pageSelection(), !s.quote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return s }
        let raw = (try? await webView?.evaluateJavaScript("JSON.stringify([window.luntaSelection ? luntaSelection() : 'none', String(window.getSelection() || '')])")) as? String
        log("page selection unplaced: \(raw?.prefix(200) ?? "nil"); at menu: \(fresh.map { "\($0.sel != nil) “\($0.text.prefix(40))”" } ?? "none")")
        if let s = fresh?.sel { return s }
        var text = (await selectedText()) ?? ""
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { text = fresh?.text ?? "" }
        let quote = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !quote.isEmpty, let model else { return nil }
        do {
            let a = try model.lib.anchorHighlight(paper: paperID, quote: quote, before: nil)
            log("anchored by the core at \(a.position)")
            guard a.location == "epub" else { return nil }
            return PageSelection(quote: a.quote, prefix: a.prefix, suffix: a.suffix, start: Int(a.position) ?? 0)
        } catch {
            log("core anchor failed: \(error)")
            return nil
        }
    }

    /// Saves an explanation of `sel` (written by `who`) and shows it open in the page.
    @MainActor @discardableResult
    func keepExplanation(_ text: String, of sel: PageSelection, by who: String) -> Annotation? {
        guard let model else { explainStatus = .failed("Lunta couldn't save the explanation."); return nil }
        let a = Annotation(id: "", paperId: paperID, kind: .explanation, color: who, location: "epub",
                           position: String(max(0, sel.start)), quote: sel.quote, prefix: sel.prefix, suffix: sel.suffix,
                           note: text, created: 0, modified: 0)
        let saved: Annotation
        do { saved = try model.lib.saveAnnotation(a: a) } catch {
            explainStatus = .failed("Lunta couldn't save the explanation: \(error.readable)")
            showAnnotations(model.annotations(paperID))
            return nil
        }
        model.reload()
        // (deleting with the undo manager: Redo puts it back)
        undo?.registerUndo(withTarget: model) { [undo] m in MainActor.assumeIsolated { m.deleteAnnotation(saved, undo: undo) } }
        undo?.setActionName("Explanation")
        showAnnotations(model.annotations(paperID))
        explainStatus = .done(saved.id)
        // (the note goes after a while, unless another explanation has started meanwhile)
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(5))
            if self?.explainStatus == .done(saved.id) { self?.explainStatus = nil }
        }
        return saved
    }

    /// Shows an explanation in its sheet.
    @MainActor
    func showExplanation(_ id: String) {
        print("EXPLAIN show \(id)")
        guard let a = model?.annotations(paperID).first(where: { $0.id == id && $0.isExplanation }) else { return }
        shownExplanation = a
    }

    /// An explanation's Remove (its sheet).
    @MainActor
    func removeExplanation(_ id: String) {
        guard let model, let a = model.annotations(paperID).first(where: { $0.id == id && $0.isExplanation }) else { return }
        model.deleteAnnotation(a, undo: undo)
        undo?.setActionName("Explanation")
        showAnnotations(model.annotations(paperID))
    }

    /// `s` as a JavaScript string literal.
    static func jsString(_ s: String) -> String {
        guard let d = try? JSONSerialization.data(withJSONObject: [s]), let j = String(data: d, encoding: .utf8) else { return "''" }
        return String(j.dropFirst().dropLast())
    }
}

#if DEBUG
extension ReaderController {
    /// Simulator check without a model: -explainTest selects a passage of the UI-test fixture's
    /// paper, marks it as being explained, then keeps a written explanation of it, and prints
    /// "EXPLAIN …" lines: the passage is marked with its ✦, and the explanation isn't page text.
    @MainActor
    func explainTest() {
        guard ProcessInfo.processInfo.arguments.contains("-explainTest") else { return }
        Task { @MainActor in
            func log(_ s: String) { print("EXPLAIN " + s); fflush(stdout) }
            try? await Task.sleep(for: .seconds(10))
            let select = #"""
            (function(){
              var key = 'switched on their layer';
              var w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT), n;
              while ((n = w.nextNode())) { var i = n.nodeValue.indexOf(key); if (i >= 0) {
                var g = document.createRange(); g.setStart(n, i); g.setEnd(n, i + key.length + 25);
                var s = window.getSelection(); s.removeAllRanges(); s.addRange(g);
                n.parentElement.scrollIntoView({ block: 'center', behavior: 'instant' }); return g.toString(); } }
              return '';
            })()
            """#
            let picked = (try? await webView?.evaluateJavaScript(select) as? String) ?? ""
            log("selected “\(picked)”")
            guard let sel = await pageSelection(), !sel.quote.isEmpty else { log("FAIL no selection"); return }
            clearSelection()
            let pending = (try? await webView?.evaluateJavaScript("luntaExplaining(\(sel.start), \(sel.quote.utf16.count), 'Test model')") as? Bool) ?? false
            log("pending mark \(pending)")
            try? await Task.sleep(for: .seconds(2))
            let text = "Upper-layer neurons are the excitatory cells of cortical layers 2 to 4. **Switching on** a programme means starting to express the genes typical of that layer.\n\nThe paper finds this happens within a day of the neuron arriving in its layer."
            guard let saved = keepExplanation(text, of: sel, by: "Test model") else { log("FAIL not saved"); return }
            try? await Task.sleep(for: .seconds(1))
            let check = """
            (function(){
              var ms = document.querySelectorAll('mark.m-ex[data-ann="\(saved.id)"]');
              var tag = ms.length && ms[ms.length - 1].classList.contains('m-ex-end');
              var inText = document.body.textContent.indexOf('excitatory cells of cortical') >= 0;
              return 'mark=' + ms.length + ' tag=' + tag + ' pageText=' + inText + ' pending=' + !!document.querySelector('mark[data-ann="__explaining"]');
            })()
            """
            log((try? await webView?.evaluateJavaScript(check) as? String) ?? "check failed")
            log(model?.annotations(paperID).first(where: { $0.id == saved.id })?.kind == .explanation ? "saved as explanation" : "FAIL kind")
        }
    }
}
#endif

/// What the reader's Explain is doing, for its banner.
enum ExplainStatus: Equatable {
    /// writing, with this model
    case working(String)
    /// added (the explanation's id)
    case done(String)
    /// not written, and why
    case failed(String)
}

#if canImport(SwiftUI)
import SwiftUI
import WebKit
#if os(iOS)
import UIKit
#endif

/// Over the reader: "Explaining with <model>…" while an explanation is written (it takes a few
/// seconds, and the passage may be out of view), then "Explanation added", with Show.
struct ExplainingBanner: View {
    @ObservedObject var controller: ReaderController
    /// The Ask panel's engine, which writes a summary of the whole paper (PaperSummary.swift).
    var ask: AskEngine?

    var body: some View {
        // (a view that is always there, so the sheet below can be shown with no note showing)
        ZStack {
            Color.clear.frame(width: 1, height: 1).allowsHitTesting(false)
                .sheet(item: $controller.shownAuthor) { q in
                    if let model = controller.model {
                        AuthorSheet(query: q, paperID: controller.paperID).environmentObject(model)
                    }
                }
            switch controller.explainStatus {
            case .working(let who):
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Explaining with \(who)…")
                }
                .modifier(Pill())
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("explain-working")
            case .done(let id):
                HStack(spacing: 10) {
                    Label("Explanation added", systemImage: "sparkles")
                    Button("Show") {
                        controller.showExplanation(id)
                        controller.explainStatus = nil
                    }
                    .buttonStyle(.borderless).fontWeight(.semibold)
                }
                .modifier(Pill())
                .accessibilityIdentifier("explain-done")
            case .failed(let why):
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                    Text(why).fixedSize(horizontal: false, vertical: true)
                    Button { controller.explainStatus = nil } label: { Image(systemName: "xmark") }
                        .buttonStyle(.borderless).accessibilityLabel("Close")
                }
                .frame(maxWidth: 460)
                .modifier(Pill())
                .padding(.horizontal, 16)
                .accessibilityIdentifier("explain-failed")
            case nil:
                EmptyView()
            }
            switch controller.summaryStatus {
            case .working(let who):
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Summarising with \(who)…")
                }
                .modifier(Pill())
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("summary-working")
            case .done(let id):
                HStack(spacing: 10) {
                    Label("Summary added", systemImage: "text.alignleft")
                    Button("Show") {
                        controller.shownSummary = controller.paperSummaries().first { $0.id == id }
                        controller.summaryStatus = nil
                    }
                    .buttonStyle(.borderless).fontWeight(.semibold)
                }
                .modifier(Pill())
                .accessibilityIdentifier("summary-done")
            case .failed(let why):
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                    Text(why).fixedSize(horizontal: false, vertical: true)
                    Button { controller.summaryStatus = nil } label: { Image(systemName: "xmark") }
                        .buttonStyle(.borderless).accessibilityLabel("Close")
                }
                .frame(maxWidth: 460)
                .modifier(Pill())
                .padding(.horizontal, 16)
                .accessibilityIdentifier("summary-failed")
            case nil:
                EmptyView()
            }
        }
        .padding(.top, 10)
        .motionTransition(.move(edge: .top).combined(with: .opacity))
        .animation(.easeOut(duration: 0.2), value: controller.explainStatus)
        .alert(controller.consentAsk.map { "Explain with \($0.name)?" } ?? "",
               isPresented: Binding(get: { controller.consentAsk != nil }, set: { if !$0, controller.consentAsk != nil { controller.answerConsent(nil) } }),
               presenting: controller.consentAsk) { p in
            Button("Send to \(p.company)") { controller.answerConsent(true) }
            Button("Use Lunta's Model") { controller.answerConsent(false) }
            Button("Cancel", role: .cancel) { controller.answerConsent(nil) }
        } message: { p in
            Text("The passage, the text around it, and the paper's title and abstract are sent to \(p.company). Lunta remembers your answer for this paper. For a manuscript under confidential review, use Lunta's model, which runs on this device.")
        }
        .sheet(isPresented: $controller.askingSummary) {
            if let ask {
                SummaryAskSheet(controller: controller, engine: ask)
            }
        }
        .sheet(item: $controller.shownSummary) { a in
            PaperSummarySheet(annotation: a) {
                controller.shownSummary = nil
                controller.removeSummary(a.id)
            }
        }
        .sheet(item: $controller.shownExplanation) { a in
            ExplanationSheet(annotation: a) {
                controller.shownExplanation = nil
                controller.removeExplanation(a.id)
            }
        }
        .onChange(of: controller.explainStatus) { _, s in
            #if os(iOS)
            if case .done = s { UINotificationFeedbackGenerator().notificationOccurred(.success) }
            if case .failed = s { UINotificationFeedbackGenerator().notificationOccurred(.error) }
            #endif
            // a failure's note stays a while, then goes
            if case .failed(let why) = s {
                Task { @MainActor in
                    try? await Task.sleep(for: .seconds(10))
                    if controller.explainStatus == .failed(why) { controller.explainStatus = nil }
                }
            }
        }
    }

    private struct Pill: ViewModifier {
        func body(content: Content) -> some View {
            content.font(.callout).padding(.horizontal, 14).padding(.vertical, 8)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                .shadow(color: .black.opacity(0.15), radius: 6, y: 2)
        }
    }
}

/// Settings: the reader's note on themselves, which Explain gives the model.
struct ExplainAboutMeSetting: View {
    @AppStorage(ReaderController.explainAboutMeKey) private var aboutMe = ""
    static let explanation = "Explain (select text in the reading view) writes an explanation of the passage into the paper. Say who you are, and explanations skip what you know and spell out what you don't. For example: “Neuroscientist, little statistics” or “Clinician, new to genomics”."

    var body: some View {
        TextField("About me", text: $aboutMe, prompt: Text("e.g. Neuroscientist, little statistics"), axis: .vertical)
            .lineLimit(1...3)
    }
}
/// An explanation: the passage, what the model wrote, and Remove.
struct ExplanationSheet: View {
    let annotation: Annotation
    var remove: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("“\(annotation.quote.trimmingCharacters(in: .whitespacesAndNewlines))”")
                        .font(.callout).foregroundStyle(.secondary).lineLimit(6)
                        .padding(.leading, 10)
                        .overlay(alignment: .leading) { RoundedRectangle(cornerRadius: 1.5).fill(Color.purple.opacity(0.7)).frame(width: 3) }
                    ForEach(Array(paragraphs.enumerated()), id: \.offset) { _, p in
                        Text(p).fixedSize(horizontal: false, vertical: true)
                    }
                    Label("Written by \(annotation.color.isEmpty ? "a language model" : annotation.color): check it against the paper.", systemImage: "sparkles")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                .textSelection(.enabled)
                .padding()
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .navigationTitle("Explanation")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .destructiveAction) { Button("Remove", role: .destructive) { remove() } }
            }
        }
        #if os(iOS)
        .presentationDetents([.medium, .large])
        #else
        .frame(minWidth: 420, minHeight: 320)
        #endif
        .accessibilityIdentifier("explanation-sheet")
    }

    /// The text's paragraphs, with the model's **bold** kept.
    private var paragraphs: [AttributedString] {
        annotation.note.components(separatedBy: "\n\n").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
            .map { (try? AttributedString(markdown: $0, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString($0) }
    }
}
#endif
