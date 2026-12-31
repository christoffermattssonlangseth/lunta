//! Settings › Explanations and the reading view's Explain. Only the Rust side reads a saved key.
//! The service shown in the consent dialog must still be the one asked when the reader agrees.

use crate::{err, settings, tokenvault::KeyringVault, AppState, R, Selection};
use lunta_core::cloud_model::{cloud_model_problem, CloudModel};
use lunta_core::drive::SecretVault;
use lunta_core::model::Annotation;
use serde::{Deserialize, Serialize};
use tauri::{async_runtime::spawn_blocking, State};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    provider: String,
    chatgpt_model: String,
    custom_name: String,
    custom_url: String,
    custom_model: String,
    custom_format: String,
    about_me: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            provider: "claude".into(), chatgpt_model: String::new(), custom_name: String::new(),
            custom_url: String::new(), custom_model: String::new(), custom_format: "openai".into(), about_me: String::new(),
        }
    }
}

impl Preferences {
    fn model(&self) -> CloudModel {
        CloudModel {
            provider: self.provider.clone(), api_key: String::new(),
            model: match self.provider.as_str() {
                "chatgpt" => self.chatgpt_model.clone(),
                "custom" => self.custom_model.clone(),
                _ => String::new(),
            },
            url: self.custom_url.clone(), format: self.custom_format.clone(), name: self.custom_name.clone(),
        }
    }

    fn service(&self) -> Option<String> {
        match self.provider.as_str() {
            "claude" | "chatgpt" => Some(self.provider.clone()),
            "custom" => Some(format!("custom {}", self.model().custom_origin()?)),
            _ => None,
        }
    }
}

#[tauri::command]
pub async fn explanation_settings(state: State<'_, AppState>) -> R<Preferences> {
    Ok(state.settings.lock().unwrap().explanations.clone())
}

/// None keeps the existing key. An explicitly empty key removes it.
#[tauri::command]
pub async fn save_explanation_settings(state: State<'_, AppState>, prefs: Preferences, key: Option<String>, forget: bool) -> R<()> {
    let service = prefs.service().ok_or("Use an HTTPS API address, or HTTP on this computer or a local network.")?;
    if prefs.provider == "custom" {
        if let Some(why) = cloud_model_problem(prefs.model()) { return Err(why); }
    }
    if let Some(key) = key {
        let vault = KeyringVault::explanation(&service);
        let error = spawn_blocking(move || {
            let key = key.trim();
            if key.is_empty() { vault.delete() } else { vault.write(key.into()) }
        }).await.map_err(err)?;
        if error.is_some() {
            return Err("Couldn't update the API key. Check that the system's secret store is available and unlocked.".into());
        }
    }
    let mut s = state.settings.lock().unwrap();
    let mut next = s.clone();
    next.explanations = prefs;
    if forget { next.explain_consent.remove(&service); }
    settings::save(&state.config_dir, &next).map_err(err)?;
    *s = next;
    Ok(())
}

#[derive(Serialize)]
pub struct Status {
    service: String,
    name: String,
    recipient: String,
    saved: bool,
    unavailable: bool,
    problem: Option<String>,
    consent: Option<bool>,
    has_choices: bool,
}

/// In Settings, check the selected service as edited. In the reader, always use the saved one.
#[tauri::command]
pub async fn explanation_status(state: State<'_, AppState>, prefs: Option<Preferences>, paper: Option<String>) -> R<Status> {
    let (prefs, service, consent, has_choices) = {
        let s = state.settings.lock().unwrap();
        let prefs = prefs.unwrap_or_else(|| s.explanations.clone());
        let service = prefs.service().unwrap_or_default();
        let choices = s.explain_consent.get(&service);
        let consent = choices.and_then(|m| m.get(paper.as_ref()?)).copied();
        (prefs, service, consent, choices.is_some())
    };
    spawn_blocking(move || {
        let mut model = prefs.model();
        let mut unavailable = false;
        if !service.is_empty() {
            let key = KeyringVault::explanation(&service).read();
            unavailable = key.error.is_some();
            model.api_key = key.value.unwrap_or_default();
        }
        let recipient = match prefs.provider.as_str() {
            "claude" => "Anthropic".into(),
            "chatgpt" => "OpenAI".into(),
            _ => model.custom_origin().unwrap_or_default(),
        };
        let name = model.display_name().into();
        let saved = !model.api_key.is_empty();
        Status { service, name, recipient, saved, unavailable, problem: cloud_model_problem(model), consent, has_choices }
    }).await.map_err(err)
}

fn check_service(prefs: &Preferences, service: &str) -> R<()> {
    if prefs.service().as_deref() != Some(service) {
        return Err("The service for explanations changed. Select the passage again.".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn set_explanation_consent(state: State<'_, AppState>, paper: String, service: String, allow: bool) -> R<()> {
    let mut s = state.settings.lock().unwrap();
    check_service(&s.explanations, &service)?;
    let mut next = s.clone();
    next.explain_consent.entry(service).or_default().insert(paper, allow);
    settings::save(&state.config_dir, &next).map_err(err)?;
    *s = next;
    Ok(())
}

fn permitted(s: &settings::Settings, paper: &str, service: &str) -> R<Preferences> {
    check_service(&s.explanations, service)?;
    if s.explain_consent.get(service).and_then(|m| m.get(paper)) != Some(&true) {
        return Err("This paper hasn't been shared with that service.".into());
    }
    Ok(s.explanations.clone())
}

#[tauri::command]
pub async fn explain_passage(state: State<'_, AppState>, paper: String, selection: Selection, equation: String, service: String) -> R<Annotation> {
    let lib = state.lib()?;
    let prefs = permitted(&state.settings.lock().unwrap(), &paper, &service)?;
    spawn_blocking(move || {
        let mut model = prefs.model();
        model.api_key = KeyringVault::explanation(&service).read().value.unwrap_or_default();
        lib.explain_passage(paper, selection.quote, selection.start.max(0) as u64, selection.prefix, selection.suffix,
            prefs.about_me, equation, model).map_err(err)
    }).await.map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_belongs_to_one_paper_and_service() {
        let mut s = settings::Settings::default();
        assert!(permitted(&s, "a", "claude").is_err());
        s.explain_consent.entry("claude".into()).or_default().insert("a".into(), true);
        assert!(permitted(&s, "a", "claude").is_ok());
        assert!(permitted(&s, "b", "claude").is_err());
        s.explanations.provider = "chatgpt".into();
        assert!(permitted(&s, "a", "claude").is_err());
        assert!(permitted(&s, "a", "chatgpt").is_err());
        s.explanations.provider = "custom".into();
        s.explanations.custom_url = "https://Lab.example:8000/v1".into();
        let service = s.explanations.service().unwrap();
        s.explain_consent.entry(service.clone()).or_default().insert("a".into(), false);
        assert!(permitted(&s, "a", &service).is_err());
        s.explain_consent.get_mut(&service).unwrap().insert("a".into(), true);
        s.explanations.custom_url = "https://lab.example:8000/v2".into();
        assert!(permitted(&s, "a", &service).is_ok());
        s.explanations.custom_url = "https://lab.example:8001/v2".into();
        assert!(permitted(&s, "a", &service).is_err());
        assert!(permitted(&s, "a", &s.explanations.service().unwrap()).is_err());
        assert!(!serde_json::to_string(&s).unwrap().contains("api_key"));
    }
}
