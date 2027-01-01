//! Generic OpenAI-compatible provider: one custom base URL + API key
//! + model covers OpenRouter, DeepSeek, Vercel AI Gateway,
//! TrustedRouter, Groq, xAI, and the user's own server (Ollama,
//! LM Studio, vLLM, anything speaking `/chat/completions` + `/models`).
//!
//! Honest rules, same as the other providers: "connected" only after a
//! real tiny call answered; real HTTP status + provider message on
//! failure; the key lives only in [`super::secret_store`], the
//! non-secret base URL + model in `custom-provider.json` next to the
//! app config. Nothing here logs or shows the key back.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::secret_store::KEY_CUSTOM_API;
use super::SecretStore;

/// Non-secret custom-provider settings (base URL + model). The API
/// key itself is never in this file.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomSettings {
    pub base_url: String,
    pub model: String,
    pub enabled: bool,
}

impl CustomSettings {
    pub fn is_local(&self) -> bool {
        is_local_base(&self.base_url)
    }
    /// Display name detected from the base URL ("OpenRouter", ...).
    pub fn provider_name(&self) -> String {
        detect_provider(&self.base_url, "").name
    }
}

pub fn settings_path() -> PathBuf {
    super::app_config_dir().join("custom-provider.json")
}

pub fn load_settings() -> Option<CustomSettings> {
    load_settings_at(&settings_path()).or_else(settings_from_config)
}

pub fn load_settings_at(path: &std::path::Path) -> Option<CustomSettings> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    settings_from_json(&v)
}

fn settings_from_json(v: &serde_json::Value) -> Option<CustomSettings> {
    let base = v["baseUrl"]
        .as_str()
        .or_else(|| v["base_url"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let model = v["model"].as_str().unwrap_or("").trim().to_string();
    if base.is_empty() && model.is_empty() {
        return None;
    }
    Some(CustomSettings {
        base_url: base,
        model,
        enabled: v["enabled"].as_bool().unwrap_or(true),
    })
}

/// Defensive fallback: a settings UI may also write the custom
/// provider into the core `config.json` extra keys
/// (`customProvider: {baseUrl, model, enabled}` or flat
/// `customBaseUrl` / `customModel`). Either source works; the
/// dedicated file wins when both exist.
fn settings_from_config() -> Option<CustomSettings> {
    let cfg = super::config_json()?;
    if let Some(obj) = cfg.get("customProvider").or_else(|| cfg.get("custom_provider")) {
        if let Some(s) = settings_from_json(obj) {
            return Some(s);
        }
    }
    let base = cfg["customBaseUrl"].as_str().unwrap_or("").trim().to_string();
    let model = cfg["customModel"].as_str().unwrap_or("").trim().to_string();
    if base.is_empty() && model.is_empty() {
        None
    } else {
        Some(CustomSettings { base_url: base, model, enabled: true })
    }
}

pub fn save_settings(settings: &CustomSettings) -> Result<(), String> {
    save_settings_at(&settings_path(), settings)
}

pub fn save_settings_at(path: &std::path::Path, settings: &CustomSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| "Could not create the settings folder.".to_string())?;
    }
    let body = serde_json::json!({
        "baseUrl": settings.base_url,
        "model": settings.model,
        "enabled": settings.enabled,
    });
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&body).unwrap_or_default())
        .map_err(|_| "Could not save the custom provider settings.".to_string())?;
    std::fs::rename(&tmp, path)
        .map_err(|_| "Could not save the custom provider settings.".to_string())
}

pub fn clear_settings() {
    let _ = std::fs::remove_file(settings_path());
}

// ---------------------------------------------------------------------------
// Detection: provider name + canonical base URL from whatever the user
// pasted (base URL, key, or both).
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct DetectedProvider {
    pub name: String,
    /// Canonical base URL (no trailing slash), e.g.
    /// `https://openrouter.ai/api/v1`.
    pub base_url: String,
    pub local: bool,
    /// Plain-English note about how this was worked out / what to
    /// check. Empty when the base URL said it all.
    pub note: String,
}

/// Known hosts -> (display name, canonical base URL).
fn known_host(host: &str) -> Option<(&'static str, &'static str)> {
    Some(match host {
        "openrouter.ai" | "www.openrouter.ai" => {
            ("OpenRouter", "https://openrouter.ai/api/v1")
        }
        "api.deepseek.com" => ("DeepSeek", "https://api.deepseek.com/v1"),
        "ai-gateway.vercel.sh" => ("Vercel AI Gateway", "https://ai-gateway.vercel.sh/v1"),
        "api.trustedrouter.com" | "trustedrouter.com" => {
            ("TrustedRouter", "https://api.trustedrouter.com/v1")
        }
        "api.openai.com" => ("OpenAI", "https://api.openai.com/v1"),
        "api.anthropic.com" => ("Claude (OpenAI-compatible)", "https://api.anthropic.com/v1"),
        "generativelanguage.googleapis.com" => (
            "Gemini (OpenAI-compatible)",
            "https://generativelanguage.googleapis.com/v1beta/openai",
        ),
        "api.groq.com" => ("Groq", "https://api.groq.com/openai/v1"),
        "api.x.ai" => ("xAI", "https://api.x.ai/v1"),
        "api.mistral.ai" => ("Mistral", "https://api.mistral.ai/v1"),
        "api.together.xyz" => ("Together", "https://api.together.xyz/v1"),
        "api.fireworks.ai" => ("Fireworks", "https://api.fireworks.ai/inference/v1"),
        _ => return None,
    })
}

/// Host part of a URL-ish string, lowercased, without port/brackets.
pub fn host_of(url: &str) -> String {
    let rest = url
        .trim()
        .split("://")
        .last()
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let rest = rest.rsplit('@').next().unwrap_or(rest);
    if let Some(end) = rest.find(']') {
        // [::1]:11434
        return rest[..=end].trim_matches(['[', ']']).to_ascii_lowercase();
    }
    rest.split(':').next().unwrap_or("").to_ascii_lowercase()
}

fn port_of(url: &str) -> Option<u16> {
    let rest = url.trim().split("://").last().unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let after_host = if authority.starts_with('[') {
        authority.split(']').nth(1).unwrap_or("")
    } else {
        authority.split_once(':').map(|(_, p)| p).unwrap_or("")
    };
    after_host.trim_start_matches(':').parse().ok()
}

/// True only for loopback servers: data never leaves this PC, so
/// these stay allowed in private mode. A LAN address is the user's
/// own server but the data still leaves the PC, so it does not count.
pub fn is_local_base(url: &str) -> bool {
    let host = host_of(url);
    host == "localhost"
        || host == "::1"
        || host == "0.0.0.0"
        || host.starts_with("127.")
}

/// Clean up whatever the user pasted into a base URL: adds the scheme,
/// drops a trailing `/chat/completions` or `/models`, fills in the
/// well-known path for known providers and bare hosts.
pub fn normalize_base_url(input: &str) -> Result<String, String> {
    let raw = input.trim().trim_end_matches('/');
    if raw.is_empty() {
        return Err("Paste the provider address (base URL) first.".into());
    }
    if raw.contains(char::is_whitespace) {
        return Err("That address has spaces in it. Copy it again with no spaces.".into());
    }
    let host = host_of(raw);
    if host.is_empty() || (!host.contains('.') && !is_local_base(raw)) {
        return Err(format!(
            "\"{raw}\" does not look like a provider address. It should look like https://openrouter.ai/api/v1 or http://localhost:11434/v1."
        ));
    }
    // Credentials inside the URL would end up in logs/history; the key
    // belongs in the key field.
    let authority = raw
        .split("://")
        .last()
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if authority.contains('@') {
        return Err(
            "That address contains a username or password. Paste only the address, and put the key in the key field."
                .into(),
        );
    }
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else if is_local_base(raw) {
        format!("http://{raw}")
    } else {
        format!("https://{raw}")
    };
    if !(with_scheme.starts_with("https://") || with_scheme.starts_with("http://")) {
        return Err("The address must start with https:// (or http:// for a server on this PC).".into());
    }
    if with_scheme.starts_with("http://") && !is_local_base(&with_scheme) {
        return Err(
            "That address is http://, which would send your key and screen without encryption. Use the https:// address, or a server on this PC (localhost)."
                .into(),
        );
    }
    // Drop query/fragment, then endpoint suffixes users often paste.
    let mut url = with_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .to_string();
    for suffix in ["/chat/completions", "/completions", "/models"] {
        if let Some(stripped) = url.strip_suffix(suffix) {
            url = stripped.trim_end_matches('/').to_string();
        }
    }
    // Path after scheme://authority.
    let path = url
        .splitn(2, "://")
        .nth(1)
        .and_then(|rest| rest.split_once('/').map(|(_, p)| p.to_string()))
        .unwrap_or_default();
    if path.is_empty() || path == "api" {
        if let Some((_, canonical)) = known_host(&host) {
            return Ok(canonical.to_string());
        }
        // Bare host (own server, Ollama/LM Studio/vLLM): the
        // OpenAI-compatible root is /v1 on all of them.
        return Ok(format!("{url}/v1"));
    }
    Ok(url)
}

/// Work out which provider this is. Base URL wins; otherwise the key
/// prefix decides where it can. A bare `sk-...` key is genuinely
/// ambiguous (OpenAI and DeepSeek both use it) — we say so instead of
/// guessing silently.
pub fn detect_provider(base_input: &str, key: &str) -> DetectedProvider {
    let key = key.trim();
    if !base_input.trim().is_empty() {
        if let Ok(base) = normalize_base_url(base_input) {
            let host = host_of(&base);
            if let Some((name, _)) = known_host(&host) {
                return DetectedProvider {
                    name: name.to_string(),
                    local: is_local_base(&base),
                    base_url: base,
                    note: String::new(),
                };
            }
            if is_local_base(&base) {
                let name = match port_of(&base) {
                    Some(11434) => "Ollama (this PC)",
                    Some(1234) => "LM Studio (this PC)",
                    Some(8000) => "Local server (this PC, vLLM-style)",
                    _ => "Local server (this PC)",
                };
                return DetectedProvider {
                    name: name.to_string(),
                    local: true,
                    base_url: base,
                    note: String::new(),
                };
            }
            return DetectedProvider {
                name: "Custom provider".to_string(),
                local: false,
                base_url: base,
                note: String::new(),
            };
        }
        // Unusable base: fall through to key detection; the caller
        // surfaces the normalize error when it tries to connect.
    }
    let (name, base, note): (&str, &str, &str) = if key.starts_with("sk-or-") {
        ("OpenRouter", "https://openrouter.ai/api/v1", "Recognized from the key (sk-or-...).")
    } else if key.starts_with("sk-ant-") {
        (
            "Claude (OpenAI-compatible)",
            "https://api.anthropic.com/v1",
            "Recognized from the key (sk-ant-...). Claude key, further down, is the direct way; this also works.",
        )
    } else if key.starts_with("gsk_") {
        ("Groq", "https://api.groq.com/openai/v1", "Recognized from the key (gsk_...).")
    } else if key.starts_with("xai-") {
        ("xAI", "https://api.x.ai/v1", "Recognized from the key (xai-...).")
    } else if key.starts_with("AIza") {
        (
            "Gemini (OpenAI-compatible)",
            "https://generativelanguage.googleapis.com/v1beta/openai",
            "Recognized from the key (AIza...). Gemini, further up, is the direct way; this also works.",
        )
    } else if key.starts_with("sk-proj-") || key.starts_with("sk-svcacct-") {
        ("OpenAI", "https://api.openai.com/v1", "Recognized from the key.")
    } else if key.starts_with("sk-") {
        (
            "OpenAI",
            "https://api.openai.com/v1",
            "This key shape (sk-...) is used by both OpenAI and DeepSeek, so it cannot be told apart from the key alone. If it is a DeepSeek key, paste https://api.deepseek.com/v1 as the address.",
        )
    } else if key.is_empty() {
        (
            "Ollama (this PC)",
            "http://localhost:11434/v1",
            "No address and no key given, so this assumes Ollama running on this PC. Paste an address for anything else.",
        )
    } else {
        (
            "Custom provider",
            "",
            "Could not tell the provider from this key. Paste the provider address (base URL) as well.",
        )
    };
    DetectedProvider {
        name: name.to_string(),
        local: is_local_base(base),
        base_url: base.to_string(),
        note: note.to_string(),
    }
}

// ---------------------------------------------------------------------------
// /models + /chat/completions
// ---------------------------------------------------------------------------

fn auth_headers(
    req: ureq::Request,
    detected: &DetectedProvider,
    key: &str,
) -> ureq::Request {
    let mut req = req;
    if !key.trim().is_empty() {
        req = req.set("Authorization", &format!("Bearer {}", key.trim()));
    }
    if detected.name == "OpenRouter" {
        // OpenRouter asks apps to identify themselves; harmless.
        req = req
            .set("HTTP-Referer", "https://saydesk.app")
            .set("X-Title", "SayDesk");
    }
    req
}

/// Parse a `/models` answer: standard `data[].id`, plus the
/// `models[].name` shape some local servers return.
pub fn parse_models_body(v: &serde_json::Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["data", "models"] {
        if let Some(arr) = v[key].as_array() {
            for m in arr {
                if let Some(id) = m["id"].as_str().or_else(|| m["name"].as_str()) {
                    let id = id.trim().to_string();
                    if !id.is_empty() && !out.contains(&id) {
                        out.push(id);
                    }
                }
            }
        }
    }
    out
}

/// Ask the provider which models this key/server can use.
pub fn fetch_models(base_url: &str, key: &str) -> Result<Vec<String>, String> {
    let detected = detect_provider(base_url, key);
    if detected.base_url.is_empty() {
        return Err(detected.note);
    }
    let url = format!("{}/models", detected.base_url);
    let resp = super::call_with_retry(&detected.name, key, &|_| {}, || {
        auth_headers(ureq::get(&url), &detected, key)
            .timeout(Duration::from_secs(30))
            .call()
    })?;
    let v: serde_json::Value = resp
        .into_json()
        .map_err(|_| format!("{} answered, but the model list was not clear.", detected.name))?;
    let models = parse_models_body(&v);
    if models.is_empty() {
        return Err(format!(
            "{} answered, but listed no models for this key. Check the key and the address.",
            detected.name
        ));
    }
    Ok(models)
}

/// Pick a sensible default from a model list: skip embedding/audio/
/// image models, prefer small fast chat models.
pub fn pick_default_model(models: &[String]) -> Option<String> {
    let usable: Vec<&String> = models
        .iter()
        .filter(|m| {
            let l = m.to_ascii_lowercase();
            !["embed", "whisper", "tts", "dall-e", "image", "audio", "moderation", "rerank"]
                .iter()
                .any(|bad| l.contains(bad))
        })
        .collect();
    let pool: Vec<&String> = if usable.is_empty() {
        models.iter().collect()
    } else {
        usable
    };
    let score = |m: &str| -> i32 {
        let l = m.to_ascii_lowercase();
        let mut s = 0;
        for good in ["flash", "mini", "haiku", "deepseek-chat", "qwen", "llama", "sonnet", "gpt", "deepseek", "vl", "vision"] {
            if l.contains(good) {
                s += 2;
            }
        }
        for pricey in ["opus", "pro", "max", "ultra", "reasoner", "o1", "o3"] {
            if l.contains(pricey) {
                s -= 2;
            }
        }
        if l.contains(":free") {
            s += 3;
        }
        s
    };
    pool.into_iter().max_by_key(|m| score(m)).cloned()
}

/// Text out of a chat-completions answer (string content, or the
/// array-of-parts shape some providers return).
pub fn extract_chat_text(v: &serde_json::Value) -> String {
    let text = chat_text(v);
    // Some models think aloud first; only what follows is the answer.
    match text.rfind("</think>") {
        Some(end) => text[end + "</think>".len()..].trim().to_string(),
        None => text,
    }
}

fn chat_text(v: &serde_json::Value) -> String {
    let content = &v["choices"][0]["message"]["content"];
    if let Some(s) = content.as_str() {
        return s.trim().to_string();
    }
    if let Some(parts) = content.as_array() {
        let joined: Vec<&str> = parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect();
        if !joined.is_empty() {
            return joined.join("").trim().to_string();
        }
    }
    v["choices"][0]["text"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Models that said they cannot look at pictures. They get the list
/// and the words of the screen instead, without asking them twice.
static TEXT_ONLY: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

pub fn is_text_only(base_url: &str, model: &str) -> bool {
    TEXT_ONLY.lock().unwrap().contains(&format!("{base_url} {model}"))
}

/// Did this model refuse the picture (and not the request)? Then it is
/// remembered as text only.
pub fn refused_picture(base_url: &str, model: &str, error: &str) -> bool {
    let e = error.to_lowercase();
    let refused = ["400", "404", "415", "422", "500"].iter().any(|c| e.contains(&format!("error {c}")))
        && ["image", "vision", "multimodal", "multi-modal", "modalit", "content must be a string",
            "expected a string", "expected string", "unknown variant"]
            .iter()
            .any(|w| e.contains(w));
    if refused {
        TEXT_ONLY.lock().unwrap().insert(format!("{base_url} {model}"));
    }
    refused
}

/// Every provider speaks the same language with its own dialect: drop
/// or rename the setting this one complains about. False when the
/// complaint is about something else.
fn suit(body: &mut serde_json::Value, error: &str) -> bool {
    let e = error.to_lowercase();
    if !["error 400", "error 422"].iter().any(|c| e.contains(c)) {
        return false;
    }
    let Some(body) = body.as_object_mut() else { return false };
    if e.contains("max_tokens") || e.contains("max_completion_tokens") {
        if let Some(most) = body.remove("max_tokens") {
            body.insert("max_completion_tokens".into(), most);
            return true;
        }
        return body.remove("max_completion_tokens").is_some();
    }
    if e.contains("stream") && body.remove("stream").is_some() {
        return true;
    }
    (e.contains("temperature") || e.contains("unsupported") || e.contains("not supported"))
        && body.remove("temperature").is_some()
}

/// One chat-completions call. `messages` is the OpenAI shape.
pub fn chat_completion(
    base_url: &str,
    key: &str,
    model: &str,
    messages: serde_json::Value,
    max_tokens: u32,
    timeout: Duration,
) -> Result<String, String> {
    let detected = detect_provider(base_url, key);
    if detected.base_url.is_empty() {
        return Err(detected.note);
    }
    if model.trim().is_empty() {
        return Err("Pick a model first (press Show models, or type the name).".into());
    }
    let url = format!("{}/chat/completions", detected.base_url);
    let mut body = serde_json::json!({
        "model": model.trim(),
        "messages": messages,
        "temperature": 0.2,
        "max_tokens": max_tokens,
    });
    if super::listen::active() {
        body["stream"] = true.into();
    }
    let mut tries = 0;
    let resp = loop {
        let answer = super::call_with_retry(&detected.name, key, &|_| {}, || {
            auth_headers(super::web().post(&url), &detected, key)
                .timeout(timeout)
                .send_json(body.clone())
        });
        match answer {
            Err(e) if tries < 3 && suit(&mut body, &e) => tries += 1,
            other => break other?,
        }
    };
    if resp.content_type() == "text/event-stream" {
        let reader = std::io::BufReader::new(resp.into_reader());
        return super::listen::read_events(&detected.name, reader, |event| {
            event["choices"][0]["delta"]["content"].as_str().unwrap_or("").to_string()
        });
    }
    let v: serde_json::Value = resp
        .into_json()
        .map_err(|_| format!("{} answered, but the answer was not clear.", detected.name))?;
    // Some gateways return HTTP 200 with an error object inside.
    if let Some(err) = v.get("error") {
        if !err.is_null() {
            let msg = super::provider_message_from_body(&v.to_string());
            return Err(super::format_provider_error(&detected.name, 400, &msg, key));
        }
    }
    Ok(extract_chat_text(&v))
}

#[derive(Clone, Debug)]
pub struct TestOutcome {
    pub provider_name: String,
    pub base_url: String,
    pub model: String,
    pub message: String,
}

/// Real connection test: list models when no model was picked, then
/// one tiny chat call. Errors carry the real status + provider
/// message (see `super::format_provider_error`).
pub fn test_custom_provider(
    base_input: &str,
    key: &str,
    model_input: &str,
    on_status: &dyn Fn(&str),
) -> Result<TestOutcome, String> {
    let key = key.trim();
    let detected = if base_input.trim().is_empty() {
        detect_provider("", key)
    } else {
        // Surface a bad address as its own clear error first.
        let base = normalize_base_url(base_input)?;
        detect_provider(&base, key)
    };
    if detected.base_url.is_empty() {
        return Err(detected.note.clone());
    }
    if !detected.local && key.is_empty() {
        return Err(format!(
            "{} needs an API key. Paste your key, or use a server on this PC (localhost) which needs none.",
            detected.name
        ));
    }
    let mut model = model_input.trim().to_string();
    if model.is_empty() {
        on_status(&format!("Asking {} which models you can use...", detected.name));
        let models = fetch_models(&detected.base_url, key)?;
        model = pick_default_model(&models).ok_or_else(|| {
            format!("{} listed no usable chat model for this key.", detected.name)
        })?;
        on_status(&format!("Testing {} with model {model}...", detected.name));
    } else {
        on_status(&format!("Testing {} ({model})...", detected.name));
    }
    let answer = chat_completion(
        &detected.base_url,
        key,
        &model,
        serde_json::json!([{ "role": "user", "content": "Reply with only: OK" }]),
        64,
        Duration::from_secs(60),
    )?;
    let mut message = if answer.is_empty() {
        format!(
            "{} accepted the key and model {model}, but answered with empty text. Some thinking models do this on tiny calls; try a real command, or pick another model.",
            detected.name
        )
    } else {
        format!("{} works. Model {model} answered: {}", detected.name, answer.chars().take(80).collect::<String>())
    };
    if !detected.note.is_empty() {
        message = format!("{message} {}", detected.note);
    }
    Ok(TestOutcome {
        provider_name: detected.name,
        base_url: detected.base_url,
        model,
        message,
    })
}

/// Optional vision probe: one tiny image. Never gates saving — a
/// text-only model (e.g. DeepSeek chat) is still a fine planner; it
/// just cannot look at the screen.
pub fn probe_vision(base_url: &str, key: &str, model: &str) -> Result<String, String> {
    // 1x1 transparent PNG.
    const PNG_1PX: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=";
    let answer = chat_completion(
        base_url,
        key,
        model,
        serde_json::json!([{
            "role": "user",
            "content": [
                { "type": "text", "text": "Reply with only: OK" },
                { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{PNG_1PX}") } }
            ]
        }]),
        64,
        Duration::from_secs(60),
    )?;
    Ok(if answer.is_empty() {
        format!("Model {model} accepted a screenshot but answered empty; vision may be weak.")
    } else {
        format!("Model {model} can see screenshots.")
    })
}

/// Test, and only on success save settings + key. A failed test
/// changes nothing that was saved before.
pub fn connect_custom_provider(
    secrets: &Arc<dyn SecretStore>,
    base_input: &str,
    key: &str,
    model_input: &str,
    on_status: &dyn Fn(&str),
) -> Result<TestOutcome, String> {
    let outcome = test_custom_provider(base_input, key, model_input, on_status)?;
    save_settings(&CustomSettings {
        base_url: outcome.base_url.clone(),
        model: outcome.model.clone(),
        enabled: true,
    })?;
    if key.trim().is_empty() {
        let _ = secrets.delete(KEY_CUSTOM_API);
    } else {
        secrets.set(KEY_CUSTOM_API, key.trim())?;
    }
    Ok(outcome)
}

pub fn disconnect_custom_provider(secrets: &Arc<dyn SecretStore>) -> Result<(), String> {
    clear_settings();
    secrets.delete(KEY_CUSTOM_API)
}

/// What brain routing needs: saved settings + key, only when the
/// provider is actually usable (cloud needs a key; local may not).
pub fn connected_custom(secrets: &Arc<dyn SecretStore>) -> Option<(CustomSettings, String)> {
    let settings = load_settings()?;
    if !settings.enabled || settings.base_url.trim().is_empty() || settings.model.trim().is_empty() {
        return None;
    }
    let key = secrets.get(KEY_CUSTOM_API).unwrap_or_default();
    if !settings.is_local() && key.trim().is_empty() {
        return None;
    }
    Some((settings, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_fills_known_and_bare_hosts() {
        assert_eq!(normalize_base_url("openrouter.ai").unwrap(), "https://openrouter.ai/api/v1");
        assert_eq!(
            normalize_base_url("https://api.deepseek.com/chat/completions").unwrap(),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://ai-gateway.vercel.sh/v1/").unwrap(),
            "https://ai-gateway.vercel.sh/v1"
        );
        assert_eq!(
            normalize_base_url("localhost:11434").unwrap(),
            "http://localhost:11434/v1"
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:1234/v1/models").unwrap(),
            "http://127.0.0.1:1234/v1"
        );
        assert_eq!(
            normalize_base_url("https://my-server.example.com").unwrap(),
            "https://my-server.example.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://example.com/custom/path").unwrap(),
            "https://example.com/custom/path"
        );
    }

    #[test]
    fn normalize_rejects_unsafe_or_broken() {
        assert!(normalize_base_url("").is_err());
        assert!(normalize_base_url("not a url").is_err());
        assert!(normalize_base_url("http://api.example.com/v1").is_err(), "plain http cloud refused");
        assert!(normalize_base_url("https://user:pass@api.example.com/v1").is_err());
    }

    #[test]
    fn detect_from_key_prefix_and_base() {
        assert_eq!(detect_provider("", "sk-or-abc").name, "OpenRouter");
        assert_eq!(detect_provider("", "gsk_abc").name, "Groq");
        let amb = detect_provider("", "sk-abc");
        assert!(amb.note.contains("DeepSeek"), "ambiguity said out loud: {}", amb.note);
        // Base URL beats an ambiguous key.
        let ds = detect_provider("https://api.deepseek.com", "sk-abc");
        assert_eq!(ds.name, "DeepSeek");
        assert_eq!(ds.base_url, "https://api.deepseek.com/v1");
        let local = detect_provider("http://localhost:1234/v1", "");
        assert!(local.local && local.name.contains("LM Studio"));
        assert!(detect_provider("", "whatever").base_url.is_empty());
    }

    #[test]
    fn local_means_loopback_only() {
        assert!(is_local_base("http://localhost:11434/v1"));
        assert!(is_local_base("http://127.0.0.1:8000/v1"));
        assert!(is_local_base("http://[::1]:11434/v1"));
        assert!(!is_local_base("http://192.168.1.50:11434/v1"), "LAN is not on-PC");
        assert!(!is_local_base("https://openrouter.ai/api/v1"));
    }

    #[test]
    fn models_and_chat_shapes_parse() {
        let v = serde_json::json!({"data":[{"id":"a"},{"id":"b"},{"id":"a"}]});
        assert_eq!(parse_models_body(&v), vec!["a", "b"]);
        let v = serde_json::json!({"models":[{"name":"qwen2.5vl:3b"}]});
        assert_eq!(parse_models_body(&v), vec!["qwen2.5vl:3b"]);
        let v = serde_json::json!({"choices":[{"message":{"content":" OK "}}]});
        assert_eq!(extract_chat_text(&v), "OK");
        let v = serde_json::json!({"choices":[{"message":{"content":[{"type":"text","text":"O"},{"type":"text","text":"K"}]}}]});
        assert_eq!(extract_chat_text(&v), "OK");
    }

    #[test]
    fn default_model_skips_embeddings_and_pricey() {
        let models = vec![
            "text-embedding-3-small".to_string(),
            "some/opus-max".to_string(),
            "deepseek/deepseek-chat".to_string(),
        ];
        assert_eq!(pick_default_model(&models).as_deref(), Some("deepseek/deepseek-chat"));
    }

    #[test]
    fn settings_roundtrip_at_path() {
        let dir = std::env::temp_dir().join(format!("saydesk-custom-{}", std::process::id()));
        let path = dir.join("custom-provider.json");
        let s = CustomSettings {
            base_url: "https://openrouter.ai/api/v1".into(),
            model: "deepseek/deepseek-chat".into(),
            enabled: true,
        };
        save_settings_at(&path, &s).unwrap();
        assert_eq!(load_settings_at(&path), Some(s));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use std::io::{Read, Write};

    /// Minimal OpenAI-compatible server on loopback: /v1/models and
    /// /v1/chat/completions, checking the Authorization header.
    fn mock_server() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let Ok(mut stream) = stream else { continue };
                // Read the whole request: the body can arrive after
                // the headers, and closing early resets the client.
                let mut raw = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    raw.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&raw).to_lowercase();
                    let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                        let want = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        body.len() >= want
                    });
                    if n == 0 || done {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&raw).to_string();
                let body = if req.contains("/models") {
                    r#"{"data":[{"id":"text-embedding-x"},{"id":"mock-chat-1"}]}"#
                } else if req.contains("Bearer test-key") {
                    r#"{"choices":[{"message":{"content":"OK"}}]}"#
                } else {
                    r#"{"error":{"message":"bad key"}}"#
                };
                let status = if body.contains("bad key") { "401 Unauthorized" } else { "200 OK" };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        format!("http://{addr}/v1")
    }

    /// The words real providers use when a setting does not suit them.
    #[test]
    fn a_request_is_made_to_suit_the_provider() {
        let mut body = serde_json::json!({"max_tokens": 9, "temperature": 0.2});
        assert!(suit(&mut body, "OpenAI error 400: Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead."));
        assert_eq!(body["max_completion_tokens"], 9);
        assert!(suit(&mut body, "OpenAI error 400: Unsupported value: 'temperature' does not support 0.2 with this model."));
        assert!(body.get("temperature").is_none());
        assert!(!suit(&mut body, "Groq error 401: Invalid API Key"));
        assert!(!suit(&mut body, "Groq error 400: messages is too long"));
    }

    #[test]
    fn a_model_that_cannot_see_is_told_in_words() {
        for (model, error) in [
            ("a", "DeepSeek error 400: Failed to deserialize the JSON body into the target type: messages[1]: unknown variant `image_url`, expected `text`"),
            ("b", "OpenRouter error 404: No endpoints found that support image input"),
            ("c", "Groq error 400: messages[1].content must be a string"),
        ] {
            assert!(!is_text_only("base", model));
            assert!(refused_picture("base", model, error), "{error}");
            assert!(is_text_only("base", model));
        }
        let busy = super::super::format_provider_error("X", 404, "{}", "");
        assert!(!refused_picture("base", "d", &busy));
        assert!(!refused_picture("base", "d", &super::super::format_provider_error("X", 500, "{}", "")));
        assert!(!refused_picture("base", "d", &super::super::format_provider_error("X", 400, "{}", "")));
    }

    #[test]
    fn thinking_aloud_is_not_the_answer() {
        let v = serde_json::json!({"choices":[{"message":{"content":"<think>{maybe}</think>\n{\"action\":\"done\"}"}}]});
        assert_eq!(extract_chat_text(&v), "{\"action\":\"done\"}");
    }

    #[test]
    fn fetch_models_and_test_call_over_real_http() {
        let base = mock_server();
        let models = fetch_models(&base, "test-key").unwrap();
        assert_eq!(models, vec!["text-embedding-x", "mock-chat-1"]);

        // No model picked: list + pick + tiny call.
        let outcome = test_custom_provider(&base, "test-key", "", &|_| {}).unwrap();
        assert_eq!(outcome.model, "mock-chat-1");
        assert!(outcome.message.contains("works"), "{}", outcome.message);

        // Wrong key: real status + provider message, key not echoed.
        let err = test_custom_provider(&base, "wrong-key-123", "mock-chat-1", &|_| {})
            .unwrap_err();
        assert!(err.contains("401"), "{err}");
        assert!(err.contains("bad key"), "{err}");
        assert!(!err.contains("wrong-key-123"), "key leaked: {err}");
    }
}
