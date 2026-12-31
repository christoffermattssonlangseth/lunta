//! Explain with the reader's own API key (apple/Shared/ExplainModels.swift). The app keeps the
//! key in this device's secret store and asks permission for this paper and service before calling.

use crate::model::*;
use crate::tidy::ModelPrompt;
use crate::Library;
use serde_json::{json, Value};
use std::time::Duration;
use ureq::http::Request;
use url::{Host, Url};

const CLAUDE: &str = "claude-opus-5-6";
const CHATGPT: &str = "gpt-6.2-astra";

/// "claude", "chatgpt" or "custom". An empty model selects the built-in default. A custom
/// service needs a URL, a model and a format ("openai" or "anthropic"), and may need no key.
#[derive(uniffi::Record, Clone, Default)]
pub struct CloudModel {
    pub provider: String,
    pub api_key: String,
    pub model: String,
    pub url: String,
    pub format: String,
    pub name: String,
}

/// Who wrote the explanation, as shown with it and kept in the annotation's colour.
#[uniffi::export]
pub fn cloud_model_label(model: CloudModel) -> String {
    if model.provider == "claude" && model.model_id() == CLAUDE {
        "Claude Opus 5.6".into()
    } else {
        format!("{} · {}", model.display_name(), model.model_id())
    }
}

/// What Settings still needs before the service can answer.
#[uniffi::export]
pub fn cloud_model_problem(model: CloudModel) -> Option<String> {
    model.problem()
}

impl CloudModel {
    pub fn display_name(&self) -> &str {
        match self.provider.as_str() {
            "claude" => "Claude",
            "chatgpt" => "ChatGPT",
            "custom" if !self.name.trim().is_empty() => self.name.trim(),
            _ => "Another Service",
        }
    }

    fn company(&self) -> String {
        match self.provider.as_str() {
            "claude" => "Anthropic".into(),
            "chatgpt" => "OpenAI".into(),
            _ if !self.name.trim().is_empty() => self.name.trim().into(),
            _ => self.custom_url().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| "the service".into()),
        }
    }

    fn model_id(&self) -> &str {
        match (self.provider.as_str(), self.model.trim()) {
            ("claude", "") => CLAUDE,
            ("chatgpt", "") => CHATGPT,
            (_, id) => id,
        }
    }

    fn custom_url(&self) -> Option<Url> {
        let address = self.url.trim();
        let (_, rest) = address.split_once("://")?;
        if rest.starts_with('/') || address.contains('\\') { return None; }
        let u = Url::parse(address).ok()?;
        if !u.username().is_empty() || u.password().is_some() { return None; }
        let local = match u.host()? {
            Host::Domain(s) => s == "localhost" || s.ends_with(".local"),
            Host::Ipv4(ip) => ip.is_loopback() || ip.is_private(),
            Host::Ipv6(ip) => ip.is_loopback(),
        };
        (u.scheme() == "https" || (u.scheme() == "http" && local)).then_some(u)
    }

    /// The same origin for a key, consent and the actual request, even if the API path changes.
    pub fn custom_origin(&self) -> Option<String> {
        Some(self.custom_url()?.origin().ascii_serialization())
    }

    fn problem(&self) -> Option<String> {
        match self.provider.as_str() {
            "claude" | "chatgpt" if self.api_key.trim().is_empty() =>
                Some(format!("Add your {} API key in Settings › Explanations.", self.company())),
            "custom" if self.custom_url().is_none() || self.model_id().is_empty() =>
                Some(format!("Set the API address (https://…) and model of {} in Settings › Explanations.", self.display_name())),
            "claude" | "chatgpt" | "custom" => None,
            _ => Some("Choose a service in Settings › Explanations.".into()),
        }
    }

    fn messages(&self) -> bool {
        self.provider == "claude" || (self.provider == "custom" && self.format == "anthropic")
    }

    fn endpoint(&self) -> Option<String> {
        match self.provider.as_str() {
            "claude" => Some("https://api.anthropic.com/v1/messages".into()),
            "chatgpt" => Some("https://api.openai.com/v1/responses".into()),
            "custom" => {
                let mut u = self.custom_url()?;
                let tail = if self.messages() { "/messages" } else { "/chat/completions" };
                let path = u.path().trim_end_matches('/');
                let path = if path.ends_with(tail) { path.to_string() } else { format!("{path}{tail}") };
                u.set_path(&path);
                u.set_fragment(None);
                Some(u.to_string())
            }
            _ => None,
        }
    }

    fn request(&self, req: &ModelPrompt) -> Result<Request<String>> {
        if let Some(why) = self.problem() {
            return Err(CoreError::Invalid(format!("{why} Then explain with {}.", self.display_name())));
        }
        let setup = || CoreError::Invalid(format!("Set up {} in Settings › Explanations.", self.display_name()));
        let mut r = Request::post(self.endpoint().ok_or_else(setup)?).header("Content-Type", "application/json");
        let key = self.api_key.trim();
        if self.messages() {
            r = r.header("anthropic-version", if self.provider == "claude" { "2026-10-21" } else { "2023-06-01" });
            if !key.is_empty() { r = r.header("x-api-key", key); }
        }
        if self.provider != "claude" && !key.is_empty() {
            r = r.header("Authorization", format!("Bearer {key}"));
        }
        let model = self.model_id();
        let body = if self.messages() {
            let mut body = json!({"model": model, "max_tokens": 8000, "system": req.instructions,
                "messages": [{"role": "user", "content": req.prompt}]});
            if self.provider == "claude" { body["thinking"] = json!({"type": "adaptive"}); }
            body
        } else if self.provider == "chatgpt" {
            json!({"model": model, "instructions": req.instructions, "input": req.prompt, "max_output_tokens": 8000})
        } else {
            json!({"model": model, "messages": [{"role": "system", "content": req.instructions},
                {"role": "user", "content": req.prompt}]})
        };
        let mut request = r.body(body.to_string()).map_err(|_| setup())?;
        for name in ["x-api-key", "authorization"] {
            if let Some(v) = request.headers_mut().get_mut(name) { v.set_sensitive(true); }
        }
        Ok(request)
    }

    fn failure(&self, status: u16, j: &Value) -> CoreError {
        let said = j["error"]["message"].as_str().or_else(|| j["error"].as_str()).or_else(|| j["detail"].as_str()).unwrap_or("");
        let who = self.company();
        let model = self.model_id();
        let why = match status {
            401 | 403 => format!("{who} refused the API key. Check it in Settings › Explanations."),
            404 if self.provider == "chatgpt" => format!("OpenAI doesn't know the model “{model}”. Set another in Settings › Explanations."),
            404 if self.provider == "custom" => format!("{who} doesn't know that address or the model “{model}”. Check them in Settings › Explanations."),
            429 => format!("{who} says too many requests, or the account is out of credit."),
            _ => format!("{who} couldn't answer ({status})."),
        };
        CoreError::Invalid(format!("{why} {}", self.redact(said)).trim_end().into())
    }

    // Some gateways echo credentials in a refusal. Never surface them or save them in a note.
    fn redact(&self, s: &str) -> String {
        let key = self.api_key.trim();
        if key.is_empty() { s.into() } else { s.replace(key, "…") }
    }

    fn answer_with(&self, req: &ModelPrompt, post: impl FnOnce(Request<String>) -> Result<(u16, String)>) -> Result<String> {
        let (status, data) = post(self.request(req)?)?;
        let j: Value = serde_json::from_str(&data).unwrap_or_default();
        if status != 200 { return Err(self.failure(status, &j)); }
        let text = if self.messages() {
            items(&j["content"]).filter(|v| v["type"] == "text")
                .filter_map(|v| v["text"].as_str()).collect::<Vec<_>>().join("\n\n")
        } else if self.provider == "chatgpt" {
            items(&j["output"]).filter(|v| v["type"] == "message").flat_map(|v| items(&v["content"]))
                .filter(|v| v["type"] == "output_text").filter_map(|v| v["text"].as_str()).collect::<Vec<_>>().join("\n\n")
        } else {
            j["choices"][0]["message"]["content"].as_str().unwrap_or("").into()
        };
        Ok(self.redact(text.trim()))
    }
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn post(request: Request<String>) -> Result<(u16, String)> {
    let agent = crate::metadata::agent();
    // A redirect must never forward the paper or a key to another service.
    let request = agent.configure_request(request).max_redirects(0).http_status_as_error(false)
        .timeout_connect(None).timeout_global(Some(Duration::from_secs(120))).build();
    let mut response = agent.run(request).map_err(|e| CoreError::Network(match e {
        ureq::Error::Timeout(_) => "The service didn't answer in time. Try again.".into(),
        _ => "Couldn't reach the service. Check the connection and the API address.".into(),
    }))?;
    let status = response.status().as_u16();
    let data = response.body_mut().read_to_string().map_err(|_| CoreError::Network("Couldn't read the service's answer.".into()))?;
    Ok((status, data))
}

#[uniffi::export]
impl Library {
    /// Blocking. Ask for consent before calling and run off the UI thread. The selection's start
    /// is in UTF-16 units. Pass "" for About me or the equation's LaTeX when absent.
    pub fn explain_passage(&self, paper_id: String, quote: String, start: u64, prefix: String, suffix: String,
                           about_me: String, equation: String, model: CloudModel) -> Result<Annotation> {
        self.explain_passage_with(paper_id, quote, start, prefix, suffix, about_me, equation, model, post)
    }
}

impl Library {
    pub(crate) fn explain_passage_with(&self, paper_id: String, quote: String, start: u64, prefix: String, suffix: String,
                                      about_me: String, equation: String, model: CloudModel,
                                      send: impl FnOnce(Request<String>) -> Result<(u16, String)>) -> Result<Annotation> {
        let prompt = self.explanation_prompt(paper_id.clone(), quote.clone(), start, about_me, equation)?;
        let note = model.answer_with(&prompt, send)?;
        if note.is_empty() {
            return Err(CoreError::Invalid("The model gave no explanation of that passage. Try again, or select a shorter passage.".into()));
        }
        self.save_annotation(Annotation {
            id: String::new(), paper_id, kind: AnnotationKind::Explanation, color: cloud_model_label(model),
            location: "epub".into(), position: start.to_string(), quote, prefix, suffix, note,
            created: 0, modified: 0, spans: String::new(),
        }).map_err(|e| CoreError::Invalid(format!("Lunta couldn't save the explanation: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(provider: &str) -> CloudModel {
        CloudModel { provider: provider.into(), api_key: "test-key".into(), ..Default::default() }
    }

    fn prompt() -> ModelPrompt {
        ModelPrompt { instructions: "Explain".into(), prompt: "Passage".into(), ..Default::default() }
    }

    fn body(r: &Request<String>) -> Value {
        assert_eq!(r.method(), "POST");
        assert_eq!(r.headers()["content-type"], "application/json");
        serde_json::from_str(r.body()).unwrap()
    }

    #[test]
    fn claude_messages() {
        let m = model("claude");
        assert_eq!(cloud_model_label(m.clone()), "Claude Opus 5.6");
        let text = m.answer_with(&prompt(), |r| {
            assert_eq!(r.uri().to_string(), "https://api.anthropic.com/v1/messages");
            assert_eq!(r.headers()["x-api-key"], "test-key");
            assert!(r.headers()["x-api-key"].is_sensitive());
            assert_eq!(r.headers()["anthropic-version"], "2026-10-21");
            assert!(!r.headers().contains_key("authorization"));
            assert_eq!(body(&r), json!({"model":"claude-opus-5-6","max_tokens":8000,"thinking":{"type":"adaptive"},
                "system":"Explain","messages":[{"role":"user","content":"Passage"}]}));
            Ok((200, json!({"content":[{"type":"thinking","text":"skip"},{"type":"text","text":" A"},{"type":"text","text":"B "}]}).to_string()))
        }).unwrap();
        assert_eq!(text, "A\n\nB");
    }

    #[test]
    fn chatgpt_responses() {
        let m = model("chatgpt");
        assert_eq!(cloud_model_label(m.clone()), "ChatGPT · gpt-6.2-astra");
        let text = m.answer_with(&prompt(), |r| {
            assert_eq!(r.uri().to_string(), "https://api.openai.com/v1/responses");
            assert_eq!(r.headers()["authorization"], "Bearer test-key");
            assert!(!r.headers().contains_key("x-api-key"));
            assert_eq!(body(&r), json!({"model":"gpt-6.2-astra","max_output_tokens":8000,"instructions":"Explain","input":"Passage"}));
            Ok((200, json!({"output":[{"type":"reasoning"},{"type":"message","content":[{"type":"output_text","text":"A"},
                {"type":"other","text":"skip"}]},{"type":"message","content":[{"type":"output_text","text":"B"}]}]}).to_string()))
        }).unwrap();
        assert_eq!(text, "A\n\nB");
    }

    #[test]
    fn custom_chat_completions_and_messages() {
        let mut m = CloudModel { url: "http://localhost:8000/v1/".into(), name: "Lab".into(), model: "small".into(),
            format: "openai".into(), api_key: String::new(), ..model("custom") };
        assert_eq!(cloud_model_label(m.clone()), "Lab · small");
        let text = m.answer_with(&prompt(), |r| {
            assert_eq!(r.uri().to_string(), "http://localhost:8000/v1/chat/completions");
            assert!(!r.headers().contains_key("authorization") && !r.headers().contains_key("x-api-key"));
            assert_eq!(body(&r), json!({"model":"small","messages":[{"role":"system","content":"Explain"},{"role":"user","content":"Passage"}]}));
            Ok((200, json!({"choices":[{"message":{"content":" First "}},{"message":{"content":"Second"}}]}).to_string()))
        }).unwrap();
        assert_eq!(text, "First");
        m.url = "https://Lab.example/v1/messages".into();
        m.format = "anthropic".into();
        m.api_key = "test-key".into();
        let text = m.answer_with(&prompt(), |r| {
            assert_eq!(r.uri().to_string(), "https://lab.example/v1/messages");
            assert_eq!(r.headers()["authorization"], "Bearer test-key");
            assert_eq!(r.headers()["x-api-key"], "test-key");
            assert_eq!(r.headers()["anthropic-version"], "2023-06-01");
            assert_eq!(body(&r), json!({"model":"small","max_tokens":8000,"system":"Explain","messages":[{"role":"user","content":"Passage"}]}));
            Ok((200, json!({"content":[{"type":"text","text":"OK"}]}).to_string()))
        }).unwrap();
        assert_eq!(text, "OK");
    }

    #[test]
    fn setup_and_http_only_on_the_local_network() {
        let missing = CloudModel { provider: "claude".into(), ..Default::default() };
        assert_eq!(cloud_model_problem(missing).unwrap(), "Add your Anthropic API key in Settings › Explanations.");
        let mut m = CloudModel { model: "small".into(), ..model("custom") };
        for host in ["example.org", "10.1.2.3.example.org", "172.32.0.1", "192.169.1.1", "localhost@example.org"] {
            m.url = format!("http://{host}/v1");
            assert!(m.answer_with(&prompt(), |_| panic!("sent to {host}")).is_err());
        }
        for host in ["localhost", "[::1]", "127.0.0.1", "lab.local", "10.1.2.3", "172.31.0.1", "192.168.1.1"] {
            m.url = format!("http://{host}:8080/v1");
            assert_eq!(m.custom_origin().unwrap(), format!("http://{host}:8080"));
        }
    }

    #[test]
    fn service_errors_and_a_key_echoed_by_a_gateway() {
        let failure = |m: CloudModel, status, data: Value| {
            m.answer_with(&prompt(), |_| Ok((status, data.to_string()))).unwrap_err().to_string()
        };
        assert_eq!(failure(model("claude"), 401, json!({"error":{"message":"Bad test-key"}})),
            "Anthropic refused the API key. Check it in Settings › Explanations. Bad …");
        assert_eq!(failure(CloudModel { model: "old".into(), ..model("chatgpt") }, 404, json!({"error":"Unknown"})),
            "OpenAI doesn't know the model “old”. Set another in Settings › Explanations. Unknown");
        let m = CloudModel { url: "https://lab.example".into(), model: "old".into(), ..model("custom") };
        assert_eq!(failure(m, 404, json!({"detail":"Missing"})),
            "lab.example doesn't know that address or the model “old”. Check them in Settings › Explanations. Missing");
        assert_eq!(failure(model("chatgpt"), 429, json!({})), "OpenAI says too many requests, or the account is out of credit.");
    }
}
