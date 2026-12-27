// A summary of the whole paper, written by a language model and kept in the paper: "Summarise this
// paper…" in the reading view, with a line saying what the reader wants it for ("I'm presenting
// Figure 7"). Like an explanation (Explain.swift) it is an AnnotationKind.explanation and syncs like
// a highlight, but it quotes no passage: location "paper", the focus in `prefix`, the model in
// `color`. core/src/summary.rs builds what the model gets (the title, the abstract and as much of the
// reading view's text as fits, the focus's own paragraphs and the figure captions first).
//
// It is drawn at the top of the reading view, folded, inside a shadow root (luntaShowSummary), so the
// page's own text is untouched and every highlight keeps its place. The EPUB is never written into:
// reading views are made anew whenever a paper is converted again.

import Foundation
import LuntaCore

extension ReaderController {
    /// Summaries of this paper, newest first (the reading view shows the newest).
    @MainActor
    func paperSummaries() -> [Annotation] {
        (model?.annotations(paperID) ?? [])
            .filter { $0.isPaperSummary }
            .sorted { $0.created > $1.created }
    }

    /// Writes a summary of the paper and keeps it in the paper. `focus`: what the reader wants it
    /// for, or "".
    @MainActor
    func summarisePaper(focus: String, with engine: AskEngine) {
        Task { @MainActor in
            guard let model, !paperID.isEmpty else {
                summaryStatus = .failed("Lunta couldn't tell which paper this is. Close the paper and open it again.")
                return
            }
            // Claude or ChatGPT (Settings), once the reader has said this paper's text may go to them
            var provider = ExplainProvider.chosen
            // a paper kept away from AI goes to no cloud model; Lunta's model on the device may read it
            let kept = model.keptFromAI(paperID)
            if kept, provider != .lunta {
                summaryStatus = .failed(provider.keptFromAIRefusal("summarise it"))
                return
            }
            if provider != .lunta {
                var ok = ExplainConsent.answer(paperID)
                if ok == nil {
                    guard let reply = await askConsent(provider) else { return }   // cancelled
                    ExplainConsent.set(paperID, reply)
                    ok = reply
                }
                if ok != true { provider = .lunta }
            }
            if provider == .lunta, let why = engine.unavailableReason {
                summaryStatus = .failed(why)
                return
            }
            if provider != .lunta, provider.apiKey == nil {
                summaryStatus = .failed((provider.missingSetup ?? "Set up \(provider.name) in Settings › Explanations.") + " Then summarise with \(provider.name).")
                return
            }
            let who = provider == .lunta ? engine.modelLabel : provider.label
            summaryStatus = .working(who)
            let about = UserDefaults.standard.string(forKey: Self.explainAboutMeKey) ?? ""
            let answer: String?
            do {
                // the model on this device has about 4,000 tokens of context; a cloud model takes
                // most papers whole
                let budget: UInt32 = provider == .lunta ? onDeviceSummaryBudget() : 0
                let req = try model.lib.summaryPrompt(paper: paperID, focus: focus, aboutMe: about, maxChars: budget)
                if provider == .lunta {
                    answer = await engine.plainAnswer(req.prompt, instructions: req.instructions, onDeviceOnly: kept)?
                        .trimmingCharacters(in: .whitespacesAndNewlines)
                } else {
                    answer = try await CloudExplainer.answer(provider, req)
                }
            } catch {
                summaryStatus = .failed(error.readable)
                return
            }
            guard let answer, !answer.isEmpty else {
                summaryStatus = .failed("The model wrote no summary of this paper. Try again, or ask for a shorter focus.")
                return
            }
            keepSummary(answer, focus: focus, by: who)
        }
    }

    /// Saves the summary in the paper (undoable) and shows it.
    @MainActor
    @discardableResult
    func keepSummary(_ text: String, focus: String, by who: String) -> Annotation? {
        guard let model else { summaryStatus = .failed("Lunta couldn't save the summary."); return nil }
        let a = Annotation(id: "", paperId: paperID, kind: .explanation, color: who, location: "paper",
                           position: "", quote: "", prefix: focus.trimmingCharacters(in: .whitespacesAndNewlines),
                           suffix: "", note: text, created: 0, modified: 0)
        let saved: Annotation
        do { saved = try model.lib.saveAnnotation(a: a) } catch {
            summaryStatus = .failed("Lunta couldn't save the summary: \(error.readable)")
            return nil
        }
        model.reload()
        // (deleting with the undo manager: Redo puts it back)
        undo?.registerUndo(withTarget: model) { [undo] m in MainActor.assumeIsolated { m.deleteAnnotation(saved, undo: undo) } }
        undo?.setActionName("Summary")
        showAnnotations(model.annotations(paperID))
        NotificationCenter.default.post(name: .luntaPaperSummaryChanged, object: paperID)
        summaryStatus = .done(saved.id)
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(5))
            if self?.summaryStatus == .done(saved.id) { self?.summaryStatus = nil }
        }
        return saved
    }

    /// Takes a summary out of the paper (undoable).
    @MainActor
    func removeSummary(_ id: String) {
        guard let model, let a = model.annotations(paperID).first(where: { $0.id == id && $0.isPaperSummary }) else { return }
        model.deleteAnnotation(a, undo: undo)
        undo?.setActionName("Summary")
        showAnnotations(model.annotations(paperID))
        NotificationCenter.default.post(name: .luntaPaperSummaryChanged, object: paperID)
    }

    /// Draws the newest summary at the top of the reading view (folded), or takes it away.
    @MainActor
    func showPaperSummary(_ all: [Annotation]) {
        // a book read chapter by chapter shows one part at a time: the summary belongs on the first
        guard chapters == nil || part == 0 else {
            webView?.evaluateJavaScript("window.luntaShowSummary && luntaShowSummary('')")
            return
        }
        guard let a = all.filter({ $0.isPaperSummary }).max(by: { $0.created < $1.created }) else {
            webView?.evaluateJavaScript("window.luntaShowSummary && luntaShowSummary('')")
            return
        }
        let item: [String: Any] = [
            "id": a.id, "text": a.note, "who": a.color, "focus": a.prefix,
            "when": Self.summaryDate.string(from: a.writtenAt),
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: item),
              let json = String(data: data, encoding: .utf8) else { return }
        webView?.evaluateJavaScript("window.luntaShowSummary && luntaShowSummary(\(Self.jsString(json)))")
    }

    static let summaryDate: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .none
        return f
    }()
}

extension Annotation {
    /// `location` of a highlight made in the summary card rather than in the paper's own text: its
    /// `position` and quote are offsets into the summary, not into the reading view.
    static let summaryLocation = "summary"

    /// A highlight or note the reader made in the summary card.
    var isInSummary: Bool { location == Annotation.summaryLocation }

    /// When it was written. The store keeps the time in milliseconds.
    var writtenAt: Date { Date(timeIntervalSince1970: TimeInterval(created) / 1000) }

    /// A language model's summary of the whole paper (PaperSummary.swift): an explanation that
    /// quotes no passage. Not the reader's own words, so Export Comments leaves it out with the
    /// other explanations.
    var isPaperSummary: Bool {
        kind == .explanation && quote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
}

extension Notification.Name {
    /// A summary of the whole paper was written or taken away (object: the paper's id). The short
    /// summary card in the reader (Summary.swift) steps aside while there is one.
    static let luntaPaperSummaryChanged = Notification.Name("luntaPaperSummaryChanged")
}

/// Writing a summary: the same three states as an explanation.
typealias SummaryStatus = ExplainStatus

/// The Ask panel's two actions that work in the paper rather than answering in the panel:
/// "Explain the text I've selected" and "Summarize this paper" (Assistant.swift). Set when the
/// reader opens; both do nothing unless the reading view is the view shown.
@MainActor
func wireAskToPaper(_ ask: AskEngine, _ controller: ReaderController, inReadingView: Bool) {
    ask.explainInPaper = { [weak ask, weak controller] () -> Bool in
        guard inReadingView, let ask, let controller else { return false }
        controller.explainSelection(with: ask)
        return true
    }
    ask.summarizeInPaper = { [weak controller] () -> Bool in
        guard inReadingView, let controller else { return false }
        controller.askingSummary = true
        return true
    }
}
