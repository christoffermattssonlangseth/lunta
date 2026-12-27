import Foundation
import AVFoundation
import SwiftUI
import MediaPlayer

/// One spoken unit: a heading, paragraph, list item or caption from the reading view.
struct NarrationItem: Decodable, Equatable {
    let id: String
    let text: String
    let kind: String   // "heading" | "text" | "caption"
}

/// Timing map written next to a rendered neural narration (narration.json).
struct NarrationTimings: Decodable {
    struct Segment: Decodable { let id: String; let kind: String; let start: Double; let end: Double }
    let voice: String
    let segments: [Segment]
}

/// Reads a paper aloud: either a pre-rendered neural narration (Kokoro, made on the Mac) or,
/// as a fallback, the system's on-device voices, paragraph by paragraph.
@MainActor
final class Narrator: NSObject, ObservableObject {
    @Published private(set) var items: [NarrationItem] = []
    @Published private(set) var index = 0
    @Published private(set) var playing = false
    @Published var speed: Double = UserDefaults.standard.object(forKey: "narrationSpeed") as? Double ?? 1.0 {
        didSet {
            UserDefaults.standard.set(speed, forKey: "narrationSpeed")
            if neural || live { player?.rate = Float(speed) } else { restartCurrent() }
        }
    }
    /// True when playing a rendered neural narration rather than the system voice.
    @Published private(set) var neural = false
    private var player: AVAudioPlayer?
    /// Live natural voice: each paragraph is synthesized on demand (Kokoro on the Mac) just before it plays.
    typealias ClipProvider = (_ item: NarrationItem) async -> URL?
    @Published private(set) var live = false
    /// Waiting for the natural voice to finish the next paragraph.
    @Published private(set) var waiting = false
    /// A line under the player, e.g. while the natural voice downloads.
    @Published var note: String?
    private var clips: ClipProvider?
    private var clipTask: Task<Void, Never>?
    private var clipToken = 0
    private var times: [(start: Double, end: Double)] = []
    private var tick: Timer?
    /// The system voice, remembered per language ("narrationVoice" for English, "narrationVoice.sv" for Swedish…).
    @Published var voiceID: String = UserDefaults.standard.string(forKey: "narrationVoice") ?? Narrator.bestVoice()?.identifier ?? "" {
        didSet {
            UserDefaults.standard.set(voiceID, forKey: Self.voiceKey(language))
            if !switchingLanguage { restartCurrent() }
        }
    }
    /// The language the paper is read in (two letters, from the reading view's `<html lang>`). Not
    /// English: the system voice for it, never the (English) natural voice.
    @Published private(set) var language = "en"
    /// A line under the player when this device has no voice for the paper's language (it is read in English).
    @Published private(set) var languageNote: String?
    private var switchingLanguage = false

    /// Called with the element id of the paragraph being read (to highlight and scroll to it).
    var onHighlight: ((String) -> Void)?
    /// The last paragraph has been read (a book read chapter by chapter: the reader loads the
    /// next chapter's paragraphs and goes on).
    var onEnd: (() -> Void)?
    var title = ""
    /// The paper being read (the Now Playing bar opens it).
    var paperID = ""

    private let synth = AVSpeechSynthesizer()
    private var current: AVSpeechUtterance?
    /// The system voice: how far it has said the current paragraph (the utterance's text up to
    /// the end of the word being said), for Highlight Sentence.
    private var saidUpTo = 0
    /// A line under the player for a moment after Highlight Sentence ("Highlighted: …").
    @Published private(set) var highlighted: String?
    private var highlightedClear: Task<Void, Never>?

    /// The narrator that is playing or paused (for menus, media keys and the Now Playing bar). Held by
    /// NowPlaying until stopped, so it keeps reading after its reader closes.
    static var active: Narrator? {
        get { NowPlaying.shared.narrator }
        set { NowPlaying.shared.narrator = newValue }
    }

    override init() {
        super.init()
        synth.delegate = self
    }

    // MARK: Voices

    /// English voices, best quality first (Premium > Enhanced > default).
    static var voices: [AVSpeechSynthesisVoice] { voices(for: "en") }

    /// A language's voices (`lang`: two letters), best quality first (Premium > Enhanced > default),
    /// the language's home region first among equals (en-US, sv-SE…).
    static func voices(for lang: String) -> [AVSpeechSynthesisVoice] {
        let home = homeRegion(lang)
        return AVSpeechSynthesisVoice.speechVoices()
            .filter { speaks($0, lang) }
            .sorted { ($0.quality.rawValue, $0.language == home ? 1 : 0) > ($1.quality.rawValue, $1.language == home ? 1 : 0) }
    }

    static func bestVoice(for lang: String = "en") -> AVSpeechSynthesisVoice? { voices(for: lang).first }

    /// The voice speaks `lang` (two letters; Norwegian Bokmål voices may say "no").
    static func speaks(_ v: AVSpeechSynthesisVoice, _ lang: String) -> Bool {
        let prefixes = lang == "nb" ? ["nb", "no"] : [lang]
        return prefixes.contains { v.language == $0 || v.language.hasPrefix($0 + "-") }
    }

    private static func homeRegion(_ lang: String) -> String {
        switch lang {
        case "en": return "en-US"
        case "sv": return "sv-SE"
        case "da": return "da-DK"
        case "nb": return "nb-NO"
        default: return "\(lang)-\(lang.uppercased())"
        }
    }

    private static func voiceKey(_ lang: String) -> String { lang == "en" ? "narrationVoice" : "narrationVoice.\(lang)" }

    /// The language a reading view's `<html lang>` names, as two letters ("sv-SE" → "sv"); English when unknown.
    static func languageCode(_ tag: String?) -> String {
        let code = (tag ?? "").lowercased().split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? ""
        return code.count >= 2 && code.count <= 3 && code.allSatisfy({ $0.isLetter }) ? code : "en"
    }

    /// Reads the next paper in its language (`tag`: the reading view's `<html lang>`), before
    /// `load…`. English or unknown reads as always. Another language reads with that language's
    /// own voice, remembered apart from the English one; if the device has none, the paper is read
    /// in English as before, with a line under the player saying how to add one.
    func setLanguage(_ tag: String?) {
        let wanted = Self.languageCode(tag)
        var lang = wanted
        languageNote = nil
        if wanted != "en" && Self.voices(for: wanted).isEmpty {
            lang = "en"
            let name = Locale(identifier: "en_US").localizedString(forLanguageCode: wanted) ?? wanted
            #if os(macOS)
            languageNote = "No \(name) voice on this Mac: add one in System Settings › Accessibility › Spoken Content › System Voice › Manage Voices…"
            #else
            languageNote = "No \(name) voice on this device: add one in Settings › Accessibility › Spoken Content › Voices."
            #endif
        }
        guard lang != language else { return }
        switchingLanguage = true
        language = lang
        let saved = UserDefaults.standard.string(forKey: Self.voiceKey(lang))
        voiceID = saved.flatMap { AVSpeechSynthesisVoice(identifier: $0) }.flatMap { Self.speaks($0, lang) ? $0.identifier : nil }
            ?? Self.bestVoice(for: lang)?.identifier ?? ""
        switchingLanguage = false
    }

    static func label(_ v: AVSpeechSynthesisVoice) -> String {
        let q: String
        switch v.quality {
        case .premium: q = " (Premium)"
        case .enhanced: q = " (Enhanced)"
        default: q = ""
        }
        return "\(v.name)\(q) · \(v.language)"
    }

    var hasGoodVoice: Bool { Self.voices(for: language).contains { $0.quality != .default } }

    // MARK: Control

    func load(_ items: [NarrationItem], title: String) {
        stop()
        neural = false
        live = false
        clips = nil
        player = nil
        self.items = items
        self.title = title
        index = 0
    }

    /// Loads a rendered narration. `pageItems` (from the reading view) supply the text of headings.
    func loadAudio(_ audio: URL, timings: NarrationTimings, pageItems: [NarrationItem], title: String) -> Bool {
        stop()
        guard let p = try? AVAudioPlayer(contentsOf: audio), !timings.segments.isEmpty else { return false }
        p.enableRate = true
        p.delegate = self
        p.prepareToPlay()
        let text = Dictionary(pageItems.map { ($0.id, $0.text) }, uniquingKeysWith: { a, _ in a })
        items = timings.segments.map { NarrationItem(id: $0.id, text: text[$0.id] ?? "", kind: $0.kind) }
        times = timings.segments.map { ($0.start, $0.end) }
        player = p
        neural = true
        live = false
        clips = nil
        self.title = title
        index = 0
        return true
    }

    /// Natural voice without waiting for a full render: paragraphs are made as they're needed.
    func loadLive(_ items: [NarrationItem], title: String, clips: @escaping ClipProvider) {
        stop()
        neural = false
        player = nil
        live = true
        self.clips = clips
        self.items = items
        self.title = title
        index = 0
    }

    func play(from i: Int? = nil) {
        guard !items.isEmpty else { return }
        if let i { index = max(0, min(i, items.count - 1)) }
        playing = true
        if Narrator.active !== self { Narrator.active?.pause(); Narrator.active = self; setUpRemoteCommands() }
        activateAudio()
        if live { playClip(); return }
        if neural, let player {
            player.currentTime = times[index].start
            player.rate = Float(speed)
            player.play()
            startTick()
            onHighlight?(items[index].id)
            updateNowPlaying()
            return
        }
        speakCurrent()
    }

    func play(fromID id: String) {
        if let i = items.firstIndex(where: { $0.id == id }) { play(from: i) }
    }

    func toggle() {
        if playing {
            pause()
        } else if live, let player, !waiting, player.currentTime > 0 {
            playing = true
            activateAudio()
            player.play()
            updateNowPlaying()
        } else if live {
            play()
        } else if neural, let player {
            playing = true
            activateAudio()
            player.play()
            startTick()
            updateNowPlaying()
        } else if synth.isPaused {
            playing = true
            synth.continueSpeaking()
            updateNowPlaying()
        } else {
            play()
        }
    }

    func pause() {
        playing = false
        if live { player?.pause(); clipTask?.cancel(); waiting = false }
        else if neural { player?.pause(); stopTick() } else { synth.pauseSpeaking(at: .word) }
        updateNowPlaying()
    }

    func stop() {
        playing = false
        current = nil
        synth.stopSpeaking(at: .immediate)
        player?.stop()
        clipTask?.cancel()
        waiting = false
        stopTick()
        if Narrator.active === self {
            Narrator.active = nil
            MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        }
    }

    func next() { if index + 1 < items.count { play(from: index + 1) } }
    func previous() { play(from: max(0, index - 1)) }

    /// Jumps to the next heading (next section).
    func nextSection() {
        if let i = items[(index + 1)...].firstIndex(where: { $0.kind == "heading" }) { play(from: i) }
    }

    var currentSection: String {
        guard !items.isEmpty else { return "" }
        return items[...min(index, items.count - 1)].last { $0.kind == "heading" }?.text ?? ""
    }

    var progress: Double {
        if neural, let p = player, p.duration > 0 { return p.currentTime / p.duration }
        return items.isEmpty ? 0 : Double(index) / Double(items.count)
    }

    // MARK: Neural playback

    private func startTick() {
        stopTick()
        tick = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.syncToPlayer() }
        }
    }

    private func stopTick() {
        tick?.invalidate()
        tick = nil
    }

    /// Follows the audio: highlights the paragraph that is playing.
    private func syncToPlayer() {
        guard let p = player else { return }
        let t = p.currentTime
        var lo = 0, hi = times.count - 1
        while lo < hi {
            let mid = (lo + hi + 1) / 2
            if times[mid].start <= t + 0.05 { lo = mid } else { hi = mid - 1 }
        }
        if lo != index {
            index = lo
            onHighlight?(items[lo].id)
            updateNowPlaying()
        }
        objectWillChange.send()   // progress bar
    }

    // MARK: Live natural voice

    private func playClip() {
        guard index < items.count else { reachedEnd(); return }
        clipToken += 1
        let token = clipToken
        player?.stop()
        let i = index
        onHighlight?(items[i].id)
        updateNowPlaying()
        clipTask?.cancel()
        waiting = true
        clipTask = Task { [weak self] in
            guard let self, let clips = self.clips else { return }
            let url = await clips(self.items[i])
            guard token == self.clipToken, self.playing else { return }
            self.waiting = false
            // have the next paragraphs ready by the time this one ends
            for j in (i + 1)..<min(i + 3, self.items.count) {
                let item = self.items[j]
                Task { _ = await clips(item) }
            }
            guard let url, let p = try? AVAudioPlayer(contentsOf: url) else {
                if i + 1 < self.items.count { self.index = i + 1; self.playClip() } else { self.reachedEnd() }
                return
            }
            p.enableRate = true
            p.rate = Float(self.speed)
            p.delegate = self
            self.player = p
            p.play()
            self.updateNowPlaying()
        }
    }

    fileprivate func clipFinished(_ p: AVAudioPlayer) {
        guard live, p === player, playing else { return }
        if index + 1 < items.count {
            index += 1
            playClip()
        } else {
            reachedEnd()
        }
    }

    private func reachedEnd() {
        playing = false
        updateNowPlaying()
        if let onEnd { onEnd() } else { NowPlaying.shared.paperEnded(self) }
    }

    fileprivate func audioFinished() {
        playing = false
        stopTick()
        updateNowPlaying()
        NowPlaying.shared.paperEnded(self)
    }

    // MARK: Speaking

    private func restartCurrent() {
        guard playing else { return }
        speakCurrent()
    }

    private func speakCurrent() {
        guard index < items.count else { playing = false; return }
        let item = items[index]
        let u = AVSpeechUtterance(string: Self.spoken(item, language: language))
        // (a voice of the paper's language only: the English one saved for English papers isn't used for it)
        u.voice = AVSpeechSynthesisVoice(identifier: voiceID).flatMap { Self.speaks($0, language) ? $0 : nil } ?? Self.bestVoice(for: language)
        // AVSpeechUtterance rates are not linear; this maps 0.8×–2× onto a comfortable range
        let base = Double(AVSpeechUtteranceDefaultSpeechRate)
        u.rate = Float(min(Double(AVSpeechUtteranceMaximumSpeechRate), max(Double(AVSpeechUtteranceMinimumSpeechRate), base + (speed - 1) * 0.22)))
        u.preUtteranceDelay = item.kind == "heading" ? 0.45 : 0.05
        u.postUtteranceDelay = item.kind == "heading" ? 0.35 : 0.12
        current = u
        saidUpTo = 0
        synth.stopSpeaking(at: .immediate)
        synth.speak(u)
        onHighlight?(item.id)
        updateNowPlaying()
    }

    fileprivate func willSpeak(_ range: NSRange, of u: AVSpeechUtterance) {
        guard u === current else { return }
        saidUpTo = range.location + range.length
    }

    fileprivate func finished(_ u: AVSpeechUtterance) {
        guard u === current, playing else { return }
        if index + 1 < items.count {
            index += 1
            speakCurrent()
        } else {
            reachedEnd()
        }
    }

    /// Makes text read well aloud: drops citation markers, URLs and DOIs, expands abbreviations.
    /// `language`: the paper's (two letters). Not English: no English words are put in (its own
    /// voice would read them with its accent), and Swedish gets its own (as core/src/tts/text.rs `spoken_in`).
    static func spoken(_ item: NarrationItem, language: String = "en") -> String {
        if language != "en" { return spokenIn(item, language: language) }
        var t = item.text
        let rules: [(String, String)] = [
            (#"\[\s*\d+(\s*[-–,]\s*\d+)*\s*\]"#, ""),                    // [12], [1–3], [4, 7]
            (#"https?://\S+"#, ""),
            (#"\bdoi:\s*\S+"#, ""),
            (#"\[equation\]"#, "equation"),
            (#"\bFigs?\.\s*"#, "Figure "),
            (#"\bEqs?\.\s*"#, "Equation "),
            (#"\bRefs?\.\s*"#, "reference "),
            (#"\be\.g\.,?"#, "for example"),
            (#"\bi\.e\.,?"#, "that is"),
            (#"\bet al\."#, "et al"),
            (#"\bvs\.?\b"#, "versus"),
            (#"\bapprox\.?"#, "approximately"),
            (#"\bresp\."#, "respectively"),
            (#"±"#, " plus or minus "),
            (#"×"#, " times "),
            (#"≤"#, " less than or equal to "),
            (#"≥"#, " greater than or equal to "),
            (#"<"#, " less than "),
            (#">"#, " greater than "),
            (#"~\s*(?=\d)"#, "about "),
            (#"(\d)\s*μm\b"#, "$1 micrometers"),
            (#"(\d)\s*nm\b"#, "$1 nanometers"),
            (#"(\d)\s*mm\b"#, "$1 millimeters"),
            (#"(\d)\s*%"#, "$1 percent"),
            (#"\bP\s*[<=]\s*"#, "P "),
            (#"\(\s*\)"#, ""),
            (#"\s{2,}"#, " "),
        ]
        for (p, r) in rules {
            t = t.replacingOccurrences(of: p, with: r, options: .regularExpression)
        }
        if item.kind == "caption" { t = "Figure caption. " + t }
        return t.trimmingCharacters(in: .whitespaces)
    }

    private static func spokenIn(_ item: NarrationItem, language: String) -> String {
        var t = item.text
        var rules: [(String, String)] = [
            (#"\[\s*S?\d+[a-z]?(\s*[-–,]\s*S?\d+[a-z]?)*\s*\]"#, ""),   // [12], [1–3], [S2, 12a]
            (#"https?://\S+"#, ""),
            (#"\bdoi:\s*\S+"#, ""),
            (#"\[equation\]"#, ""),
            (#"\(\s*\)"#, ""),
        ]
        if language == "sv" {
            rules += [
                (#"\bt\.\s?ex\."#, "till exempel"),
                (#"\bbl\.\s?a\."#, "bland annat"),
                (#"\bs\.\s?k\."#, "så kallad"),
                (#"\bd\.?v\.?s\."#, "det vill säga"),
                (#"\bo\.?s\.?v\."#, "och så vidare"),
                (#"\bm\.\s?fl\."#, "med flera"),
                (#"\bjfr\.?"#, "jämför"),
                (#"\bca\.?\s*(?=\d)"#, "cirka "),
                (#"\bFigs?\.\s*"#, "Figur "),
                (#"\bTab\.\s*"#, "Tabell "),
                (#"\bet al\."#, "et al"),
                (#"±"#, " plus minus "),
                (#"×"#, " gånger "),
                (#"≤"#, " mindre än eller lika med "),
                (#"≥"#, " större än eller lika med "),
                (#"<"#, " mindre än "),
                (#">"#, " större än "),
                (#"~\s*(?=\d)"#, "ungefär "),
                (#"(\d)\s*%"#, "$1 procent"),
                (#"(\d)\s*–\s*(\d)"#, "$1 till $2"),
            ]
        }
        rules.append((#"\s{2,}"#, " "))
        for (p, r) in rules {
            t = t.replacingOccurrences(of: p, with: r, options: .regularExpression)
        }
        if item.kind == "caption" && language == "sv" { t = "Figurtext. " + t }
        return t.trimmingCharacters(in: .whitespaces)
    }

    // MARK: Highlight Sentence

    /// Where the voice is in the paragraph being read: the paragraph's text, what has been said of
    /// it (the system voice; "" for the natural voice) and how far through it the voice is (0–1).
    var heardPosition: (paragraph: String, heard: String, fraction: Double)? {
        guard items.indices.contains(index) else { return nil }
        let text = items[index].text
        if neural, let p = player, times.indices.contains(index) {
            let (s, e) = times[index]
            return (text, "", e > s ? (p.currentTime - s) / (e - s) : 0)
        }
        if live {
            guard !waiting, let p = player, p.duration > 0 else { return (text, "", 0) }
            return (text, "", p.currentTime / p.duration)
        }
        guard let u = current else { return (text, "", 0) }
        let said = (u.speechString as NSString).substring(to: min(saidUpTo, (u.speechString as NSString).length))
        return (text, said, u.speechString.isEmpty ? 0 : Double(said.count) / Double(u.speechString.count))
    }

    /// Highlights the sentence being read (or the one just finished, a word or two into the
    /// next), in the paper itself: the player's button, the lock screen, headphones.
    func highlightSentence() {
        guard let pos = heardPosition, !paperID.isEmpty else { return }
        Task {
            let quote = await NowPlaying.shared.highlightHeard(paperID, pos.paragraph, pos.heard, pos.fraction)
            showHighlighted(quote)
        }
    }

    private func showHighlighted(_ quote: String?) {
        highlightedClear?.cancel()
        highlighted = quote.map { "Highlighted: “\($0)”" } ?? "Couldn't highlight that sentence."
        updateNowPlaying()
        highlightedClear = Task { [weak self] in
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled else { return }
            self?.highlighted = nil
            self?.updateNowPlaying()
        }
    }

    // MARK: Audio session, lock screen

    private func activateAudio() {
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .spokenAudio)
        try? AVAudioSession.sharedInstance().setActive(true)
        #endif
    }

    private func updateNowPlaying() {
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: title,
            MPMediaItemPropertyArtist: highlighted != nil ? "Highlighted" : currentSection.isEmpty ? "Lunta" : currentSection,
            MPNowPlayingInfoPropertyPlaybackRate: playing ? (neural ? speed : 1.0) : 0.0,
        ]
        if neural, let p = player {
            info[MPMediaItemPropertyPlaybackDuration] = p.duration
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = p.currentTime
        }
        info[MPNowPlayingInfoPropertyPlaybackProgress] = progress
        MPNowPlayingInfoCenter.default().nowPlayingInfo = items.isEmpty ? nil : info
        #if os(macOS)
        MPNowPlayingInfoCenter.default().playbackState = playing ? .playing : .paused
        #endif
    }

    /// Headphones' next-track (AirPods: a double press or tap) and the lock screen's next button
    /// highlight the sentence being read instead of going to the next paragraph (off unless chosen).
    static var nextHighlights: Bool {
        get { UserDefaults.standard.bool(forKey: "listenNextHighlights") }
        set { UserDefaults.standard.set(newValue, forKey: "listenNextHighlights") }
    }

    /// Lock screen, AirPods, the Mac's play/pause key and Control Center's Now Playing. The
    /// bookmark command (CarPlay, the lock screen's menu where it shows one) highlights the
    /// sentence being read.
    private func setUpRemoteCommands() {
        let c = MPRemoteCommandCenter.shared()
        for cmd in [c.playCommand, c.pauseCommand, c.togglePlayPauseCommand, c.nextTrackCommand, c.previousTrackCommand, c.bookmarkCommand] {
            cmd.removeTarget(nil)
        }
        c.playCommand.addTarget { [weak self] _ in Task { @MainActor in self?.toggle() }; return .success }
        c.pauseCommand.addTarget { [weak self] _ in Task { @MainActor in self?.pause() }; return .success }
        c.togglePlayPauseCommand.addTarget { [weak self] _ in Task { @MainActor in self?.toggle() }; return .success }
        c.nextTrackCommand.addTarget { [weak self] _ in
            Task { @MainActor in if Narrator.nextHighlights { self?.highlightSentence() } else { self?.next() } }
            return .success
        }
        c.previousTrackCommand.addTarget { [weak self] _ in Task { @MainActor in self?.previous() }; return .success }
        c.bookmarkCommand.isEnabled = true
        c.bookmarkCommand.localizedTitle = "Highlight Sentence"
        c.bookmarkCommand.localizedShortTitle = "Highlight"
        c.bookmarkCommand.addTarget { [weak self] _ in Task { @MainActor in self?.highlightSentence() }; return .success }
    }
}

extension Narrator: AVAudioPlayerDelegate {
    nonisolated func audioPlayerDidFinishPlaying(_ p: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor in
            if self.live { self.clipFinished(p) } else { self.audioFinished() }
        }
    }
}

extension Narrator: AVSpeechSynthesizerDelegate {
    nonisolated func speechSynthesizer(_ s: AVSpeechSynthesizer, didFinish u: AVSpeechUtterance) {
        Task { @MainActor in self.finished(u) }
    }

    nonisolated func speechSynthesizer(_ s: AVSpeechSynthesizer, willSpeakRangeOfSpeechString r: NSRange, utterance u: AVSpeechUtterance) {
        Task { @MainActor in self.willSpeak(r, of: u) }
    }
}

/// Player bar shown at the bottom of the reader while listening.
struct NarrationBar: View {
    @ObservedObject var narrator: Narrator
    @ObservedObject private var now = NowPlaying.shared
    @ObservedObject private var queue = ListenQueue.shared
    var close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ProgressView(value: narrator.progress).tint(.luntaTeal)
            #if os(iOS)
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .top, spacing: 8) {
                    info
                    Spacer(minLength: 0)
                    highlightButton
                }
                HStack(spacing: 0) {
                    speedMenu
                    Spacer()
                    controls
                    Spacer()
                    Button(action: close) { Image(systemName: "xmark").font(.body.weight(.semibold)).frame(width: 44, height: 44).contentShape(Rectangle()) }
                        .accessibilityLabel("Stop Listening")
                }
            }
            #else
            HStack(spacing: 14) {
                info
                Spacer(minLength: 6)
                controls
                highlightButton
                speedMenu
                Button(action: close) { Image(systemName: "xmark") }.help("Stop listening").accessibilityLabel("Stop Listening")
            }
            #endif
            if let h = narrator.highlighted {
                Text(h).font(.caption).foregroundStyle(.secondary).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            if let note = narrator.languageNote {
                Text(note).font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
            }
            if let note = narrator.note {
                Text(note).font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
            } else if !narrator.neural && !narrator.live && !narrator.hasGoodVoice {
                Text("Tip: download a Premium voice for much more natural speech (Settings › Accessibility › Spoken Content › Voices).")
                    .font(.caption2).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .buttonStyle(.borderless)
        .foregroundStyle(Color.luntaTeal)
        .padding(.horizontal, 16).padding(.vertical, 10)
        .background(.regularMaterial)
    }

    private var info: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(narrator.currentSection.isEmpty ? "Listening" : narrator.currentSection)
                .font(.subheadline.weight(.semibold)).lineLimit(1)
            HStack(spacing: 6) {
                if narrator.neural || narrator.live {
                    Pill(text: "Natural voice", icon: "waveform", color: .luntaTeal).fixedSize()
                }
                if narrator.waiting { ProgressView().controlSize(.mini) }
                if let left = now.sleepLabel {
                    Label(left, systemImage: "moon.zzz").font(.caption).foregroundStyle(.secondary).labelStyle(.titleAndIcon).fixedSize()
                }
                if !queue.ids.isEmpty {
                    Text("\(queue.ids.count) next").font(.caption).foregroundStyle(.secondary).fixedSize()
                        .accessibilityLabel("\(queue.ids.count) more in the listening queue")
                }
                Text(narrator.title).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
    }

    private var controls: some View {
        #if os(iOS)
        // (each a finger's width: the small ones were about 25 pt wide)
        let spacing: CGFloat = 8
        #else
        let spacing: CGFloat = 22
        #endif
        return HStack(spacing: spacing) {
            Button { narrator.previous() } label: { target(Image(systemName: "backward.fill")) }
                .help("Previous paragraph").accessibilityLabel("Previous Paragraph")
            Button { narrator.toggle() } label: {
                Image(systemName: narrator.playing ? "pause.circle.fill" : "play.circle.fill").font(.system(size: 40))
            }
            .accessibilityLabel(narrator.playing ? "Pause" : "Play")
            Button { narrator.next() } label: { target(Image(systemName: "forward.fill")) }
                .help("Next paragraph").accessibilityLabel("Next Paragraph")
            Button { narrator.nextSection() } label: { target(Image(systemName: "forward.end.fill")) }
                .help("Next section").accessibilityLabel("Next Section")
        }
        .font(.title3)
    }

    private var highlightButton: some View {
        Button { narrator.highlightSentence() } label: { target(Image(systemName: "highlighter")).font(.title3) }
            .help("Highlight the sentence being read")
            .accessibilityLabel("Highlight Sentence")
    }

    private func target(_ icon: Image) -> some View {
        #if os(iOS)
        icon.frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        #else
        icon
        #endif
    }

    private var speedMenu: some View {
        Menu {
            Picker("Speed", selection: $narrator.speed) {
                ForEach([0.8, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0], id: \.self) { Text(String(format: "%.2g×", $0)).tag($0) }
            }
            if !narrator.neural && !narrator.live {
                Picker("Voice", selection: $narrator.voiceID) {
                    ForEach(Narrator.voices(for: narrator.language).prefix(25), id: \.identifier) { Text(Narrator.label($0)).tag($0.identifier) }
                }
            }
            SleepTimerMenu()
            ListenQueueMenu()
            Toggle("Next Track Highlights Sentence", isOn: Binding(get: { Narrator.nextHighlights }, set: { Narrator.nextHighlights = $0 }))
        } label: {
            Text(String(format: "%.2g×", narrator.speed)).font(.callout.monospacedDigit().weight(.semibold))
                .frame(minWidth: 44, minHeight: 44, alignment: .leading)
        }
        .fixedSize()
        .accessibilityLabel("Speed")
        .accessibilityValue(String(format: "%.2g×", narrator.speed))
    }
}
