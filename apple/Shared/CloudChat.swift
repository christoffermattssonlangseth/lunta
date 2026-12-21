// Ask with Claude or ChatGPT, or another service with an API like theirs: the Ask panel's
// conversation (Assistant.swift) on the reader's own API key (ExplainModels.swift), with the same tools Apple's model gets (find in the paper, read a
// section, search the library, propose a change…). Each tool's FoundationModels schema is sent as
// JSON schema; the model's tool calls are run through the tool itself, and its answer streams in.
// The conversation is kept here, in each API's own form, for the next question.

import Foundation
import FoundationModels

/// One of the panel's tools, as Claude and ChatGPT see it.
struct CloudTool {
    let name: String
    let description: String
    let schema: [String: Any]
    let call: @Sendable (String) async throws -> String

    @available(macOS 26.0, iOS 26.0, *)
    static func from(_ tool: any Tool) -> CloudTool { bridge(tool) }

    @available(macOS 26.0, iOS 26.0, *)
    private static func bridge<T: Tool>(_ t: T) -> CloudTool {
        var schema: [String: Any] = ["type": "object", "properties": [String: Any]()]
        if let d = try? JSONEncoder().encode(t.parameters), let j = (try? JSONSerialization.jsonObject(with: d)) as? [String: Any] {
            schema = clean(j) as? [String: Any] ?? schema
        }
        return CloudTool(name: t.name, description: t.description, schema: schema) { json in
            let args = try T.Arguments(GeneratedContent(json: json.isEmpty ? "{}" : json))
            let out = try await t.call(arguments: args)
            return (out as? String) ?? String(describing: out)
        }
    }

    /// The schema without FoundationModels' own keys ("x-order", "title").
    private static func clean(_ v: Any) -> Any {
        if let d = v as? [String: Any] {
            var o: [String: Any] = [:]
            for (k, x) in d where k != "x-order" && k != "title" { o[k] = clean(x) }
            return o
        }
        if let a = v as? [Any] { return a.map(clean) }
        return v
    }
}

/// A conversation with Claude or ChatGPT.
final class CloudChat {
    let provider: ExplainProvider
    private let key: String
    private let instructions: String
    private let tools: [CloudTool]
    /// Claude (and Messages-format services): the messages so far. ChatGPT: the input items so far.
    /// Chat Completions services: the messages so far, without the system message.
    private var history: [[String: Any]] = []
    /// Tool rounds in one answer, at most.
    private let maxRounds = 10

    init(provider: ExplainProvider, key: String, instructions: String, tools: [CloudTool]) {
        self.provider = provider
        self.key = key
        self.instructions = instructions
        self.tools = tools
    }

    /// Asks `q`; `onText` gets the answer so far as it streams (all rounds' text, in order).
    func send(_ q: String, onText: @escaping @MainActor (String) -> Void) async throws {
        history.append(["role": "user", "content": q])
        var shown = ""
        for _ in 0..<maxRounds {
            try Task.checkCancellation()
            let prefix = shown.isEmpty ? "" : shown + "\n\n"
            let round: (text: String, calls: [(id: String, name: String, json: String)])
            if provider.speaksMessages {
                round = try await claudeRound { t in await onText(prefix + t) }
            } else if provider == .chatgpt {
                round = try await openAIRound { t in await onText(prefix + t) }
            } else {
                round = try await chatRound { t in await onText(prefix + t) }
            }
            if !round.text.isEmpty { shown = prefix + round.text }
            if round.calls.isEmpty { return }
            var results: [[String: Any]] = []
            for c in round.calls {
                try Task.checkCancellation()
                let out: String
                if let tool = tools.first(where: { $0.name == c.name }) {
                    do { out = try await tool.call(c.json) } catch { out = "The tool failed: \(error.localizedDescription)" }
                } else {
                    out = "There is no tool called \(c.name)."
                }
                if provider.speaksMessages {
                    results.append(["type": "tool_result", "tool_use_id": c.id, "content": out])
                } else if provider == .chatgpt {
                    results.append(["type": "function_call_output", "call_id": c.id, "output": out])
                } else {
                    results.append(["role": "tool", "tool_call_id": c.id, "content": out])
                }
            }
            if provider.speaksMessages {
                history.append(["role": "user", "content": results])
            } else {
                history.append(contentsOf: results)
            }
        }
    }

    /// One answer without tools or history (Compare, Overview…).
    static func once(_ provider: ExplainProvider, key: String, instructions: String, prompt: String,
                     onText: @escaping @MainActor (String) -> Void) async throws {
        let c = CloudChat(provider: provider, key: key, instructions: instructions, tools: [])
        try await c.send(prompt, onText: onText)
    }

    // MARK: Claude (Messages API, streamed)

    private func claudeRound(_ onText: @escaping (String) async -> Void) async throws -> (text: String, calls: [(id: String, name: String, json: String)]) {
        var r = try request()
        provider.authorize(&r, key: key)
        var body: [String: Any] = ["model": provider.model, "max_tokens": 16000, "stream": true,
                                   "system": instructions, "messages": history]
        if provider == .claude { body["thinking"] = ["type": "adaptive"] }
        if !tools.isEmpty {
            body["tools"] = tools.map { ["name": $0.name, "description": $0.description, "input_schema": $0.schema] as [String: Any] }
        }
        var blocks: [Int: [String: Any]] = [:]
        var partial: [Int: String] = [:]
        var text = ""
        var stop = ""
        for try await event in try await events(r, body) {
            switch event["type"] as? String {
            case "content_block_start":
                guard let i = event["index"] as? Int, let b = event["content_block"] as? [String: Any] else { continue }
                blocks[i] = b
            case "content_block_delta":
                guard let i = event["index"] as? Int, let d = event["delta"] as? [String: Any] else { continue }
                var b = blocks[i] ?? [:]
                func add(_ field: String, _ more: Any?) { b[field] = (b[field] as? String ?? "") + (more as? String ?? "") }
                switch d["type"] as? String {
                case "text_delta":
                    let t = d["text"] as? String ?? ""
                    add("text", t)
                    text += t
                    await onText(text)
                case "input_json_delta": partial[i, default: ""] += d["partial_json"] as? String ?? ""
                case "thinking_delta": add("thinking", d["thinking"])
                case "signature_delta": add("signature", d["signature"])
                default: break
                }
                if blocks[i] != nil { blocks[i] = b }
            case "message_delta":
                if let s = (event["delta"] as? [String: Any])?["stop_reason"] as? String { stop = s }
            case "error":
                throw CloudExplainer.Failure(message: "\(provider.company): " + (((event["error"] as? [String: Any])?["message"] as? String) ?? "the answer stopped."))
            default: break
            }
        }
        var content: [[String: Any]] = []
        var calls: [(id: String, name: String, json: String)] = []
        for i in blocks.keys.sorted() {
            guard var b = blocks[i] else { continue }
            if b["type"] as? String == "tool_use" {
                let json = partial[i] ?? ""
                b["input"] = (try? JSONSerialization.jsonObject(with: Data((json.isEmpty ? "{}" : json).utf8))) ?? [String: Any]()
                calls.append((b["id"] as? String ?? "", b["name"] as? String ?? "", json))
            }
            content.append(b)
        }
        if !content.isEmpty { history.append(["role": "assistant", "content": content]) }
        if stop == "refusal" && text.isEmpty {
            throw CloudExplainer.Failure(message: "\(provider.name) declined to answer that.")
        }
        return (text, stop == "tool_use" ? calls : [])
    }

    // MARK: ChatGPT (Responses API, streamed)

    private func openAIRound(_ onText: @escaping (String) async -> Void) async throws -> (text: String, calls: [(id: String, name: String, json: String)]) {
        var r = try request()
        provider.authorize(&r, key: key)
        var body: [String: Any] = ["model": provider.model, "instructions": instructions, "input": history,
                                   "stream": true, "max_output_tokens": 16000]
        if !tools.isEmpty {
            body["tools"] = tools.map { ["type": "function", "name": $0.name, "description": $0.description,
                                         "parameters": $0.schema, "strict": false] as [String: Any] }
        }
        var text = ""
        var output: [[String: Any]] = []
        for try await event in try await events(r, body) {
            switch event["type"] as? String {
            case "response.output_text.delta":
                text += event["delta"] as? String ?? ""
                await onText(text)
            case "response.completed", "response.incomplete":
                output = ((event["response"] as? [String: Any])?["output"] as? [[String: Any]]) ?? []
            case "response.failed":
                let e = ((event["response"] as? [String: Any])?["error"] as? [String: Any])?["message"] as? String
                throw CloudExplainer.Failure(message: "OpenAI: " + (e ?? "the answer failed."))
            case "error":
                throw CloudExplainer.Failure(message: "OpenAI: " + ((event["message"] as? String) ?? "the answer stopped."))
            default: break
            }
        }
        history.append(contentsOf: output)
        let calls = output.filter { $0["type"] as? String == "function_call" }.map {
            (id: $0["call_id"] as? String ?? "", name: $0["name"] as? String ?? "", json: $0["arguments"] as? String ?? "{}")
        }
        return (text, calls)
    }

    // MARK: another service (Chat Completions, streamed)

    private func chatRound(_ onText: @escaping (String) async -> Void) async throws -> (text: String, calls: [(id: String, name: String, json: String)]) {
        var r = try request()
        provider.authorize(&r, key: key)
        var body: [String: Any] = ["model": provider.model, "stream": true,
                                   "messages": [["role": "system", "content": instructions]] + history]
        if !tools.isEmpty {
            body["tools"] = tools.map { ["type": "function", "function": ["name": $0.name, "description": $0.description,
                                                                          "parameters": $0.schema] as [String: Any]] as [String: Any] }
        }
        var text = ""
        var calls: [Int: (id: String, name: String, json: String)] = [:]
        for try await event in try await events(r, body) {
            if let e = event["error"] {
                let m = ((e as? [String: Any])?["message"] as? String) ?? (e as? String) ?? "the answer stopped."
                throw CloudExplainer.Failure(message: "\(provider.company): \(m)")
            }
            guard let delta = (event["choices"] as? [[String: Any]])?.first?["delta"] as? [String: Any] else { continue }
            if let t = delta["content"] as? String, !t.isEmpty {
                text += t
                await onText(text)
            }
            for (n, c) in ((delta["tool_calls"] as? [[String: Any]]) ?? []).enumerated() {
                let i = c["index"] as? Int ?? n
                var call = calls[i] ?? (id: "", name: "", json: "")
                if let id = c["id"] as? String, !id.isEmpty { call.id = id }
                let f = c["function"] as? [String: Any] ?? [:]
                if let name = f["name"] as? String, !name.isEmpty { call.name = name }
                call.json += f["arguments"] as? String ?? ""
                calls[i] = call
            }
        }
        let made = calls.keys.sorted().compactMap { calls[$0] }.enumerated().map { n, c in
            (id: c.id.isEmpty ? "call_\(history.count)_\(n)" : c.id, name: c.name, json: c.json.isEmpty ? "{}" : c.json)
        }
        var message: [String: Any] = ["role": "assistant", "content": text]
        if !made.isEmpty {
            message["tool_calls"] = made.map { ["id": $0.id, "type": "function", "function": ["name": $0.name, "arguments": $0.json]] as [String: Any] }
        }
        history.append(message)
        return (text, made)
    }

    /// A request to the chosen model's API.
    private func request() throws -> URLRequest {
        guard let url = provider.endpoint else {
            throw CloudExplainer.Failure(message: provider.missingSetup ?? "Set up \(provider.name) in Settings › Explanations.")
        }
        return URLRequest(url: url)
    }

    // MARK: server-sent events

    /// The request's server-sent events, as JSON objects (an error status is thrown, with the API's message).
    private func events(_ request: URLRequest, _ body: [String: Any]) async throws -> AsyncThrowingStream<[String: Any], Error> {
        var r = request
        r.httpMethod = "POST"
        r.timeoutInterval = 300
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        r.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        r.httpBody = try JSONSerialization.data(withJSONObject: body)
        let (bytes, resp) = try await URLSession.shared.bytes(for: r)
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        if status != 200 {
            var raw = Data()
            for try await b in bytes { raw.append(b); if raw.count > 20_000 { break } }
            let json = (try? JSONSerialization.jsonObject(with: raw)) as? [String: Any] ?? [:]
            throw CloudExplainer.failure(provider, status, json)
        }
        return AsyncThrowingStream { cont in
            let t = Task {
                do {
                    for try await line in bytes.lines {
                        guard line.hasPrefix("data:") else { continue }
                        let payload = line.dropFirst(5).trimmingCharacters(in: .whitespaces)
                        if payload == "[DONE]" { break }
                        if let o = (try? JSONSerialization.jsonObject(with: Data(payload.utf8))) as? [String: Any] { cont.yield(o) }
                    }
                    cont.finish()
                } catch { cont.finish(throwing: error) }
            }
            cont.onTermination = { _ in t.cancel() }
        }
    }
}
