// Explain with Claude or ChatGPT: the reader's own API key (Anthropic's or OpenAI's), kept in the
// Keychain on this device, instead of Lunta's own model (Apple's, or the open model). Explain.swift
// sends what the core gives it (the passage, the text around it, the title and abstract, the
// reader's About me) and nothing else. A paper's text leaves the device only after the reader has
// said yes for that paper (asked once per paper; "Use Lunta's model" is remembered too), so a
// manuscript under confidential review can stay on the device.

import Foundation
import Security
import LuntaCore

enum ExplainProvider: String, CaseIterable, Identifiable {
    case lunta, claude, chatgpt
    var id: String { rawValue }

    static let key = "explainProvider"
    static var chosen: ExplainProvider { ExplainProvider(rawValue: UserDefaults.standard.string(forKey: key) ?? "") ?? .lunta }

    var name: String {
        switch self {
        case .lunta: "Lunta's model"
        case .claude: "Claude"
        case .chatgpt: "ChatGPT"
        }
    }
    /// Who the text goes to.
    var company: String { self == .claude ? "Anthropic" : "OpenAI" }
    var keychainAccount: String { self == .claude ? "anthropic" : "openai" }
    var keyPrompt: String { self == .claude ? "sk-ant-…" : "sk-…" }
    var keyPage: URL {
        URL(string: self == .claude ? "https://console.anthropic.com/settings/keys" : "https://platform.openai.com/api-keys")!
    }

    /// The model asked (ChatGPT's can be changed in Settings: OpenAI renames its models often).
    var model: String {
        switch self {
        case .lunta: return ""
        case .claude: return "claude-opus-5-5"
        case .chatgpt:
            let m = UserDefaults.standard.string(forKey: Self.openAIModelKey)?.trimmingCharacters(in: .whitespaces) ?? ""
            return m.isEmpty ? Self.openAIModelDefault : m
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
        }
    }

    var apiKey: String? { ExplainKeychain.read(keychainAccount) }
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
enum ExplainConsent {
    static let key = "explainCloudPapers"
    static func answer(_ paper: String) -> Bool? {
        (UserDefaults.standard.dictionary(forKey: key) as? [String: Bool])?[paper]
    }
    static func set(_ paper: String, _ ok: Bool) {
        var d = (UserDefaults.standard.dictionary(forKey: key) as? [String: Bool]) ?? [:]
        d[paper] = ok
        UserDefaults.standard.set(d, forKey: key)
    }
}

/// What a cloud model said, or why it didn't.
enum CloudExplainer {
    struct Failure: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    static func answer(_ provider: ExplainProvider, _ req: ModelPrompt) async throws -> String {
        guard let key = provider.apiKey else {
            throw Failure(message: "Add your \(provider.company) API key in Settings › Explanations to explain with \(provider.name).")
        }
        var r: URLRequest
        let body: [String: Any]
        switch provider {
        case .claude:
            r = URLRequest(url: URL(string: "https://api.anthropic.com/v1/messages")!)
            r.setValue(key, forHTTPHeaderField: "x-api-key")
            r.setValue("2026-10-21", forHTTPHeaderField: "anthropic-version")
            body = ["model": provider.model, "max_tokens": 8000, "thinking": ["type": "adaptive"],
                    "system": req.instructions, "messages": [["role": "user", "content": req.prompt]]]
        case .chatgpt:
            r = URLRequest(url: URL(string: "https://api.openai.com/v1/responses")!)
            r.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization")
            body = ["model": provider.model, "instructions": req.instructions, "input": req.prompt, "max_output_tokens": 8000]
        case .lunta:
            throw Failure(message: "Lunta's model doesn't go through the network.")
        }
        r.httpMethod = "POST"
        r.timeoutInterval = 120
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        r.httpBody = try JSONSerialization.data(withJSONObject: body)
        let (data, resp) = try await URLSession.shared.data(for: r)
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        guard status == 200 else {
            let said = ((json["error"] as? [String: Any])?["message"] as? String) ?? ""
            switch status {
            case 401, 403: throw Failure(message: "\(provider.company) refused the API key. Check it in Settings › Explanations.")
            case 404 where provider == .chatgpt:
                throw Failure(message: "OpenAI doesn't know the model “\(provider.model)”. Set another in Settings › Explanations. \(said)")
            case 429: throw Failure(message: "\(provider.company) says too many requests, or the account is out of credit. \(said)")
            default: throw Failure(message: "\(provider.company) couldn't answer (\(status)). \(said)")
            }
        }
        let text: String
        switch provider {
        case .claude:
            text = ((json["content"] as? [[String: Any]]) ?? []).filter { $0["type"] as? String == "text" }
                .compactMap { $0["text"] as? String }.joined(separator: "\n\n")
        default:
            text = ((json["output"] as? [[String: Any]]) ?? []).filter { $0["type"] as? String == "message" }
                .flatMap { ($0["content"] as? [[String: Any]]) ?? [] }
                .filter { $0["type"] as? String == "output_text" }.compactMap { $0["text"] as? String }.joined(separator: "\n\n")
        }
        return text.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

#if canImport(SwiftUI)
import SwiftUI

/// Settings: which model explains, and the API key for Claude or ChatGPT.
struct ExplainModelSetting: View {
    @AppStorage(ExplainProvider.key) private var provider = ExplainProvider.lunta.rawValue
    @AppStorage(ExplainProvider.openAIModelKey) private var openAIModel = ""
    @State private var key = ""
    @State private var saved = false

    private var chosen: ExplainProvider { ExplainProvider(rawValue: provider) ?? .lunta }

    var body: some View {
        Picker("Explain and Ask with", selection: $provider) {
            ForEach(ExplainProvider.allCases) { Text($0.name).tag($0.rawValue) }
        }
        .onChange(of: provider) { _, _ in loadKey() }
        .onAppear { loadKey() }
        if chosen != .lunta {
            SecureField("\(chosen.company) API key", text: $key, prompt: Text(chosen.keyPrompt))
                .onSubmit { store() }
                .onChange(of: key) { _, _ in saved = false }
            HStack {
                Button(saved ? "Saved" : "Save Key") { store() }.disabled(saved)
                Spacer()
                Link("Get a key", destination: chosen.keyPage)
            }
            if chosen == .chatgpt {
                TextField("OpenAI model", text: $openAIModel, prompt: Text(ExplainProvider.openAIModelDefault))
            }
        }
    }

    static let explanation = "For Explain and the Ask panel. Lunta's model runs on this device. Claude and ChatGPT use your own API key (kept in this device's Keychain) and are billed to that account; before a paper's text is first sent, Lunta asks."

    private func loadKey() {
        key = chosen == .lunta ? "" : (chosen.apiKey ?? "")
        saved = !key.isEmpty
    }
    private func store() {
        ExplainKeychain.save(key, for: chosen.keychainAccount)
        saved = !key.isEmpty
    }
}
#endif
