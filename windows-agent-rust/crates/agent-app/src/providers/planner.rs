//! Provider step-planners for the agent-loop brain.
//!
//! Core (`agent-core`) owns the loop: goal -> vision -> one action ->
//! verify, with clarification questions and recipes. This crate owns
//! the provider calls. Each planner implements the local
//! [`StepPlanner`] trait, which mirrors core's `ProviderPlanner`
//! (plan + locate); with the `core` cargo feature enabled they also
//! implement `agent_core::ProviderPlanner` directly.
//!
//! Routing is strongest-first: ChatGPT plan, Claude Code, Claude API,
//! OpenAI API, custom OpenAI-compatible provider (OpenRouter/
//! DeepSeek/Vercel/own server), Gemini free, agy, local Ollama, none.
//! Private mode (`super::private_mode`) skips every cloud brain and
//! keeps only loopback local models. The GUI brain line
//! says honestly which one is active and how strong it is.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;

use super::secret_store::{KEY_CLAUDE, KEY_GEMINI, KEY_OPENAI};
use super::SecretStore;

#[derive(Clone, Debug)]
pub struct PlanStep {
    pub command: String,
    pub params: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug)]
pub enum BrainOutcome {
    Plan {
        steps: Vec<PlanStep>,
        message: String,
    },
    /// Understood, but cannot do it. Message shown to the user.
    Cannot {
        message: String,
    },
    /// Needs one clarification answer before acting.
    Question {
        question: String,
    },
    /// Real provider error (status + provider message + fix hint).
    Error(String),
}

#[derive(Clone, Debug)]
pub struct Located {
    pub x1000: f64,
    pub y1000: f64,
    pub confidence: f64,
    pub description: String,
}

/// Screenshot handed to vision-capable planners (already masked by core).
pub struct Screenshot {
    pub bytes: Vec<u8>,
    pub format: String, // "jpeg" | "png"
}

pub trait StepPlanner: Send + Sync {
    fn name(&self) -> &str;
    /// Honest strength note for the GUI brain line.
    fn strength_note(&self) -> &str;
    /// Plan the next step(s) for a goal. `context` carries what the
    /// loop already did and saw, so the planner can verify and adapt.
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome;
    fn locate(&self, _target: &str, _shot: &Screenshot) -> Result<Option<Located>, String> {
        Err(format!(
            "{} cannot look at the screen. Connect Gemini for vision.",
            self.name()
        ))
    }
}


pub const BRAIN_SYSTEM_PROMPT: &str = "\
You are the brain of SayDesk. You control a Windows PC one step \
at a time and verify from the screen after each step.\n\
Accept any language, including mixed Bangla and English voice input. Preserve quoted text, \
names, numbers and dependencies. Follow the complete request in order. Apply later corrections, \
do not repeat a step, and never invent an omitted target. If the goal is truly unclear, ask ONE \
short clarification question instead of guessing.\n\
Reply with ONLY one JSON object, no other text:\n\
{\"steps\":[{\"command\":\"open_app\",\"params\":{\"name\":\"chrome\"}}],\"message\":\"short plain reply\"}\n\
or {\"question\":\"one short question\"} when you must ask first,\n\
or {\"cannot\":\"short plain reason\"} when it cannot be done.\n\
Use only these commands: open_app(name), open_folder(path), \
search_file(query), send_file(query: a file of the PC to the phone), screenshot, volume(action,level), sleep, lock, \
close_app(name), clipboard_set(text), clipboard_get, open_url(url), \
system_info, mouse_move(x,y), mouse_click(button,x,y,double), \
mouse_scroll(amount,axis), vision_click(target), type_text(text), \
key_press(keys), stop, empty_recycle_bin, disk_space, battery_status, \
restart_pc, shutdown_pc, show_desktop, open_task_manager, \
open_settings, brightness(action,level), media_control(action), \
create_folder(name), empty_temp_files, wifi_status, wifi_control(action), \
dark_mode(action), zip_path(path), rename_path(path,newName).\n\
Housekeeping (empty_recycle_bin, empty_temp_files, restart_pc, \
shutdown_pc, lock, sleep) always asks the user yes/no on screen first; \
that is fine, still plan it. Prefer the fewest steps. One action per \
step. Never invent a command that is not in the list.\
NEVER GIVE UP WHILE A WAY EXISTS: never say sorry/can't while any way \
exists. No direct tool means do it the human way: look at the screen, \
vision-click buttons and menus, type, and verify each step like a \
person at the PC. If one route fails, try another route. Refuse only \
when truly impossible (for example unlocking a locked PC) or unsafe \
without confirmation. Destructive actions: ask once, then execute \
after yes without asking again.";

fn user_prompt(goal: &str, context: &str) -> String {
    if context.trim().is_empty() {
        format!("Goal: {goal}")
    } else {
        format!("Goal: {goal}\n\nWhat already happened:\n{context}\n\nPlan the next step.")
    }
}

/// Parse a planner reply into a BrainOutcome. Tolerant of code fences
/// and extra words around the JSON object.
pub fn parse_brain_reply(text: &str) -> BrainOutcome {
    let start = text.find('{');
    let end = text.rfind('}');
    let (Some(start), Some(end)) = (start, end) else {
        return BrainOutcome::Cannot {
            message: text.trim().chars().take(300).collect(),
        };
    };
    if end < start {
        return BrainOutcome::Cannot {
            message: "The AI answer was not clear. Please say it again.".into(),
        };
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text[start..=end]) else {
        return BrainOutcome::Cannot {
            message: "The AI answer was not clear. Please say it again.".into(),
        };
    };
    if let Some(q) = v["question"].as_str() {
        if !q.trim().is_empty() {
            return BrainOutcome::Question {
                question: q.trim().to_string(),
            };
        }
    }
    if let Some(c) = v["cannot"].as_str() {
        if !c.trim().is_empty() {
            return BrainOutcome::Cannot {
                message: c.trim().to_string(),
            };
        }
    }
    let steps: Vec<PlanStep> = v["steps"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let command = s["command"].as_str()?.to_string();
                    let params = s["params"]
                        .as_object()
                        .cloned()
                        .unwrap_or_default();
                    Some(PlanStep { command, params })
                })
                .collect()
        })
        .unwrap_or_default();
    if steps.is_empty() {
        return BrainOutcome::Cannot {
            message: v["message"]
                .as_str()
                .unwrap_or("I could not plan that. Please say it another way.")
                .to_string(),
        };
    }
    BrainOutcome::Plan {
        steps,
        message: v["message"].as_str().unwrap_or("").to_string(),
    }
}

// ---------------------------------------------------------------------------
// Gemini (free key): primary planner model, fallback/vision model.
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct GeminiPlanner {
    pub api_key: String,
}

/// Which models to ask, in order. Each has its own load and its own
/// free limit, so when one is busy the next one often answers.
fn gemini_models() -> &'static [&'static str] {
    use super::{GEMINI_FALLBACK_MODEL, GEMINI_PRIMARY_MODEL, GEMINI_THIRD_MODEL};
    // The small one answers in two or three seconds and points just as
    // exactly; the bigger ones are often overloaded for free users.
    &[GEMINI_PRIMARY_MODEL, GEMINI_FALLBACK_MODEL, GEMINI_THIRD_MODEL]
}

/// Models that did not answer, and when. A job takes many steps, and
/// each one would wait for the same busy model again.
type Busy = std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>;
static BUSY: std::sync::LazyLock<Busy> = std::sync::LazyLock::new(Default::default);
const BUSY_FOR: Duration = Duration::from_secs(180);
/// A model under load holds the line for a minute and then says no.
const MODEL_WAIT: Duration = Duration::from_secs(12);

/// Ask one model after the other, those that were busy just now last.
/// Once more after a pause when all of them said no quickly.
fn first_that_answers(
    models: &[&str],
    busy: &Busy,
    pause: Duration,
    mut ask: impl FnMut(&str) -> Result<String, String>,
) -> Result<String, String> {
    let mut models = models.to_vec();
    {
        let busy = busy.lock().unwrap();
        models.sort_by_key(|m| busy.get(*m).is_some_and(|since| since.elapsed() < BUSY_FOR));
    }
    let began = std::time::Instant::now();
    let mut last = String::new();
    for round in 0..2 {
        if round > 0 {
            if began.elapsed() > MODEL_WAIT {
                break;
            }
            std::thread::sleep(pause);
        }
        for model in &models {
            match ask(model) {
                Ok(text) => {
                    busy.lock().unwrap().remove(*model);
                    return Ok(text);
                }
                Err(e)
                    if e.contains("Could not reach")
                        || e.contains("stopped early")
                        || ["429", "500", "503", "404"]
                            .iter()
                            .any(|c| e.contains(&format!("error {c}"))) =>
                {
                    busy.lock().unwrap().insert(model.to_string(), std::time::Instant::now());
                    last = e
                }
                Err(e) => return Err(e),
            }
        }
    }
    Err(last)
}

impl GeminiPlanner {
    fn generate(&self, prompt: &str, shot: Option<&Screenshot>) -> Result<String, String> {
        self.generate_system(BRAIN_SYSTEM_PROMPT, prompt, shot)
    }

    fn generate_system(
        &self,
        system: &str,
        prompt: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        let mut parts = vec![serde_json::json!({ "text": prompt })];
        if let Some(shot) = shot {
            parts.push(serde_json::json!({
                "inlineData": {
                    "mimeType": format!("image/{}", shot.format),
                    "data": base64::engine::general_purpose::STANDARD.encode(&shot.bytes),
                }
            }));
        }
        let body = serde_json::json!({
            "systemInstruction": { "parts": [{ "text": system }] },
            "contents": [{ "parts": parts }],
            "generationConfig": {
                "temperature": 0.2,
                // One small step at a time needs no long thinking.
                "thinkingConfig": { "thinkingLevel": "low" }
            }
        });
        let key = self.api_key.clone();
        let models = gemini_models();
        first_that_answers(models, &BUSY, Duration::from_secs(2), |model| {
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:streamGenerateContent?alt=sse"
            );
            let resp = super::call_with(0, "Gemini", &key, &|_| {}, || {
                ureq::post(&url)
                    .set("x-goog-api-key", &key)
                    .timeout(MODEL_WAIT)
                    .send_json(body.clone())
            })?;
            let reader = std::io::BufReader::new(resp.into_reader());
            // A broken line counts like a busy model: the next one may do.
            super::listen::read_events("Gemini", reader, |event| {
                let parts = event["candidates"][0]["content"]["parts"].as_array();
                parts
                    .into_iter()
                    .flatten()
                    .filter(|part| part["thought"].as_bool() != Some(true))
                    .filter_map(|part| part["text"].as_str())
                    .collect()
            })
        })
    }
}

impl StepPlanner for GeminiPlanner {
    fn name(&self) -> &str {
        "Gemini"
    }
    fn strength_note(&self) -> &str {
        "Free and fast. Good for everyday commands; hard multi-step jobs may need ChatGPT or Claude."
    }
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome {
        match self.generate(&user_prompt(goal, context), shot) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
    fn locate(&self, target: &str, shot: &Screenshot) -> Result<Option<Located>, String> {
        let text = self.complete(LOCATE_SYSTEM, &locate_prompt(target), Some(shot))?;
        Ok(parse_located(&text, target))
    }
}

// ---------------------------------------------------------------------------
// ChatGPT plan / Claude Code / Claude API / OpenAI API / agy / Ollama.
// Text planners: the loop verifies with screenshots through Gemini
// vision or core's capture; these plan from goal + context text.
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct ChatGptPlanner {
    pub secrets: Arc<dyn SecretStore>,
}
impl StepPlanner for ChatGptPlanner {
    fn name(&self) -> &str {
        "ChatGPT"
    }
    fn strength_note(&self) -> &str {
        "Strongest here. Best for hard, multi-step jobs. Uses your ChatGPT plan."
    }
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome {
        match self.complete(BRAIN_SYSTEM_PROMPT, &user_prompt(goal, context), shot) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
    fn locate(&self, target: &str, shot: &Screenshot) -> Result<Option<Located>, String> {
        let text = self.complete(LOCATE_SYSTEM, &locate_prompt(target), Some(shot))?;
        Ok(parse_located(&text, target))
    }
}

#[derive(Clone)]
pub struct ClaudeCodePlanner;
impl StepPlanner for ClaudeCodePlanner {
    fn name(&self) -> &str {
        "Claude Code"
    }
    fn strength_note(&self) -> &str {
        "Very strong. Uses your Claude plan through Claude Code on this PC."
    }
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome {
        match self.complete(BRAIN_SYSTEM_PROMPT, &user_prompt(goal, context), shot) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
    fn locate(&self, target: &str, shot: &Screenshot) -> Result<Option<Located>, String> {
        let text = self.complete(LOCATE_SYSTEM, &locate_prompt(target), Some(shot))?;
        Ok(parse_located(&text, target))
    }
}

#[derive(Clone)]
pub struct ClaudeApiPlanner {
    pub api_key: String,
}
impl StepPlanner for ClaudeApiPlanner {
    fn name(&self) -> &str {
        "Claude API"
    }
    fn strength_note(&self) -> &str {
        "Strong brain, pay-per-use API key."
    }
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome {
        match self.complete(BRAIN_SYSTEM_PROMPT, &user_prompt(goal, context), shot) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
    fn locate(&self, target: &str, shot: &Screenshot) -> Result<Option<Located>, String> {
        let text = self.complete(LOCATE_SYSTEM, &locate_prompt(target), Some(shot))?;
        Ok(parse_located(&text, target))
    }
}

#[derive(Clone)]
pub struct OpenAiApiPlanner {
    pub api_key: String,
}
impl StepPlanner for OpenAiApiPlanner {
    fn name(&self) -> &str {
        "OpenAI API"
    }
    fn strength_note(&self) -> &str {
        "Strong brain, pay-per-use API key."
    }
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome {
        match self.complete(BRAIN_SYSTEM_PROMPT, &user_prompt(goal, context), shot) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
    fn locate(&self, target: &str, shot: &Screenshot) -> Result<Option<Located>, String> {
        let text = self.complete(LOCATE_SYSTEM, &locate_prompt(target), Some(shot))?;
        Ok(parse_located(&text, target))
    }
}

#[derive(Clone)]
pub struct AgyPlanner;
impl StepPlanner for AgyPlanner {
    fn name(&self) -> &str {
        "Antigravity CLI"
    }
    fn strength_note(&self) -> &str {
        "Text only, through the agy program on this PC."
    }
    fn plan(&self, goal: &str, context: &str, _shot: Option<&Screenshot>) -> BrainOutcome {
        let prompt = format!(
            "{BRAIN_SYSTEM_PROMPT}\n\n{}",
            user_prompt(goal, context)
        );
        match super::agy_plan(&prompt) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
}

#[derive(Clone)]
pub struct OllamaPlanner {
    pub model: String,
}
impl StepPlanner for OllamaPlanner {
    fn name(&self) -> &str {
        "Local model"
    }
    fn strength_note(&self) -> &str {
        "Runs on this PC, free and private. Weaker than cloud brains, and Bangla may be shaky."
    }
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome {
        match self.complete(BRAIN_SYSTEM_PROMPT, &user_prompt(goal, context), shot) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
    fn locate(&self, target: &str, shot: &Screenshot) -> Result<Option<Located>, String> {
        if !super::ollama::is_vision_model(&self.model) {
            return Err(format!(
                "Local model {} cannot look at the screen. Download the recommended vision model ({}) under AI, or connect Gemini.",
                self.model,
                super::ollama::RECOMMENDED_MODEL
            ));
        }
        let text = self.complete(LOCATE_SYSTEM, &locate_prompt(target), Some(shot))?;
        Ok(parse_located(&text, target))
    }
}

/// Shared locate-reply parsing (Gemini / custom / local vision).
pub fn parse_located(text: &str, target: &str) -> Option<Located> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&text[start..=end]).ok()?;
    match (v["x"].as_f64(), v["y"].as_f64()) {
        (Some(x), Some(y)) => Some(Located {
            x1000: x.clamp(0.0, 1000.0),
            y1000: y.clamp(0.0, 1000.0),
            confidence: v["confidence"].as_f64().unwrap_or(0.5),
            description: v["description"].as_str().unwrap_or(target).to_string(),
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Generic OpenAI-compatible provider (OpenRouter, DeepSeek, Vercel,
// TrustedRouter, own server/Ollama/LM Studio/vLLM). Vision is sent
// as an image part; a text-only model answers with a real provider
// error, which the loop surfaces instead of pretending.
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct CustomPlanner {
    pub settings: super::openai_compat::CustomSettings,
    pub api_key: String,
    label: String,
    note: String,
}

impl CustomPlanner {
    pub fn new(settings: super::openai_compat::CustomSettings, api_key: String) -> Self {
        let label = settings.provider_name();
        let note = if settings.is_local() {
            format!(
                "Your own server on this PC ({}). Free and private; strength depends on the model.",
                settings.model
            )
        } else {
            format!(
                "Your {} key and model ({}). Cost and limits are that provider's.",
                label, settings.model
            )
        };
        Self { settings, api_key, label, note }
    }
    pub fn from_secrets(secrets: &Arc<dyn SecretStore>) -> Option<Self> {
        let (settings, key) = super::openai_compat::connected_custom(secrets)?;
        Some(Self::new(settings, key))
    }
}

impl StepPlanner for CustomPlanner {
    fn name(&self) -> &str {
        &self.label
    }
    fn strength_note(&self) -> &str {
        &self.note
    }
    fn plan(&self, goal: &str, context: &str, shot: Option<&Screenshot>) -> BrainOutcome {
        match self.complete(BRAIN_SYSTEM_PROMPT, &user_prompt(goal, context), shot) {
            Ok(text) => parse_brain_reply(&text),
            Err(e) => BrainOutcome::Error(e),
        }
    }
    fn locate(&self, target: &str, shot: &Screenshot) -> Result<Option<Located>, String> {
        let text = self.complete(LOCATE_SYSTEM, &locate_prompt(target), Some(shot))?;
        Ok(parse_located(&text, target))
    }
}

// ---------------------------------------------------------------------------
// Brain routing: strongest first.
// ---------------------------------------------------------------------------

pub struct BrainInfo {
    pub name: String,
    pub strength_note: String,
    pub planner: Option<Arc<dyn StepPlanner>>,
}

/// Does Claude Code get the next job?
pub fn claude_code_first(secrets: &Arc<dyn SecretStore>) -> bool {
    super::CLAUDE_READY.load(std::sync::atomic::Ordering::Acquire)
        && (super::model_choice("first").as_deref() == Some("claude_code")
            || !super::chatgpt::saved_record(secrets).is_some_and(|r| r.plan_usage_enabled()))
}

pub fn pick_brain(secrets: &Arc<dyn SecretStore>) -> BrainInfo {
    pick_brain_with(secrets, super::private_mode())
}

pub fn pick_brain_with(secrets: &Arc<dyn SecretStore>, private: bool) -> BrainInfo {
    // Private mode: nothing leaves this PC. Only a loopback custom
    // server or local Ollama may think; every cloud brain (ChatGPT,
    // Claude Code/API, OpenAI, custom cloud, Gemini, agy) is skipped
    // even when connected.
    if private {
        if let Some(p) = CustomPlanner::from_secrets(secrets) {
            if p.settings.is_local() {
                return BrainInfo {
                    name: p.name().into(),
                    strength_note: format!("Private mode is on: {}.", p.strength_note()),
                    planner: Some(Arc::new(p)),
                };
            }
        }
        if let Some(models) = super::ollama_models() {
            if let Some(model) = super::ollama::best_model(&models) {
                let mut info = ollama_brain(model);
                info.strength_note =
                    format!("Private mode is on: {}", info.strength_note);
                return info;
            }
        }
        return BrainInfo {
            name: "private mode, no local model".into(),
            strength_note: "Private mode is on, so cloud AI is blocked. Built-in commands and saved recipes work. Download the local model under AI for new jobs.".into(),
            planner: None,
        };
    }
    let claude_first = super::CLAUDE_READY.load(std::sync::atomic::Ordering::Acquire)
        && super::model_choice("first").as_deref() == Some("claude_code");
    if let Some(rec) = super::chatgpt::saved_record(secrets).filter(|_| !claude_first) {
        if rec.plan_usage_enabled() {
            let p = ChatGptPlanner {
                secrets: secrets.clone(),
            };
            return BrainInfo {
                name: p.name().into(),
                strength_note: p.strength_note().into(),
                planner: Some(Arc::new(p)),
            };
        }
    }
    if super::CLAUDE_READY.load(std::sync::atomic::Ordering::Acquire) {
        let p = ClaudeCodePlanner;
        return BrainInfo {
            name: p.name().into(),
            strength_note: p.strength_note().into(),
            planner: Some(Arc::new(p)),
        };
    }
    if let Some(key) = secrets.get(KEY_CLAUDE) {
        let p = ClaudeApiPlanner { api_key: key };
        return BrainInfo {
            name: p.name().into(),
            strength_note: p.strength_note().into(),
            planner: Some(Arc::new(p)),
        };
    }
    if let Some(key) = secrets.get(KEY_OPENAI) {
        let p = OpenAiApiPlanner { api_key: key };
        return BrainInfo {
            name: p.name().into(),
            strength_note: p.strength_note().into(),
            planner: Some(Arc::new(p)),
        };
    }
    // Custom OpenAI-compatible provider: the user's own key/server,
    // ahead of the free Gemini tier, behind the named paid brains.
    if let Some(p) = CustomPlanner::from_secrets(secrets) {
        return BrainInfo {
            name: p.name().into(),
            strength_note: p.strength_note().into(),
            planner: Some(Arc::new(p)),
        };
    }
    if let Some(key) = secrets.get(KEY_GEMINI) {
        let p = GeminiPlanner { api_key: key };
        return BrainInfo {
            name: p.name().into(),
            strength_note: p.strength_note().into(),
            planner: Some(Arc::new(p)),
        };
    }
    if super::find_binary("agy").is_some() {
        let p = AgyPlanner;
        return BrainInfo {
            name: p.name().into(),
            strength_note: p.strength_note().into(),
            planner: Some(Arc::new(p)),
        };
    }
    if let Some(models) = super::ollama_models() {
        if let Some(model) = super::ollama::best_model(&models) {
            return ollama_brain(model);
        }
    }
    BrainInfo {
        name: "none connected yet".into(),
        strength_note:
            "Built-in commands work. Connect Gemini or ChatGPT for new jobs."
                .into(),
        planner: None,
    }
}

/// Ollama is checked separately (network call) by the GUI; when it is
/// ready and nothing stronger exists, the GUI can offer it as brain.
pub fn ollama_brain(model: String) -> BrainInfo {
    let p = OllamaPlanner { model };
    BrainInfo {
        name: p.name().into(),
        strength_note: p.strength_note().into(),
        planner: Some(Arc::new(p)),
    }
}


// ---------------------------------------------------------------------------
// Generic completion used by the core brain loop (system prompt comes
// from core; screenshot attached when the provider can see it).
// ---------------------------------------------------------------------------

impl GeminiPlanner {
    pub fn complete(
        &self,
        system: &str,
        user: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        self.generate_system(system, user, shot)
    }
}

/// The user's side of a request in OpenAI's shape, with the picture.
/// Always a list: the ChatGPT plan route refuses a bare text.
pub fn openai_input(user: &str, shot: Option<&Screenshot>) -> serde_json::Value {
    let mut content = vec![serde_json::json!({ "type": "input_text", "text": user })];
    if let Some(shot) = shot {
        content.push(serde_json::json!({
            "type": "input_image",
            // Full detail, or small boxes cannot be told apart.
            "detail": "high",
            "image_url": format!(
                "data:image/{};base64,{}",
                shot.format,
                base64::engine::general_purpose::STANDARD.encode(&shot.bytes)
            )
        }));
    }
    serde_json::json!([{ "role": "user", "content": content }])
}

const LOCATE_SYSTEM: &str = "You locate UI elements in screenshots.";

/// Where something is, asked of any AI that answers in text.
fn locate_prompt(target: &str) -> String {
    format!(
        "Find \"{target}\" in this screenshot. Reply with ONLY JSON: \
         {{\"x\":0-1000,\"y\":0-1000,\"confidence\":0-1,\"description\":\"what it is\"}} \
         or {{\"x\":null}} if it is not visible."
    )
}

impl ChatGptPlanner {
    pub fn complete(
        &self,
        system: &str,
        user: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        super::chatgpt::plan_text(
            &self.secrets,
            system,
            openai_input(user, shot),
        )
    }
}

impl ClaudeCodePlanner {
    pub fn complete(
        &self,
        system: &str,
        user: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        super::claude_code::ask(system, user, shot)
    }
}

impl ClaudeApiPlanner {
    pub fn complete(
        &self,
        system: &str,
        user: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        let mut content = vec![serde_json::json!({ "type": "text", "text": user })];
        if let Some(shot) = shot {
            content.insert(0, serde_json::json!({ "type": "image", "source": {
                "type": "base64",
                "media_type": format!("image/{}", shot.format),
                "data": base64::engine::general_purpose::STANDARD.encode(&shot.bytes),
            } }));
        }
        let body = serde_json::json!({
            "model": super::CLAUDE_API_MODEL,
            "max_tokens": 8192,
            "system": system,
            "stream": true,
            "messages": [{ "role": "user", "content": content }]
        });
        let key = self.api_key.clone();
        let resp = super::call_with_retry("Claude", &key, &|_| {}, || {
            ureq::post("https://api.anthropic.com/v1/messages")
                .set("x-api-key", &key)
                .set("anthropic-version", "2023-06-01")
                .timeout(Duration::from_secs(60))
                .send_json(body.clone())
        })?;
        // Thinking comes under another name and is left out.
        super::listen::read_events("Claude", std::io::BufReader::new(resp.into_reader()), |event| {
            event["delta"]["text"].as_str().unwrap_or("").to_string()
        })
    }
}

impl OpenAiApiPlanner {
    pub fn complete(
        &self,
        system: &str,
        user: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        let body = serde_json::json!({
            "model": super::OPENAI_API_MODEL,
            "instructions": system,
            "input": openai_input(user, shot),
            "stream": true,
        });
        let key = self.api_key.clone();
        let resp = super::call_with_retry("OpenAI", &key, &|_| {}, || {
            ureq::post("https://api.openai.com/v1/responses")
                .set("Authorization", &format!("Bearer {key}"))
                .timeout(Duration::from_secs(60))
                .send_json(body.clone())
        })?;
        super::listen::read_events("OpenAI", std::io::BufReader::new(resp.into_reader()), |event| {
            match event["type"].as_str() {
                Some("response.output_text.delta") => event["delta"].as_str().unwrap_or("").to_string(),
                _ => String::new(),
            }
        })
    }
}

impl AgyPlanner {
    pub fn complete(&self, system: &str, user: &str) -> Result<String, String> {
        super::agy_plan(&format!("{system}\n\n{user}"))
    }
}

impl OllamaPlanner {
    pub fn complete(
        &self,
        system: &str,
        user: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        let mut user_msg = serde_json::json!({ "role": "user", "content": user });
        // Only vision models get the screenshot; a text-only model
        // would error on the image instead of planning.
        if let Some(shot) = shot {
            if super::ollama::is_vision_model(&self.model) {
                user_msg["images"] = serde_json::json!([
                    base64::engine::general_purpose::STANDARD.encode(&shot.bytes)
                ]);
            }
        }
        let body = serde_json::json!({
            "model": self.model,
            "stream": false,
            "format": "json",
            "options": { "temperature": 0 },
            "messages": [
                { "role": "system", "content": system },
                user_msg
            ]
        });
        let resp = super::call_with_retry("Ollama", "", &|_| {}, || {
            ureq::post("http://127.0.0.1:11434/api/chat")
                .timeout(Duration::from_secs(120))
                .send_json(body.clone())
        })?;
        let v: serde_json::Value = resp.into_json().unwrap_or_default();
        Ok(v["message"]["content"].as_str().unwrap_or("").to_string())
    }
}

impl CustomPlanner {
    pub fn complete(
        &self,
        system: &str,
        user: &str,
        shot: Option<&Screenshot>,
    ) -> Result<String, String> {
        let user_content = match shot {
            Some(shot) => serde_json::json!([
                { "type": "text", "text": user },
                { "type": "image_url", "image_url": {
                    "url": format!(
                        "data:image/{};base64,{}",
                        shot.format,
                        base64::engine::general_purpose::STANDARD.encode(&shot.bytes)
                    )
                } }
            ]),
            None => serde_json::json!(user),
        };
        super::openai_compat::chat_completion(
            &self.settings.base_url,
            &self.api_key,
            &self.settings.model,
            serde_json::json!([
                { "role": "system", "content": system },
                { "role": "user", "content": user_content }
            ]),
            4096,
            Duration::from_secs(90),
        )
    }
}

// ---------------------------------------------------------------------------
// agent-core ProviderPlanner + StepPlanner implementations (feature = "core").
// ---------------------------------------------------------------------------

#[cfg(feature = "core")]
mod core_impl {
    use super::*;
    use agent_core::dispatcher::{Located as CoreLocated, ProviderError};
    use agent_core::platform::Capture;
    use agent_core::{PlanOutcome, PlanStep as CorePlanStep, ProviderPlanner};

    fn to_core(outcome: BrainOutcome) -> PlanOutcome {
        match outcome {
            BrainOutcome::Plan { steps, message } => PlanOutcome::Plan {
                steps: steps
                    .into_iter()
                    .map(|s| CorePlanStep {
                        command: s.command,
                        params: s.params,
                    })
                    .collect(),
                message,
            },
            BrainOutcome::Cannot { message } => PlanOutcome::Cannot { message },
            // Clarification rides the Cannot channel until core's loop
            // question type lands; prefix keeps it recognizable.
            BrainOutcome::Question { question } => PlanOutcome::Cannot {
                message: format!("Question: {question}"),
            },
            BrainOutcome::Error(e) => {
                PlanOutcome::Error(ProviderError::transport("provider", e))
            }
        }
    }

    /// The calls to an AI hold their thread until the answer is there.
    /// On a thread of their own nobody waits for them who does not want
    /// to: Stop works at once.
    async fn apart<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, String> {
        tokio::task::spawn_blocking(work).await.map_err(|_| "the question ended unexpectedly".into())
    }

    /// One question for the next step, heard while it is answered.
    fn step_apart<'a, P: CoreStepPlanner + StepPlanner + Clone + 'static>(
        planner: &'a P,
        request: &StepRequest,
        work: impl FnOnce(&P, &StepRequest) -> Result<agent_core::brain::StepDecision, String>
            + Send
            + 'static,
    ) -> agent_core::platform::BoxFuture<'a, Result<agent_core::brain::StepDecision, ProviderError>>
    {
        let (own, request) = (planner.clone(), request.clone());
        Box::pin(async move {
            apart(move || {
                let ear = request.listener.clone().map(|listener| {
                    let identity = own.identity();
                    Box::new(move |so_far: &str| (listener.0)(&identity, so_far)) as Box<dyn Fn(&str)>
                });
                super::super::listen::while_listening(ear, || work(&own, &request))
            })
            .await
            .and_then(|answer| answer)
            .map_err(|e| ProviderError::transport(StepPlanner::name(planner), e))
        })
    }

    macro_rules! impl_core_planner {
        ($ty:ty) => {
            impl ProviderPlanner for $ty {
                fn name(&self) -> &str {
                    StepPlanner::name(self)
                }
                fn plan<'a>(
                    &'a self,
                    text: &'a str,
                ) -> agent_core::platform::BoxFuture<'a, PlanOutcome> {
                    let (planner, text) = (self.clone(), text.to_string());
                    Box::pin(async move {
                        apart(move || StepPlanner::plan(&planner, &text, "", None))
                            .await
                            .map_or_else(
                                |e| PlanOutcome::Error(ProviderError::transport("provider", e)),
                                to_core,
                            )
                    })
                }
                fn locate<'a>(
                    &'a self,
                    target: &'a str,
                    capture: &'a Capture,
                ) -> agent_core::platform::BoxFuture<
                    'a,
                    Result<Option<CoreLocated>, ProviderError>,
                > {
                    let shot = Screenshot {
                        bytes: capture.bytes.clone(),
                        format: capture.format.clone(),
                    };
                    let (planner, target) = (self.clone(), target.to_string());
                    Box::pin(async move {
                        apart(move || StepPlanner::locate(&planner, &target, &shot))
                            .await
                            .and_then(|found| found)
                            .map(|found| {
                                found.map(|l| CoreLocated {
                                    x1000: l.x1000,
                                    y1000: l.y1000,
                                    confidence: l.confidence,
                                    description: l.description,
                                })
                            })
                            .map_err(|e| ProviderError::transport(StepPlanner::name(self), e))
                    })
                }
            }
        };
    }

    impl_core_planner!(GeminiPlanner);
    impl_core_planner!(ChatGptPlanner);
    impl_core_planner!(ClaudeCodePlanner);
    impl_core_planner!(ClaudeApiPlanner);
    impl_core_planner!(OpenAiApiPlanner);
    impl_core_planner!(AgyPlanner);
    impl_core_planner!(OllamaPlanner);
    impl_core_planner!(CustomPlanner);

    use agent_core::brain::{
        parse_step_decision, BrainIdentity, BrainRouter, BrainStrength,
        StepPlanner as CoreStepPlanner, StepRequest,
    };


    /// An answer in plain words is no answer yet: show it to the AI and
    /// ask for the JSON at once, before anyone calls it a broken line.
    fn decide(
        user: &str,
        mut ask: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<agent_core::brain::StepDecision, String> {
        let text = ask(user)?;
        parse_step_decision(&text).or_else(|why| {
            let said: String = text.trim().chars().take(600).collect();
            let again = format!(
                "{user}\n\nYou just answered: \"{said}\"\nThat was not usable ({why}). \
                 Reply with ONE JSON object only. What you want to remember goes in \"note\"."
            );
            parse_step_decision(&ask(&again)?)
        })
    }

    macro_rules! impl_core_step_planner {
        ($ty:ty, $identity:expr, $sees:expr, $complete:expr) => {
            impl CoreStepPlanner for $ty {
                fn identity(&self) -> BrainIdentity {
                    $identity
                }
                fn sees_screen(&self) -> bool {
                    let sees: fn(&Self) -> bool = $sees;
                    sees(self)
                }
                fn plan_step<'a>(
                    &'a self,
                    request: &'a StepRequest,
                ) -> agent_core::platform::BoxFuture<
                    'a,
                    Result<agent_core::brain::StepDecision, ProviderError>,
                > {
                    let complete: fn(
                        &Self,
                        &str,
                        &str,
                        Option<&Screenshot>,
                    ) -> Result<String, String> = $complete;
                    step_apart(self, request, move |planner, request| {
                        let user = request.user_prompt(CoreStepPlanner::sees_screen(planner));
                        let shot = request.screen.as_ref().map(|c| Screenshot {
                            bytes: c.bytes.clone(),
                            format: c.format.clone(),
                        });
                        decide(&user, |user| {
                            complete(planner, &request.system_prompt, user, shot.as_ref())
                        })
                    })
                }
            }
        };
    }

    impl_core_step_planner!(
        GeminiPlanner,
        BrainIdentity::gemini_free(),
        |_| true,
        |p: &GeminiPlanner, system, user, shot| p.complete(system, user, shot)
    );
    impl_core_step_planner!(
        ChatGptPlanner,
        BrainIdentity::chatgpt(),
        |_| true,
        |p: &ChatGptPlanner, system, user, shot| p.complete(system, user, shot)
    );
    impl_core_step_planner!(
        ClaudeCodePlanner,
        BrainIdentity::custom("Claude Code", BrainStrength::Strong, None),
        |_| true,
        |p: &ClaudeCodePlanner, system, user, shot| p.complete(system, user, shot)
    );
    impl_core_step_planner!(
        ClaudeApiPlanner,
        BrainIdentity::custom("Claude API", BrainStrength::Standard, None),
        |_| true,
        |p: &ClaudeApiPlanner, system, user, shot| p.complete(system, user, shot)
    );
    impl_core_step_planner!(
        OpenAiApiPlanner,
        BrainIdentity::custom("OpenAI API", BrainStrength::Standard, None),
        |_| true,
        |p: &OpenAiApiPlanner, system, user, shot| p.complete(system, user, shot)
    );
    impl_core_step_planner!(
        AgyPlanner,
        BrainIdentity::custom(
            "Antigravity CLI",
            BrainStrength::Standard,
            Some("text only".into())
        ),
        |_| false,
        |p: &AgyPlanner, system, user, _shot| p.complete(system, user)
    );
    impl_core_step_planner!(
        OllamaPlanner,
        BrainIdentity::custom(
            "Local model",
            BrainStrength::Standard,
            Some("runs on this PC; Bangla may be shaky".into())
        )
        .with_local(true),
        |p: &OllamaPlanner| super::super::ollama::is_vision_model(&p.model),
        |p: &OllamaPlanner, system, user, shot| p.complete(system, user, shot)
    );
    // Manual impl: the identity carries the detected provider name
    // and chosen model, which the macro's fixed identity cannot.
    impl CoreStepPlanner for CustomPlanner {
        fn identity(&self) -> BrainIdentity {
            BrainIdentity::custom(
                StepPlanner::name(self).to_string(),
                BrainStrength::Standard,
                Some(self.settings.model.clone()),
            )
            .with_local(self.settings.is_local())
        }
        fn sees_screen(&self) -> bool {
            !super::super::openai_compat::is_text_only(&self.settings.base_url, &self.settings.model)
        }
        fn plan_step<'a>(
            &'a self,
            request: &'a StepRequest,
        ) -> agent_core::platform::BoxFuture<
            'a,
            Result<agent_core::brain::StepDecision, ProviderError>,
        > {
            step_apart(self, request, |planner, request| {
                let ask = |sees: bool, user: &str| {
                    let shot = request.screen.as_ref().filter(|_| sees).map(|c| Screenshot {
                        bytes: c.bytes.clone(),
                        format: c.format.clone(),
                    });
                    planner.complete(&request.system_prompt, user, shot.as_ref())
                };
                let (base, model) = (&planner.settings.base_url, &planner.settings.model);
                let sees = planner.sees_screen();
                match decide(&request.user_prompt(sees), |user| ask(sees, user)) {
                    Err(e)
                        if sees
                            && request.screen.is_some()
                            && super::super::openai_compat::refused_picture(base, model, &e) =>
                    {
                        decide(&request.user_prompt(false), |user| ask(false, user))
                    }
                    other => other,
                }
            })
        }
    }

    /// Is this command-line brain on the PC? Never in tests: a test
    /// must not hand the developer's real PC to a real AI.
    fn installed(name: &str) -> bool {
        !cfg!(test) && super::super::find_binary(name).is_some()
    }

    /// All connected brains for core's router (strongest first there).
    /// Private mode keeps only loopback local brains.
    pub fn brain_router(secrets: &Arc<dyn SecretStore>) -> BrainRouter {
        let mut planners: Vec<Arc<dyn CoreStepPlanner>> = Vec::new();
        // Private mode: cloud brains are not even offered to the
        // router, so no fallback can reach them. Loopback only.
        if super::super::private_mode() {
            if let Some(p) = CustomPlanner::from_secrets(secrets) {
                if p.settings.is_local() {
                    planners.push(Arc::new(p));
                }
            }
            if let Some(models) = super::super::ollama_models() {
                if let Some(model) = super::super::ollama::best_model(&models) {
                    planners.push(Arc::new(OllamaPlanner { model }));
                }
            }
            return BrainRouter::new(planners);
        }
        if let Some(rec) = super::super::chatgpt::saved_record(secrets) {
            if rec.plan_usage_enabled() {
                planners.push(Arc::new(ChatGptPlanner {
                    secrets: secrets.clone(),
                }));
            }
        }
        if super::super::CLAUDE_READY.load(std::sync::atomic::Ordering::Acquire) {
            planners.push(Arc::new(ClaudeCodePlanner));
            if super::super::model_choice("first").as_deref() == Some("claude_code") {
                planners.rotate_right(1);
            }
        }
        if let Some(key) = secrets.get(KEY_CLAUDE) {
            planners.push(Arc::new(ClaudeApiPlanner { api_key: key }));
        }
        if let Some(key) = secrets.get(KEY_OPENAI) {
            planners.push(Arc::new(OpenAiApiPlanner { api_key: key }));
        }
        if let Some(p) = CustomPlanner::from_secrets(secrets) {
            planners.push(Arc::new(p));
        }
        if let Some(key) = secrets.get(KEY_GEMINI) {
            planners.push(Arc::new(GeminiPlanner { api_key: key }));
        }
        if installed("agy") {
            planners.push(Arc::new(AgyPlanner));
        }
        // Local model last: free and private, weakest brain here.
        // (Before this, Check Ollama could say "ready" while the
        // router never used it at all.)
        if let Some(models) = (!cfg!(test)).then(super::super::ollama_models).flatten() {
            if let Some(model) = super::super::ollama::best_model(&models) {
                planners.push(Arc::new(OllamaPlanner { model }));
            }
        }
        BrainRouter::new(planners)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A provider as picky as the real ones: it refuses the old name
    /// of the length limit, then the temperature, then the picture,
    /// then answers in prose, and only then with a step.
    #[test]
    #[cfg(feature = "core")]
    fn a_picky_text_only_provider_still_does_the_step() {
        use agent_core::brain::{system_prompt, BrainAction, StepPlanner as CoreStepPlanner};
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (mut raw, mut buf) = (Vec::new(), [0u8; 8192]);
                let body: serde_json::Value = loop {
                    let n = stream.read(&mut buf).unwrap();
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        if let Ok(body) = serde_json::from_slice(&raw[at + 4..]) {
                            break body;
                        }
                    }
                    assert!(n > 0, "the request was cut off");
                };
                let refuse = |why: &str| serde_json::json!({ "error": { "message": why } });
                let say = |text: &str| serde_json::json!({ "choices": [{ "message": { "content": text } }] });
                let (status, answer) = if body.get("max_tokens").is_some() {
                    ("400 Bad Request", refuse("Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens' instead."))
                } else if body.get("temperature").is_some() {
                    ("400 Bad Request", refuse("Unsupported value: 'temperature' does not support 0.2 with this model."))
                } else if body.to_string().contains("image_url") {
                    ("404 Not Found", refuse("No endpoints found that support image input"))
                } else if !body.to_string().contains("not usable") {
                    ("200 OK", say("Sure, I will press Submit now."))
                } else {
                    ("200 OK", say("<think>id 1?</think>{\"action\":\"click\",\"id\":1}"))
                };
                let last = body.to_string().contains("not usable") && status == "200 OK";
                asked.push(body);
                let answer = answer.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                if last {
                    break;
                }
            }
            asked
        });
        let planner = CustomPlanner::new(
            crate::providers::openai_compat::CustomSettings {
                base_url: url,
                model: "picky-model".into(),
                enabled: true,
            },
            String::new(),
        );
        let request = agent_core::brain::StepRequest {
            goal: "press submit".into(),
            source: agent_core::brain::GoalSource::Phone,
            screen: Some(agent_core::platform::Capture {
                bytes: vec![1, 2, 3],
                format: "jpeg".into(),
                width: 10,
                height: 10,
                masked: false,
                mask_reason: None,
            }),
            screen_note: None,
            history: Vec::new(),
            step: 1,
            max_steps: 9,
            system_prompt: system_prompt(9),
            items: vec![agent_core::elements::ScreenItem {
                name: "Submit".into(),
                kind: agent_core::elements::ElementKind::Button,
                rect: (10, 10, 90, 30),
                ..Default::default()
            }],
            words: vec!["Thank you page".into()],
            screen_rect: (0, 0, 1000, 1000),
            window: None,
            notes: Vec::new(),
            listener: None,
        };
        let step = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(CoreStepPlanner::plan_step(&planner, &request))
            .unwrap();
        assert!(matches!(step.action, BrainAction::ClickItem { id: 1, .. }), "{:?}", step.action);
        assert!(!CoreStepPlanner::sees_screen(&planner), "it is remembered as text only");
        let asked = server.join().unwrap();
        let last = asked.last().unwrap().to_string();
        assert!(last.contains("Submit") && last.contains("Thank you page"), "it gets the screen in words: {last}");
    }

    /// How long each model takes for one step with a picture.
    #[test]
    #[ignore = "talks to the real Gemini"]
    fn how_fast_are_the_models() {
        let key = crate::providers::secret_store::default_store()
            .get(crate::providers::secret_store::KEY_GEMINI)
            .expect("no Gemini key is saved on this PC");
        let picture = base64::engine::general_purpose::STANDARD
            .encode(std::fs::read(std::env::var("SAYDESK_PICTURE").unwrap()).unwrap());
        std::thread::scope(|all| {
            for model in ["gemini-3.5-flash-lite", "gemini-3.8-flash", "gemini-3.6-flash"] {
                let (key, picture) = (&key, &picture);
                all.spawn(move || {
                    for level in ["default", "low"] {
                        let mut config = serde_json::json!({ "temperature": 0.2 });
                        if level != "default" {
                            config["thinkingConfig"] = serde_json::json!({ "thinkingLevel": level });
                        }
                        let began = std::time::Instant::now();
                        let answer = ureq::post(&format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"))
                            .set("x-goog-api-key", key)
                            .timeout(Duration::from_secs(25))
                            .send_json(serde_json::json!({
                                "systemInstruction": { "parts": [{ "text": agent_core::brain::system_prompt(60) }] },
                                "contents": [{ "parts": [
                                    { "text": "Goal: set Brightness to 80\n\nChoose the ONE next action as JSON." },
                                    { "inlineData": { "mimeType": "image/jpeg", "data": picture } }
                                ] }],
                                "generationConfig": config
                            }));
                        let text = match answer {
                            Ok(r) => r.into_json::<serde_json::Value>().unwrap()["candidates"][0]["content"]["parts"][0]["text"].to_string(),
                            Err(ureq::Error::Status(code, _)) => format!("error {code}"),
                            Err(_) => "no answer".into(),
                        };
                        println!("{model} {level} {:.1}s {text}", began.elapsed().as_secs_f32());
                    }
                });
            }
        });
    }

    /// The real Gemini looks at a picture of one small window with a
    /// slider and drags it there, on this PC. SAYDESK_PICTURE is the
    /// picture, SAYDESK_WINDOW the window's place: "x y width height".
    #[test]
    #[ignore = "talks to the real Gemini and moves the mouse"]
    fn real_gemini_drags_a_slider() {
        use agent_core::brain::{parse_step_decision, system_prompt, BrainAction};
        use agent_core::dispatcher::map_normalized;
        let key = crate::providers::secret_store::default_store()
            .get(crate::providers::secret_store::KEY_GEMINI)
            .expect("no Gemini key is saved on this PC");
        let shot = Screenshot {
            bytes: std::fs::read(std::env::var("SAYDESK_PICTURE").unwrap()).unwrap(),
            format: "jpeg".into(),
        };
        let place: Vec<i64> = std::env::var("SAYDESK_WINDOW")
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        let answer = GeminiPlanner { api_key: key }
            .complete(
                &system_prompt(60),
                "Goal: ছবিটা একটু উজ্জ্বল করো, Brightness 80-র কাছে নাও\nStep 1 of 60.\n\n\
                 Choose the ONE next action as JSON.",
                Some(&shot),
            )
            .unwrap();
        println!("{answer}");
        let action = parse_step_decision(&answer).unwrap().action;
        let BrainAction::Drag { x, y, to_x, to_y, .. } = action else {
            panic!("not a drag: {action:?}");
        };
        let rect = (place[0], place[1], place[2], place[3]);
        let (from, to) = (map_normalized(x, y, rect), map_normalized(to_x, to_y, rect));
        let params = serde_json::json!({ "x": from.0, "y": from.1, "toX": to.0, "toY": to.1 });
        let pc = agent_core::platform::default_platform();
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(pc.execute(
                "mouse_click",
                params.as_object().unwrap(),
                agent_core::platform::CancelToken::new(),
            ))
            .unwrap();
    }

    #[test]
    fn a_busy_model_is_not_the_end() {
        let busy = Busy::default();
        let mut asked = Vec::new();
        // The next step goes straight to the one that answered.
        for _ in 0..2 {
            let answer = first_that_answers(&["a", "b", "c"], &busy, Duration::ZERO, |model| {
                asked.push(model.to_string());
                match model {
                    "a" => Err("Gemini error 503: high demand".into()),
                    "b" => Err("Could not reach Gemini. (timed out)".into()),
                    _ => Ok("done".into()),
                }
            });
            assert_eq!(answer.as_deref(), Ok("done"));
        }
        assert_eq!(asked, ["a", "b", "c", "c"]);
        // A refused key is the same everywhere: say so at once.
        let mut tries = 0;
        let refused = first_that_answers(&["a", "b"], &Busy::default(), Duration::ZERO, |_| {
            tries += 1;
            Err("Gemini error 403: key refused".into())
        });
        assert!(refused.unwrap_err().contains("403") && tries == 1);
    }

    #[test]
    fn private_mode_blocks_cloud_brains() {
        let secrets: Arc<dyn SecretStore> =
            Arc::new(crate::providers::secret_store::MemoryStore::default());
        secrets.set(KEY_GEMINI, "gemini-key").unwrap();
        secrets.set(KEY_OPENAI, "openai-key").unwrap();
        // Cloud brains connected but private mode on: no cloud brain
        // may be picked (a saved local model may still be picked).
        let info = pick_brain_with(&secrets, true);
        assert!(
            info.strength_note.to_ascii_lowercase().contains("private"),
            "{} / {}",
            info.name,
            info.strength_note
        );
        assert!(!info.name.contains("Gemini") && !info.name.contains("OpenAI"));
    }

    #[test]
    fn parses_plan_question_cannot() {
        match parse_brain_reply(
            "```json\n{\"steps\":[{\"command\":\"open_app\",\"params\":{\"name\":\"chrome\"}}],\"message\":\"Opening Chrome\"}\n```",
        ) {
            BrainOutcome::Plan { steps, .. } => {
                assert_eq!(steps[0].command, "open_app");
            }
            other => panic!("expected plan, got {other:?}"),
        }
        assert!(matches!(
            parse_brain_reply("{\"question\":\"Which file?\"}"),
            BrainOutcome::Question { .. }
        ));
        assert!(matches!(
            parse_brain_reply("{\"cannot\":\"No printer\"}"),
            BrainOutcome::Cannot { .. }
        ));
    }
}

#[cfg(feature = "core")]
pub use core_impl::brain_router;
