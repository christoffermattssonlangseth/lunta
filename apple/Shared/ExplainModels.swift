// Explain with Claude or ChatGPT: the reader's own API key (Anthropic's or OpenAI's), kept in the
// Keychain on this device, instead of Lunta's own model (Apple's, or the open model). Or with
// another service that speaks one of the two APIs (OpenAI's Chat Completions or Anthropic's
// Messages), such as one the reader's university hosts: its name, address, model and key are set here. Explain.swift
// sends what the core gives it (the passage, the text around it, the title and abstract, the
// reader's About me) and nothing else. A paper's text leaves the device only after the reader has
// said yes for that paper (asked once per paper; "Use Lunta's model" is remembered too), so a
// manuscript under confidential review can stay on the device.

import Foundation
import Security
import LuntaCore

enum ExplainProvider: String, CaseIterable, Identifiable {
    case lunta, claude, chatgpt, custom
    var id: String { rawValue }

    static let key = "explainProvider"
    static var chosen: ExplainProvider { ExplainProvider(rawValue: UserDefaults.standard.string(forKey: key) ?? "") ?? .lunta }

    var name: String {
        switch self {
        case .lunta: "Lunta's model"
        case .claude: "Claude"
        case .chatgpt: "ChatGPT"
        case .custom: Self.setting(Self.customNameKey) ?? "Another Service"
        }
    }
    /// Who the text goes to.
    var company: String {
        switch self {
        case .claude: "Anthropic"
        case .custom: Self.setting(Self.customNameKey) ?? Self.customURL?.host ?? "the service"
        default: "OpenAI"
        }
    }
    var keychainAccount: String {
        switch self {
        case .claude: "anthropic"
        case .custom: Self.customOrigin.map { "custom " + $0 } ?? "custom"
        default: "openai"
        }
    }
    var keyPrompt: String {
        switch self {
        case .claude: "sk-ant-…"
        case .custom: "if it needs one"
        default: "sk-…"
        }
    }
    var keyPage: URL? {
        switch self {
        case .claude: URL(string: "https://console.anthropic.com/settings/keys")
        case .chatgpt: URL(string: "https://platform.openai.com/api-keys")
        default: nil
        }
    }

    // Another service: a name ("Codon"), the API's address ("https://…/v1"), its format and model.
    static let customNameKey = "explainCustomName"
    static let customURLKey = "explainCustomURL"
    static let customModelKey = "explainCustomModel"
    static let customFormatKey = "explainCustomFormat"
    /// "openai" (Chat Completions) or "anthropic" (Messages).
    static let customFormats = [("openai", "OpenAI-compatible"), ("anthropic", "Anthropic-compatible")]

    private static func setting(_ key: String) -> String? {
        let v = UserDefaults.standard.string(forKey: key)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return v.isEmpty ? nil : v
    }
    /// The other service's address: https, or plain http only to this computer or a local network,
    /// so a key and a paper's text don't cross the internet unencrypted.
    private static var customURL: URL? {
        guard let s = setting(customURLKey), let u = URL(string: s), let scheme = u.scheme?.lowercased(),
              let host = u.host?.lowercased(), !host.isEmpty else { return nil }
        if scheme == "https" { return u }
        return scheme == "http" && isLocal(host) ? u : nil
    }
    private static func isLocal(_ host: String) -> Bool {
        if ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host) || host.hasSuffix(".local") { return true }
        let n = host.split(separator: ".").compactMap { Int($0) }
        guard n.count == 4 else { return false }
        return n[0] == 10 || n[0] == 127 || (n[0] == 192 && n[1] == 168) || (n[0] == 172 && (16...31).contains(n[1]))
    }
    /// Who the other service is: its scheme, host and port. Its key and the papers you let it read
    /// belong to that address, so pointing Lunta somewhere else asks again.
    static var customOrigin: String? {
        guard let u = customURL, let host = u.host?.lowercased() else { return nil }
        return "\(u.scheme!.lowercased())://\(host)" + (u.port.map { ":\($0)" } ?? "")
    }

    /// Claude, or another service that speaks Anthropic's Messages API.
    var speaksMessages: Bool {
        self == .claude || (self == .custom && Self.setting(Self.customFormatKey) == "anthropic")
    }

    /// Where a request goes: Anthropic's Messages, OpenAI's Responses, or the other service's
    /// Messages or Chat Completions (its address with /messages or /chat/completions added, unless
    /// it already ends in one).
    var endpoint: URL? {
        switch self {
        case .lunta: return nil
        case .claude: return URL(string: "https://api.anthropic.com/v1/messages")
        case .chatgpt: return URL(string: "https://api.openai.com/v1/responses")
        case .custom:
            guard let u = Self.customURL else { return nil }
            let path = speaksMessages ? "messages" : "chat/completions"
            if u.path.hasSuffix("/" + path) { return u }
            return URL(string: u.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + "/" + path)
        }
    }

    /// The request's authentication: Anthropic's x-api-key, else a bearer token; the other service
    /// gets both in the Messages format (gateways take either), and none without a key.
    func authorize(_ r: inout URLRequest, key: String) {
        switch self {
        case .claude:
            r.setValue(key, forHTTPHeaderField: "x-api-key")
            r.setValue("2026-10-21", forHTTPHeaderField: "anthropic-version")
        case .custom:
            if speaksMessages {
                r.setValue("2023-06-01", forHTTPHeaderField: "anthropic-version")
                if !key.isEmpty { r.setValue(key, forHTTPHeaderField: "x-api-key") }
            }
            if !key.isEmpty { r.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization") }
        default:
            r.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization")
        }
    }

    /// What Settings still needs before this model can answer (nil: nothing).
    var missingSetup: String? {
        switch self {
        case .lunta: return nil
        case .custom:
            if Self.customURL == nil || Self.setting(Self.customModelKey) == nil {
                return "Set the API address (https://…) and model of \(name) in Settings › Explanations."
            }
            return nil
        default:
            return apiKey == nil ? "Add your \(company) API key in Settings › Explanations." : nil
        }
    }

    /// The model asked (ChatGPT's can be changed in Settings: OpenAI renames its models often).
    var model: String {
        switch self {
        case .lunta: return ""
        case .claude: return "claude-opus-5-5"
        case .chatgpt:
            let m = UserDefaults.standard.string(forKey: Self.openAIModelKey)?.trimmingCharacters(in: .whitespaces) ?? ""
            return m.isEmpty ? Self.openAIModelDefault : m
        case .custom: return Self.setting(Self.customModelKey) ?? ""
        }
    }
    static let openAIModelKey = "explainOpenAIModel"
    static let openAIModelDefault = "gpt-6.2-astra"

    /// Shown with an explanation it wrote.
    var label: String {
        switch self {
        case .lunta: ""
        case .claude: "Claude Opus 5.5"
        case .chatgpt: "ChatGPT · \(model)"
        case .custom: "\(name) · \(model)"
        }
    }

    /// The key; the other service may need none (its key is then ""), once its address and model are set.
    var apiKey: String? {
        let k = ExplainKeychain.read(keychainAccount)
        if self == .custom { return missingSetup == nil ? (k ?? "") : nil }
        return k
    }
}

/// The API keys, in this device's Keychain (not synced, not in the library).
enum ExplainKeychain {
    static let service = "app.lunta.explain"

    static func read(_ account: String) -> String? {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                                kSecAttrAccount as String: account, kSecReturnData as String: true,
                                kSecMatchLimit as String: kSecMatchLimitOne]
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data,
              let s = String(data: d, encoding: .utf8), !s.isEmpty else { return nil }
        return s
    }

    /// Saves the key (an empty one removes it).
    static func save(_ key: String, for account: String) {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                                kSecAttrAccount as String: account]
        SecItemDelete(q as CFDictionary)
        let k = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !k.isEmpty else { return }
        var add = q
        add[kSecValueData as String] = Data(k.utf8)
        add[kSecAttrLabel as String] = "Lunta: Explain (\(account))"
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(add as CFDictionary, nil)
    }
}

/// Per paper: may its text be sent to Claude or ChatGPT? (asked once; both answers remembered)
/// For another service the answer belongs to its address: a new address asks again.
enum ExplainConsent {
    static let key = "explainCloudPapers"
    private static func entry(_ paper: String) -> String {
        guard ExplainProvider.chosen == .custom else { return paper }
        return paper + " " + (ExplainProvider.customOrigin ?? "custom")
    }
    static func answer(_ paper: String) -> Bool? {
        (UserDefaults.standard.dictionary(forKey: key) as? [String: Bool])?[entry(paper)]
    }
    static func set(_ paper: String, _ ok: Bool) {
        var d = (UserDefaults.standard.dictionary(forKey: key) as? [String: Bool]) ?? [:]
        d[entry(paper)] = ok
        UserDefaults.standard.set(d, forKey: key)
    }
}

extension ExplainProvider {
    /// Why this cloud model won't be given a paper kept away from AI (`Paper.keepFromAi`):
    /// `doing` is what was asked ("explain it", "summarise it", "answer about it").
    func keptFromAIRefusal(_ doing: String) -> String {
        "Keep Away from AI is on for this paper, so none of it goes to \(name). To \(doing) on this device, choose Lunta's model in Settings › Explanations, or turn Keep Away from AI off in the paper's menu."
    }
}

/// What a cloud model said, or why it didn't.
enum CloudExplainer {
    struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    static func answer(_ provider: ExplainProvider, _ req: ModelPrompt) async throws -> String {
        if provider == .lunta { throw Failure(message: "Lunta's model doesn't go through the network.") }
        if let why = provider.missingSetup { throw Failure(message: why + " Then explain with \(provider.name).") }
        guard let key = provider.apiKey, let url = provider.endpoint else {
            throw Failure(message: "Set up \(provider.name) in Settings › Explanations.")
        }
        var r = URLRequest(url: url)
        provider.authorize(&r, key: key)
        var body: [String: Any]
        if provider.speaksMessages {
            body = ["model": provider.model, "max_tokens": 8000,
                    "system": req.instructions, "messages": [["role": "user", "content": req.prompt]]]
            if provider == .claude { body["thinking"] = ["type": "adaptive"] }
        } else if provider == .chatgpt {
            body = ["model": provider.model, "instructions": req.instructions, "input": req.prompt, "max_output_tokens": 8000]
        } else {
            body = ["model": provider.model, "messages": [["role": "system", "content": req.instructions],
                                                         ["role": "user", "content": req.prompt]]]
        }
        r.httpMethod = "POST"
        r.timeoutInterval = 120
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        r.httpBody = try JSONSerialization.data(withJSONObject: body)
        let (data, resp) = try await URLSession.shared.data(for: r)
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        guard status == 200 else { throw failure(provider, status, json) }
        let text: String
        if provider.speaksMessages {
            text = ((json["content"] as? [[String: Any]]) ?? []).filter { $0["type"] as? String == "text" }
                .compactMap { $0["text"] as? String }.joined(separator: "\n\n")
        } else if provider == .chatgpt {
            text = ((json["output"] as? [[String: Any]]) ?? []).filter { $0["type"] as? String == "message" }
                .flatMap { ($0["content"] as? [[String: Any]]) ?? [] }
                .filter { $0["type"] as? String == "output_text" }.compactMap { $0["text"] as? String }.joined(separator: "\n\n")
        } else {
            text = (((json["choices"] as? [[String: Any]])?.first?["message"] as? [String: Any])?["content"] as? String) ?? ""
        }
        return text.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// An error status as the reader should see it, with the API's own message.
    static func failure(_ provider: ExplainProvider, _ status: Int, _ json: [String: Any]) -> Failure {
        let said = ((json["error"] as? [String: Any])?["message"] as? String) ?? (json["error"] as? String) ?? (json["detail"] as? String) ?? ""
        let who = provider.company
        switch status {
        case 401, 403: return Failure(message: "\(who) refused the API key. Check it in Settings › Explanations. \(said)")
        case 404 where provider == .chatgpt:
            return Failure(message: "OpenAI doesn't know the model “\(provider.model)”. Set another in Settings › Explanations. \(said)")
        case 404 where provider == .custom:
            return Failure(message: "\(who) doesn't know that address or the model “\(provider.model)”. Check them in Settings › Explanations. \(said)")
        case 429: return Failure(message: "\(who) says too many requests, or the account is out of credit. \(said)")
        default: return Failure(message: "\(who) couldn't answer (\(status)). \(said)")
        }
    }
}

#if canImport(SwiftUI)
import SwiftUI

/// Settings: which model explains, and the API key for Claude or ChatGPT.
struct ExplainModelSetting: View {
    @AppStorage(ExplainProvider.key) private var provider = ExplainProvider.lunta.rawValue
    @AppStorage(ExplainProvider.openAIModelKey) private var openAIModel = ""
    @AppStorage(ExplainProvider.customNameKey) private var customName = ""
    @AppStorage(ExplainProvider.customURLKey) private var customURL = ""
    @AppStorage(ExplainProvider.customModelKey) private var customModel = ""
    @AppStorage(ExplainProvider.customFormatKey) private var customFormat = "openai"
    @State private var key = ""
    @State private var saved = false

    private var chosen: ExplainProvider { ExplainProvider(rawValue: provider) ?? .lunta }

    var body: some View {
        Picker("Explain and Ask with", selection: $provider) {
            ForEach(ExplainProvider.allCases) { Text($0.name).tag($0.rawValue) }
        }
        .onChange(of: provider) { _, _ in loadKey() }
        .onAppear { loadKey() }
        if chosen == .custom {
            TextField("Name", text: $customName, prompt: Text("Codon"))
            TextField("API address", text: $customURL, prompt: Text("https://…/v1"))
                .autocorrectionDisabled()
                .onChange(of: customURL) { _, _ in loadKey() }
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .keyboardType(.URL)
                #endif
            Picker("API format", selection: $customFormat) {
                ForEach(ExplainProvider.customFormats, id: \.0) { Text($0.1).tag($0.0) }
            }
            TextField("Model", text: $customModel, prompt: Text("the model's name at the service"))
                .autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
        }
        if chosen != .lunta {
            SecureField(chosen == .custom ? "API key" : "\(chosen.company) API key", text: $key, prompt: Text(chosen.keyPrompt))
                .onSubmit { store() }
                .onChange(of: key) { _, _ in saved = false }
            HStack {
                Button(saved ? "Saved" : "Save Key") { store() }.disabled(saved)
                Spacer()
                if let page = chosen.keyPage { Link("Get a key", destination: page) }
            }
            if chosen == .chatgpt {
                TextField("OpenAI model", text: $openAIModel, prompt: Text(ExplainProvider.openAIModelDefault))
            }
        }
    }

    static let explanation = "For Explain and the Ask panel. Lunta's model runs on this device. Claude and ChatGPT use your own API key (kept in this device's Keychain) and are billed to that account. Another Service is any API compatible with OpenAI's or Anthropic's, such as one your university hosts. Before a paper's text is first sent, Lunta asks."

    private func loadKey() {
        key = chosen == .lunta ? "" : (ExplainKeychain.read(chosen.keychainAccount) ?? "")
        saved = !key.isEmpty
    }
    private func store() {
        ExplainKeychain.save(key, for: chosen.keychainAccount)
        saved = !key.isEmpty
    }
}
#endif
