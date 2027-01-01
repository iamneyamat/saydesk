//! Command dispatcher: routing, permission gate, action log, routine
//! recording, provider planner hook, vision-click two-step, stop switch.
//!
//! Unknown free text flow (v2 rule): built-in parser first; if a
//! provider planner is connected it MUST be tried before giving up;
//! only with no provider do we reply that the command is not in the
//! built-in list and to connect Gemini or ChatGPT in the PC app.
//! Provider errors propagate with HTTP status + provider message and a
//! plain-English explanation + fix hint — never swallowed into a
//! generic failure, and the API key never appears in logs or UI.

use crate::action_log::{ActionLog, ReversibleAction};
use crate::config::{AgentConfig, AutonomyLevel, UsageCounters};
use crate::catalog;
use crate::masking::MaskToggle;
use crate::parser;
use crate::phrases;
use crate::platform::{shared, BoxFuture, CancelToken, Capture, Platform};
use crate::protocol::*;
use crate::routines::{routine_text_command, PendingProposal, RoutineStore};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

pub const GEMINI_PLANNER_MODEL: &str = "gemini-3.5-flash-lite";
pub const GEMINI_FALLBACK_MODEL: &str = "gemini-3.8-flash";
pub const GEMINI_VISION_MODEL: &str = "gemini-3.8-flash";

/// Structured provider error for GUI/phone display. `provider_message`
/// is the provider's own message verbatim (key-free by construction:
/// providers never echo the key, and we never put it in the string).
#[derive(Debug, Clone)]
pub struct ProviderError {
    pub provider: String,
    pub http_status: Option<u16>,
    pub provider_message: String,
    pub explanation: String,
    pub fix_hint: String,
    pub retryable: bool,
}

impl ProviderError {
    pub fn http(provider: &str, status: u16, provider_message: impl Into<String>) -> Self {
        let (explanation, fix_hint) = explain_status(provider, status);
        Self {
            provider: provider.to_string(),
            http_status: Some(status),
            provider_message: provider_message.into(),
            explanation,
            fix_hint,
            retryable: retryable_status(status),
        }
    }
    pub fn transport(provider: &str, message: impl Into<String>) -> Self {
        let message = message.into();
        // Nobody is signed in. The internet is not the cause.
        if message.contains("is not connected") {
            return Self {
                provider: provider.to_string(),
                http_status: None,
                provider_message: message,
                explanation: format!("SayDesk is not signed in to {provider}."),
                fix_hint: "Open AI and sign in, or choose another AI there.".to_string(),
                retryable: false,
            };
        }
        // It was reached, and said no. The internet is not the cause.
        if message.contains("could not answer") {
            return Self {
                provider: provider.to_string(),
                http_status: None,
                provider_message: message,
                explanation: format!("{provider} did not take this request."),
                fix_hint: "Wait a short while and try again.".to_string(),
                retryable: false,
            };
        }
        if message.contains("did not answer in time") {
            return Self {
                provider: provider.to_string(),
                http_status: None,
                provider_message: message,
                explanation: format!("{provider} is slow right now."),
                fix_hint: "Try again in a minute, or choose another AI under AI.".to_string(),
                retryable: true,
            };
        }
        Self {
            provider: provider.to_string(),
            http_status: None,
            provider_message: message,
            explanation: format!("The PC could not reach {provider}."),
            fix_hint: "Check the PC's internet connection and try again.".to_string(),
            retryable: false,
        }
    }
    /// Plain-English one-paragraph form for phone/GUI.
    pub fn user_message(&self) -> String {
        let status = self
            .http_status
            .map(|s| format!(" (HTTP {s})"))
            .unwrap_or_default();
        format!(
            "{}{}: {}. {} {}",
            self.provider, status, self.provider_message.trim_end_matches('.'),
            self.explanation, self.fix_hint
        )
    }
    pub fn to_json(&self) -> Value {
        json!({
            "provider": self.provider,
            "httpStatus": self.http_status,
            "providerMessage": self.provider_message,
            "explanation": self.explanation,
            "fixHint": self.fix_hint,
            "retryable": self.retryable,
        })
    }
}

pub fn retryable_status(status: u16) -> bool {
    matches!(status, 429 | 503)
}

fn explain_status(provider: &str, status: u16) -> (String, String) {
    match status {
        400 => (
            format!("{provider} rejected the request as invalid."),
            "This is usually an app bug or an unsupported model name; check for an app update.".into(),
        ),
        401 | 403 => (
            format!("{provider} rejected the API key."),
            "Open the PC app settings, check the API key is correct and active, then save it again.".into(),
        ),
        404 => (
            format!("{provider} could not find the requested model."),
            "The model name may have changed; check for an app update.".into(),
        ),
        429 => (
            format!("{provider} rate limit or quota reached."),
            "Wait a minute and try again, or check your plan/quota in the provider console.".into(),
        ),
        500 | 502 | 503 => (
            format!("{provider} is temporarily unavailable."),
            "Wait a short while and try again.".into(),
        ),
        _ => (
            format!("{provider} returned an error."),
            "Try again; if it keeps happening, check the provider status page.".into(),
        ),
    }
}

/// Retry helper for provider calls: retries ONLY retryable errors
/// (HTTP 429/503), exponential backoff 0.5s, 1s, 2s... `attempts` is
/// the total number of tries.
pub async fn with_provider_retry<T, F, Fut>(attempts: u32, mut call: F) -> Result<T, ProviderError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ProviderError>>,
{
    let mut delay = Duration::from_millis(500);
    let mut last_err = None;
    for attempt in 0..attempts.max(1) {
        match call().await {
            Ok(v) => return Ok(v),
            Err(e) => {
                let retryable = e.retryable;
                last_err = Some(e);
                if !retryable || attempt + 1 >= attempts.max(1) {
                    break;
                }
                tokio::time::sleep(delay).await;
                delay *= 2;
            }
        }
    }
    Err(last_err.expect("at least one attempt"))
}

#[derive(Debug, Clone)]
pub struct PlanStep {
    pub command: String,
    pub params: Map<String, Value>,
}

#[derive(Debug, Clone)]
pub enum PlanOutcome {
    Plan { steps: Vec<PlanStep>, message: String },
    /// Provider understood but cannot/clarify; message shown to user.
    Cannot { message: String },
    Error(ProviderError),
    /// No provider connected / no key: dispatcher falls back to the
    /// plain-English "connect Gemini or ChatGPT" reply.
    NoProvider,
}

#[derive(Debug, Clone)]
pub struct Located {
    pub x1000: f64,
    pub y1000: f64,
    pub confidence: f64,
    pub description: String,
}

/// Provider planning hook. The GUI/live-agent crate implements this
/// (Gemini/ChatGPT/Claude/local); agent-core only validates and runs
/// plans, and surfaces structured errors.
pub trait ProviderPlanner: Send + Sync {
    fn name(&self) -> &str;
    fn plan<'a>(&'a self, text: &'a str) -> BoxFuture<'a, PlanOutcome>;
    /// Vision locate for vision_click. Default: not supported.
    fn locate<'a>(
        &'a self,
        _target: &'a str,
        _capture: &'a Capture,
    ) -> BoxFuture<'a, Result<Option<Located>, ProviderError>> {
        Box::pin(async {
            Err(ProviderError::transport(
                self.name(),
                "vision locate is not supported by this provider",
            ))
        })
    }
}

// ---- confirm hub (broadcast to all phone sessions) ----------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskResult {
    Approved,
    Denied,
    Timeout,
    NoSessions,
}

pub struct ConfirmHub {
    sessions: Mutex<HashMap<u64, mpsc::Sender<Frame>>>,
    pending: Mutex<HashMap<String, oneshot::Sender<bool>>>,
    /// Open question frames by id, shown again to a phone that
    /// reconnects while the question still waits.
    open_frames: Mutex<HashMap<String, String>>,
    pending_text: Mutex<crate::brain::PendingQuestions>,
}

impl ConfirmHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            sessions: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            open_frames: Mutex::new(HashMap::new()),
            pending_text: Mutex::new(HashMap::new()),
        })
    }

    pub fn register_session(&self, id: u64, sender: mpsc::Sender<Frame>) {
        for frame in self.open_frames.lock().unwrap().values() {
            let _ = sender.try_send(Frame::Text(frame.clone()));
        }
        self.sessions.lock().unwrap().insert(id, sender);
    }
    /// A dropped phone does not answer "no": the question stays open
    /// and is shown again when the phone reconnects. Without an answer
    /// it times out, and a timeout is never a yes.
    pub fn unregister_session(&self, id: u64) {
        self.sessions.lock().unwrap().remove(&id);
    }
    pub fn session_count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    pub fn broadcast(&self, frame: &str) {
        let senders: Vec<_> = self.sessions.lock().unwrap().values().cloned().collect();
        for tx in senders {
            let _ = tx.try_send(Frame::Text(frame.to_string()));
        }
    }

    /// First answer wins; duplicate pending id resolves false (v1).
    pub fn resolve(&self, id: &str, approved: bool) -> bool {
        match self.pending.lock().unwrap().remove(id) {
            Some(tx) => tx.send(approved).is_ok(),
            None => false,
        }
    }

    /// Brain clarification question: broadcast `brain_question`,
    /// wait for a `brain_answer` text reply (routed by the server
    /// session to `resolve_text`). None on timeout / no phone.
    pub async fn ask_text(&self, question: &str, timeout: Duration) -> Option<String> {
        if self.session_count() == 0 {
            return None;
        }
        let id = short_id();
        let (tx, rx) = oneshot::channel();
        self.pending_text.lock().unwrap().insert(id.clone(), tx);
        let frame = json!({"type": "brain_question", "id": id, "question": question,
                           "message": question})
            .to_string();
        self.open_frames.lock().unwrap().insert(id.clone(), frame.clone());
        let _open = OpenQuestion { hub: self, id: &id };
        self.broadcast(&frame);
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(answer)) if !answer.trim().is_empty() => Some(answer),
            _ => None,
        }
    }

    pub fn resolve_text(&self, id: &str, answer: &str) -> bool {
        match self.pending_text.lock().unwrap().remove(id) {
            Some(tx) => tx.send(answer.to_string()).is_ok(),
            None => false,
        }
    }

    pub async fn ask(&self, kind: &str, message: &str, timeout: Duration) -> AskResult {
        if self.session_count() == 0 {
            return AskResult::NoSessions;
        }
        let id = short_id();
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap();
            if pending.contains_key(&id) {
                return AskResult::Denied;
            }
            pending.insert(id.clone(), tx);
        }
        let frame = if kind == "routine" {
            routine_ask(&id, message)
        } else {
            confirm_ask(&id, message)
        };
        self.open_frames.lock().unwrap().insert(id.clone(), frame.clone());
        let _open = OpenQuestion { hub: self, id: &id };
        self.broadcast(&frame);
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(true)) => AskResult::Approved,
            Ok(Ok(false)) => AskResult::Denied,
            Ok(Err(_)) => AskResult::Denied,
            Err(_) => AskResult::Timeout,
        }
    }
}

/// The question for one action, in the words of that action.
pub fn gate_message(command: &str, params: &Map<String, Value>) -> String {
    match command {
        "close_app" => format!(
            "Close {}? Unsaved work in it may be lost.",
            param_string(params, "name").unwrap_or_else(|| "this app".into())
        ),
        "wifi_control" if param_string(params, "action").as_deref() == Some("off") => {
            "Turn Wi-Fi off? Your phone loses this PC until it is on again.".to_string()
        }
        "wifi_control" => "Turn Wi-Fi on?".to_string(),
        "lock" => "Lock the PC? You cannot unlock it from your phone; you will need the PIN at the PC.".to_string(),
        "sleep" => "Put the PC to sleep? The connection will drop and you will have to wake it at the PC, or from the phone on the same Wi-Fi.".to_string(),
        "empty_recycle_bin" => "This permanently deletes everything in the Recycle Bin. It cannot be undone. Continue?".to_string(),
        "empty_temp_files" => "This deletes your temporary files. Apps using them right now may complain. Continue?".to_string(),
        "restart_pc" => "Restart the PC now? Unsaved work in open apps may be lost.".to_string(),
        "shutdown_pc" => "Shut down the PC now? Unsaved work in open apps may be lost, and the phone cannot turn it back on.".to_string(),
        "zip_path" => format!(
            "Zip \"{}\"? The original stays where it is.",
            param_string(params, "path").unwrap_or_default()
        ),
        "rename_path" => format!(
            "Rename \"{}\" to \"{}\"?",
            param_string(params, "path").unwrap_or_default(),
            param_string(params, "newName").unwrap_or_default()
        ),
        "undo_last" => "Undo the last file action SayDesk did? This cannot be undone again.".to_string(),
        "close_tab" => "Close the current tab? Anything typed in it may be lost.".to_string(),
        other => format!("Run \"{}\" now?", other.replace('_', " ")),
    }
}

/// What the button that allows an action says: the action itself, so
/// that nobody has to read the question twice to know what "yes" does.
pub fn yes_label(command: &str, params: &Map<String, Value>) -> &'static str {
    match command {
        "lock" => "Lock",
        "sleep" => "Sleep",
        "empty_recycle_bin" => "Empty it",
        "empty_temp_files" => "Delete them",
        "restart_pc" => "Restart",
        "shutdown_pc" => "Shut down",
        "zip_path" => "Zip it",
        "rename_path" => "Rename",
        "undo_last" => "Undo it",
        "close_tab" | "close_app" => "Close it",
        "wifi_control" if param_string(params, "action").as_deref() == Some("off") => "Turn off",
        "wifi_control" => "Turn on",
        "vision_click" | "mouse_click" => "Click it",
        "type_text" => "Type it",
        "open_app" | "open_url" | "open_folder" => "Open it",
        _ => "Do it",
    }
}

/// The same for a question that is already in words. Every question
/// starts with what will be done ("Shut down this PC now?").
pub fn yes_for_question(question: &str) -> &'static str {
    const STARTS: [(&str, &str); 29] = [
        ("shut down", "Shut down"), ("restart", "Restart"), ("lock", "Lock"),
        ("sleep", "Sleep"), ("put the pc to sleep", "Sleep"), ("put this pc to sleep", "Sleep"), ("empty", "Empty it"),
        ("this permanently deletes", "Empty it"), ("delete", "Delete"), ("remove", "Remove"),
        ("undo", "Undo it"), ("rename", "Rename"), ("zip", "Zip it"), ("close", "Close it"),
        ("send", "Send"), ("submit", "Submit"), ("pay", "Pay"), ("buy", "Buy"),
        ("post", "Post"), ("publish", "Publish"), ("click", "Click it"), ("type", "Type it"),
        ("open", "Open it"), ("turn off", "Turn off"), ("turn on", "Turn on"),
        ("turn wi-fi off", "Turn off"), ("turn wi-fi on", "Turn on"),
        ("this deletes", "Delete them"), ("run", "Run it"),
    ];
    let question = question.trim_start().to_lowercase();
    STARTS
        .iter()
        .find(|(start, _)| {
            question.strip_prefix(start).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        })
        .map_or("Yes, do it", |(_, label)| label)
}

/// Another AI app asked for this over MCP and the person at the PC
/// pressed the button in SayDesk's own window: nothing left to ask.
pub const MCP_CONFIRMED: &str = "mcp-confirmed";

// ---- dispatcher ----------------------------------------------------------

struct PendingVision {
    x: i64,
    y: i64,
    button: String,
    double: bool,
    expires: Instant,
}


/// Commands that destroy or lock away state: these ask under every
/// autonomy level, including ask-never-except-destructive.
pub fn is_destructive_command(name: &str) -> bool {
    matches!(
        name,
        "empty_recycle_bin" | "empty_temp_files" | "restart_pc" | "shutdown_pc"
            | "lock" | "sleep" | "undo_last"
    )
}

/// Read-only/meta commands that never ask, even under
/// ask-every-action (asking before "help" helps nobody).
fn is_read_only_command(name: &str) -> bool {
    matches!(
        name,
        "ping" | "help" | "stop" | "demo" | "timer_list" | "usage_status" | "routine_list"
            | "battery_status" | "disk_space" | "system_info" | "wifi_status"
            | "clipboard_get" | "unlock_info"
    )
}

/// The confirmation question for this command under the autonomy
/// level, or `None` to run without asking. Pure, so the gate rules
/// are unit-testable without a phone.
pub fn gate_ask_message(
    name: &str,
    params: &Map<String, Value>,
    autonomy: AutonomyLevel,
    source: &str,
) -> Option<String> {
    if source == "routine" || source == MCP_CONFIRMED {
        return None; // the user approved the routine, or this action
    }
    if source == "brain-confirmed" && autonomy != AutonomyLevel::AskEveryAction {
        return None; // the brain loop already asked once
    }
    let ask = match autonomy {
        AutonomyLevel::AskRiskyOnly => catalog::is_gated(name),
        AutonomyLevel::AskNeverExceptDestructive => is_destructive_command(name),
        AutonomyLevel::AskEveryAction => !is_read_only_command(name),
    };
    if !ask {
        return None;
    }
    Some(gate_message(name, params))
}

/// Closes a question however its wait ends, including when the task
/// that asked was cancelled.
struct OpenQuestion<'a> {
    hub: &'a ConfirmHub,
    id: &'a str,
}

impl Drop for OpenQuestion<'_> {
    fn drop(&mut self) {
        self.hub.open_frames.lock().unwrap().remove(self.id);
        self.hub.pending.lock().unwrap().remove(self.id);
        self.hub.pending_text.lock().unwrap().remove(self.id);
        // Answered, out of time, or answered somewhere else: a phone
        // that still shows it takes it away. Older phones ignore this.
        self.hub
            .broadcast(&json!({"type": "question_closed", "id": self.id}).to_string());
    }
}

/// GUI permission toggle that governs a catalog command, if any.
/// This is the single mapping for every path (phone text/quick
/// actions, desk typed goals, brain-loop steps, planner steps and
/// live-voice tools all end in `execute_named`). Commands not listed
/// are read-only or harmless (volume, battery, ping, help, stop...).
pub fn permission_id_for(command: &str) -> Option<&'static str> {
    Some(match command {
        "open_app" | "open_folder" | "open_url" | "search_file"
        | "open_task_manager" | "open_settings" | "create_folder" | "create_file"
        | "zip_path" | "rename_path" | "show_desktop" => "open_apps",
        "send_file" => "files",
        "run_script" => "scripts",
        "type_text" | "key_press" | "mouse_move" | "mouse_click"
        | "mouse_scroll" | "vision_click" | "click_path" | "draw_picture" | "clipboard_set"
        | "clipboard_get" | "close_app"
        | "next_tab" | "previous_tab" | "new_tab" | "close_tab"
        | "zoom_in" | "zoom_out" | "zoom_reset"
        | "bold_selection" | "italic_selection" | "underline_selection"
        | "select_all" | "copy" | "paste" | "cut" | "redo"
        | "find_in_page" | "refresh_page" | "browser_back"
        | "browser_forward" | "minimize_window" | "maximize_window"
        | "task_view" => "type_and_click",
        "undo_last" => "open_apps",
        "screenshot" | "screenshot_to_clipboard" | "screen_record" | "list_screen" => "screen_view",
        "empty_recycle_bin" => "empty_recycle_bin",
        "empty_temp_files" => "empty_temp_files",
        "restart_pc" => "restart_pc",
        "shutdown_pc" => "shutdown_pc",
        "lock" | "sleep" => "lock",
        _ => return None,
    })
}

/// Human title for a permission id (matches the Permissions screen).
pub fn permission_title(id: &str) -> &'static str {
    match id {
        "open_apps" => "Open apps and folders",
        "files" => "Files to and from the phone",
        "scripts" => "Big jobs with files",
        "type_and_click" => "Type and click",
        "screen_view" => "See the screen",
        "empty_recycle_bin" => "Empty the Recycle Bin",
        "empty_temp_files" => "Clean temporary files",
        "restart_pc" => "Restart the PC",
        "shutdown_pc" => "Shut down the PC",
        "lock" => "Lock or sleep",
        _ => "That permission",
    }
}

/// Called when SayDesk is switched off (`false`) or on. Answers what to
/// tell the user, or nothing for the usual words.
pub type PowerSink = Arc<dyn Fn(bool) -> Option<String> + Send + Sync>;

/// User settings the dispatcher enforces on every command path:
/// private mode (cloud blocked), autonomy level (ask-before gate),
/// custom instructions (for the brain prompt) and today's usage
/// counters. Persisted in `AgentConfig`; the GUI/agent layer syncs
/// them in with [`Dispatcher::sync_settings_from_config`] at startup
/// and after every settings change, and reads
/// [`Dispatcher::usage_today`] back to persist the counters.
#[derive(Debug, Clone)]
pub struct DispatcherSettings {
    pub private_mode: bool,
    pub autonomy_level: AutonomyLevel,
    pub custom_instructions: String,
    pub usage: UsageCounters,
    /// Dry run: the brain plans and shows steps, executes nothing.
    /// Stored in config extra key `dryRun`.
    pub dry_run: bool,
    /// Speak catalog results aloud (`voiceReply` extra key).
    pub voice_reply: bool,
    /// Standing show-me mode (`showOnly` extra key).
    pub annotate_only: bool,
    /// One-time consent to share the screen with a cloud AI
    /// (`cloudScreenConsent` extra key).
    pub cloud_screen_consent: bool,
    /// Pause when the user grabs mouse/keyboard (`pauseOnUserInput`
    /// extra key, default on — mirrors BrainSettings).
    pub pause_on_user_input: bool,
    /// Copied text goes to the phone and back (`clipboardSync`, off).
    pub clipboard_sync: bool,
    /// How fast the AI works on the screen (`workSpeed`).
    pub work_speed: crate::brain::WorkSpeed,
    /// Keep what the AI did, with pictures, on this PC
    /// (`keepTimeline`, on).
    pub keep_timeline: bool,
    /// Window titles / app names never captured (config
    /// `excludeCaptureApps`; enforced in masking).
    pub exclude_capture_apps: Vec<String>,
}

impl Default for DispatcherSettings {
    fn default() -> Self {
        Self {
            private_mode: false,
            autonomy_level: AutonomyLevel::default(),
            custom_instructions: String::new(),
            usage: UsageCounters::default(),
            dry_run: false,
            voice_reply: false,
            annotate_only: false,
            cloud_screen_consent: false,
            pause_on_user_input: true,
            clipboard_sync: false,
            work_speed: Default::default(),
            keep_timeline: true,
            exclude_capture_apps: Vec::new(),
        }
    }
}

impl DispatcherSettings {
    pub fn from_config(cfg: &AgentConfig) -> Self {
        let extra_bool = |key: &str| {
            cfg.extra.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
        };
        Self {
            private_mode: cfg.private_mode,
            autonomy_level: cfg.autonomy_level,
            custom_instructions: cfg.custom_instructions.clone(),
            usage: cfg.usage_today(),
            dry_run: extra_bool("dryRun"),
            voice_reply: extra_bool("voiceReply"),
            annotate_only: extra_bool("showOnly"),
            cloud_screen_consent: extra_bool("cloudScreenConsent"),
            pause_on_user_input: cfg
                .extra
                .get("pauseOnUserInput")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            clipboard_sync: extra_bool("clipboardSync"),
            work_speed: crate::brain::BrainSettings::from_agent_config(cfg).work_speed,
            keep_timeline: cfg.extra.get("keepTimeline").and_then(|v| v.as_bool()).unwrap_or(true),
            exclude_capture_apps: cfg.exclude_capture_apps.clone(),
        }
    }
    /// Write the enforced settings back into a config for saving.
    pub fn apply_to_config(&self, cfg: &mut AgentConfig) {
        cfg.private_mode = self.private_mode;
        cfg.autonomy_level = self.autonomy_level;
        cfg.custom_instructions = self.custom_instructions.clone();
        cfg.exclude_capture_apps = self.exclude_capture_apps.clone();
        cfg.usage = self.usage.for_today();
        for (key, value) in [
            ("dryRun", self.dry_run),
            ("voiceReply", self.voice_reply),
            ("showOnly", self.annotate_only),
            ("cloudScreenConsent", self.cloud_screen_consent),
            ("pauseOnUserInput", self.pause_on_user_input),
            ("clipboardSync", self.clipboard_sync),
            ("keepTimeline", self.keep_timeline),
        ] {
            cfg.extra.insert(key.to_string(), json!(value));
        }
        cfg.extra.insert("workSpeed".to_string(), json!(self.work_speed.as_str()));
    }
}

/// One running timer/reminder, for GUI/phone display.
#[derive(Debug, Clone)]
pub struct TimerInfo {
    pub id: u64,
    pub label: Option<String>,
    pub seconds: u64,
    pub remaining_seconds: u64,
}

#[derive(Debug, Clone)]
struct TimerEntry {
    id: u64,
    label: Option<String>,
    seconds: u64,
    fire_at: Instant,
}

#[derive(Default)]
struct TimerState {
    next_id: u64,
    entries: Vec<TimerEntry>,
}

/// Desk-side notice hook: called with the timer-finished message so
/// the GUI can show a toast/status line. Phone sessions always get
/// the same text as a `notice` frame through the confirm hub.
pub type NoticeSink = Arc<dyn Fn(String) + Send + Sync>;

/// A shorter job is over before the phone is in the pocket.
const TOLD_WHEN_LONGER: Duration = Duration::from_secs(6);

pub const PRIVATE_MODE_MESSAGE: &str = "Private mode is on, so nothing was sent to a cloud AI. Built-in commands still work. Turn private mode off in the PC app to use the AI brain.";

fn human_duration(seconds: u64) -> String {
    let (h, m, sec) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h} hour{}", if h == 1 { "" } else { "s" }));
    }
    if m > 0 {
        parts.push(format!("{m} minute{}", if m == 1 { "" } else { "s" }));
    }
    if sec > 0 || parts.is_empty() {
        parts.push(format!("{sec} second{}", if sec == 1 { "" } else { "s" }));
    }
    parts.join(" ")
}

pub struct Dispatcher {
    platform: Arc<dyn Platform>,
    routines: Arc<RoutineStore>,
    log: Arc<ActionLog>,
    hub: Option<Arc<ConfirmHub>>,
    planner: Mutex<Option<Arc<dyn ProviderPlanner>>>,
    live_voice: Mutex<Option<Arc<dyn crate::voice::LiveVoiceHandler>>>,
    mask_toggle: Arc<MaskToggle>,
    gate_enabled: bool,
    current: Mutex<Option<(String, CancelToken)>>,
    vision_pending: Mutex<Option<PendingVision>>,
    /// The last thing pressed without the mouse: name, place, when.
    quiet_press: Mutex<Option<(String, (i64, i64, i64, i64), Instant)>>,
    /// The numbered list an AI got last, so it can say "number 7".
    numbered: Mutex<Vec<crate::elements::ScreenItem>>,
    /// A place that did not look like the wanted thing, and when. Asked
    /// for a second time, the AI is sure.
    doubted: Mutex<Option<(String, Instant)>>,
    brain: Mutex<Option<crate::brain::BrainRuntime>>,
    brain_cancel: Mutex<Option<CancelToken>>,
    /// GUI Permissions-screen toggles, by permission id. Missing =
    /// enabled (the default for every row). A disabled toggle is a
    /// hard off on every source, including routines and
    /// brain-confirmed steps: the user turned it off on purpose.
    gui_permissions: Mutex<HashMap<String, bool>>,
    settings: Mutex<DispatcherSettings>,
    timers: Arc<Mutex<TimerState>>,
    notice_sink: Arc<Mutex<Option<NoticeSink>>>,
    /// Live brain handle when no runtime is installed (voice reply
    /// speaker, annotation events). With a runtime, its control wins.
    fallback_control: crate::brain::BrainControl,
    /// Persist usage counters (GUI layer writes config.json).
    usage_sink: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Persist a granted cloud-screen consent.
    consent_sink: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    settings_sink: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Last scroll/volume/zoom, for "a little more / আরেকটু".
    last_repeatable: Mutex<Option<LastRepeatable>>,
    /// Running screen recording, if any (ffmpeg child lives in
    /// its waiter thread; this is the stop handle + facts).
    recording: Arc<Mutex<Option<RecordingState>>>,
    /// Commands seen from phones, so a resend never runs twice.
    ledger: crate::delivery::CommandLedger,
    files: crate::files::FileDesk,
    clipboard: crate::clipboard::Shared,
    timeline: crate::timeline::Timeline,
    memory: crate::memory::Memory,
    /// One phone job at a time across every phone connection: a
    /// reconnect must not start a second job beside a running one.
    job_lock: tokio::sync::Mutex<()>,
    /// Goes up on every stop, so jobs queued before it are dropped.
    stop_epoch: AtomicU64,
    /// Port the LAN server really listens on (0 = not listening).
    lan_port: AtomicU16,
    relay_url: Mutex<Option<String>>,
    /// A phone has used the encrypted link with this pairing code, so
    /// plain connections are refused from then on.
    secure_only: AtomicBool,
    secure_sink: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    phones: crate::phones::Phones,
    /// "close" was said without an app name: what is missing, who said
    /// it and when. The next words from the same place are the answer.
    waiting_answer: Mutex<Option<(phrases::Missing, String, Instant)>>,
    /// The PC app's own Yes / No banner, for commands given at the PC.
    desk_asker: Mutex<Option<Arc<dyn crate::brain::PhoneChannel>>>,
    /// Switched off by "SayDesk, off": nothing runs until it is called.
    asleep: std::sync::atomic::AtomicBool,
    /// Told when it is switched off (false) or on (true).
    power_sink: Mutex<Option<PowerSink>>,
}

/// How long a short question waits for its answer.
const ANSWER_WINDOW: Duration = Duration::from_secs(60);

/// Commands given at the PC itself, by typing or by voice.
fn is_desk_source(source: &str) -> bool {
    source == "gui" || source.starts_with("desk")
}

/// Why a command that needed a yes was not run.
fn not_approved_message(ask: AskResult) -> &'static str {
    match ask {
        AskResult::Timeout => "No answer in time, so it was not done.",
        AskResult::NoSessions => {
            "This needs a yes from you, but no phone is connected to ask, so it was not done."
        }
        _ => "You said no, so it was not done.",
    }
}

/// One repeatable action the user can ask for again with
/// "a little more / আবার" (or reversed with "less").
#[derive(Debug, Clone)]
struct LastRepeatable {
    command: String,
    params: Map<String, Value>,
    at: Instant,
}

/// How long "a little more" still refers to the last action.
pub const REPEAT_WINDOW: Duration = Duration::from_secs(120);

#[derive(Clone)]
struct RecordingState {
    stop: CancelToken,
    path: std::path::PathBuf,
    seconds: u64,
    started: Instant,
}

impl Dispatcher {
    pub fn new(
        platform: Arc<dyn Platform>,
        routines: Arc<RoutineStore>,
        log: Arc<ActionLog>,
        hub: Option<Arc<ConfirmHub>>,
        mask_toggle: Arc<MaskToggle>,
    ) -> Arc<Self> {
        Arc::new(Self {
            platform,
            routines,
            log,
            hub,
            planner: Mutex::new(None),
            live_voice: Mutex::new(None),
            mask_toggle,
            gate_enabled: true,
            current: Mutex::new(None),
            vision_pending: Mutex::new(None),
            brain: Mutex::new(None),
            brain_cancel: Mutex::new(None),
            gui_permissions: Mutex::new(HashMap::new()),
            settings: Mutex::new(DispatcherSettings::default()),
            timers: Arc::new(Mutex::new(TimerState::default())),
            quiet_press: Mutex::new(None),
            numbered: Mutex::new(Vec::new()),
            doubted: Mutex::new(None),
            notice_sink: Arc::new(Mutex::new(None)),
            fallback_control: crate::brain::BrainControl::new(),
            usage_sink: Mutex::new(None),
            consent_sink: Mutex::new(None),
            settings_sink: Mutex::new(None),
            last_repeatable: Mutex::new(None),
            recording: Arc::new(Mutex::new(None)),
            ledger: crate::delivery::CommandLedger::default(),
            files: crate::files::FileDesk::default(),
            clipboard: crate::clipboard::Shared::default(),
            timeline: crate::timeline::Timeline::default(),
            memory: crate::memory::Memory::default(),
            job_lock: tokio::sync::Mutex::new(()),
            stop_epoch: AtomicU64::new(0),
            lan_port: AtomicU16::new(0),
            relay_url: Mutex::new(None),
            secure_only: AtomicBool::new(false),
            secure_sink: Mutex::new(None),
            phones: Default::default(),
            waiting_answer: Mutex::new(None),
            desk_asker: Mutex::new(None),
            asleep: std::sync::atomic::AtomicBool::new(false),
            power_sink: Mutex::new(None),
        })
    }

    pub fn ledger(&self) -> &crate::delivery::CommandLedger {
        &self.ledger
    }
    pub fn files(&self) -> &crate::files::FileDesk {
        &self.files
    }
    pub fn clipboard(&self) -> &crate::clipboard::Shared {
        &self.clipboard
    }
    pub fn timeline(&self) -> &crate::timeline::Timeline {
        &self.timeline
    }
    pub fn memory(&self) -> &crate::memory::Memory {
        &self.memory
    }

    /// Something the user asked for is over. What they usually want
    /// after it is offered; empty when nothing is likely.
    fn remember_job(&self, goal: &str, ok: bool, outcome: Option<&crate::brain::BrainOutcome>) -> Vec<String> {
        // What was done in private stays out of what a cloud AI is told later.
        if !self.settings().keep_timeline || self.private_mode() {
            return Vec::new();
        }
        let steps = |o: &crate::brain::BrainOutcome| {
            o.history.iter().filter(|s| s.ok && s.duration_ms > 0).map(|s| s.progress.clone()).collect()
        };
        self.memory.remember(crate::memory::Remembered {
            at: chrono::Utc::now().timestamp(),
            goal: goal.to_string(),
            ok,
            steps: outcome.map(steps).unwrap_or_default(),
            result: outcome.map(|o| o.message.clone()).unwrap_or_default(),
            smooth: outcome.is_none_or(|o| o.smooth || o.recipe_replayed),
        });
        if !ok {
            return Vec::new();
        }
        self.memory.offer(goal, outcome.map(|o| o.next.as_slice()).unwrap_or_default())
    }
    /// Take back the last file action (rename, zip, new folder, move).
    pub fn undo_last_file(&self) -> String {
        match self.log.undo_last() {
            Ok(Some(done)) => done,
            Ok(None) => "There is no file change to undo.".into(),
            Err(why) => why,
        }
    }
    /// Tell the user at the PC, and keep it in the history.
    pub fn tell(&self, event: &str, message: &str) {
        if let Some(sink) = self.notice_sink.lock().unwrap().as_ref() {
            sink(message.to_string());
        }
        self.log.log(event, "phone", Some(event), None, &Map::new(), true, message, 0);
    }
    pub fn job_lock(&self) -> &tokio::sync::Mutex<()> {
        &self.job_lock
    }
    pub fn stop_epoch(&self) -> u64 {
        self.stop_epoch.load(Ordering::SeqCst)
    }
    pub fn set_lan_port(&self, port: u16) {
        self.lan_port.store(port, Ordering::SeqCst);
    }
    pub fn lan_port(&self) -> u16 {
        self.lan_port.load(Ordering::SeqCst)
    }
    pub fn set_relay_url(&self, url: Option<String>) {
        *self.relay_url.lock().unwrap() = url;
    }
    pub fn relay_url(&self) -> Option<String> {
        self.relay_url.lock().unwrap().clone()
    }
    pub fn secure_only(&self) -> bool {
        self.secure_only.load(Ordering::SeqCst)
    }
    pub fn set_secure_only(&self, on: bool) {
        self.secure_only.store(on, Ordering::SeqCst);
    }
    pub fn set_secure_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.secure_sink.lock().unwrap() = sink;
    }
    pub fn phones(&self) -> &crate::phones::Phones {
        &self.phones
    }
    /// The phone proved it can encrypt: never fall back to plain.
    pub fn remember_secure_phone(&self) {
        if !self.secure_only.swap(true, Ordering::SeqCst) {
            self.log_connection("encrypted", "This phone now always uses the encrypted link.");
            if let Some(sink) = self.secure_sink.lock().unwrap().clone() {
                sink();
            }
        }
    }
    /// Write one connection event (never codes, rooms or text).
    pub fn log_connection(&self, event: &str, detail: &str) {
        self.log.connection(event, detail);
    }
    pub fn recent_connection(&self) -> Vec<String> {
        self.log.recent_connection()
    }

    /// Switched off by "SayDesk stop": nothing runs until it is on again.
    pub fn asleep(&self) -> bool {
        self.asleep.load(Ordering::SeqCst)
    }
    /// The app closes and opens its windows with this. It answers how
    /// SayDesk can be called back, when it knows a way of its own.
    pub fn set_power_sink(&self, sink: Option<PowerSink>) {
        *self.power_sink.lock().unwrap() = sink;
    }
    /// Off stops whatever runs. Returns what to tell the user.
    pub fn set_power(&self, on: bool) -> String {
        if !on {
            self.stop_current();
        }
        self.asleep.store(!on, Ordering::SeqCst);
        let sink = self.power_sink.lock().unwrap().clone();
        sink.and_then(|sink| sink(on)).unwrap_or_else(|| {
            if on { "SayDesk is on." } else { "SayDesk is off. Say \"SayDesk on\" when you need me." }.into()
        })
    }
    pub const OFF_MESSAGE: &'static str = "SayDesk is off. Say or write \"SayDesk on\" first.";

    /// Where to ask Yes / No for commands given at the PC.
    pub fn set_desk_asker(&self, asker: Option<Arc<dyn crate::brain::PhoneChannel>>) {
        *self.desk_asker.lock().unwrap() = asker;
    }

    /// Ask the person who gave the command: at the PC on the PC (a
    /// connected phone can answer too), from the phone on the phone.
    async fn ask_user(&self, source: &str, message: &str) -> AskResult {
        let timeout = Duration::from_secs(60);
        let desk = if is_desk_source(source) {
            self.desk_asker.lock().unwrap().clone()
        } else {
            None
        };
        match (desk, &self.hub) {
            (Some(desk), Some(hub)) if hub.session_count() > 0 => tokio::select! {
                answer = desk.confirm(message, timeout) => answer,
                answer = hub.ask("confirm", message, timeout) => answer,
            },
            (Some(desk), _) => desk.confirm(message, timeout).await,
            (None, Some(hub)) => hub.ask("confirm", message, timeout).await,
            (None, None) => AskResult::NoSessions,
        }
    }

    pub fn set_planner(&self, planner: Option<Arc<dyn ProviderPlanner>>) {
        *self.planner.lock().unwrap() = planner;
    }
    /// Set one GUI permission toggle (Permissions screen).
    pub fn set_gui_permission(&self, id: &str, enabled: bool) {
        self.gui_permissions
            .lock()
            .unwrap()
            .insert(id.to_string(), enabled);
    }
    /// Replace all GUI permission toggles from the saved config map.
    pub fn sync_gui_permissions(&self, map: &HashMap<String, bool>) {
        *self.gui_permissions.lock().unwrap() = map.clone();
    }
    pub fn gui_permission_enabled(&self, id: &str) -> bool {
        self.gui_permissions
            .lock()
            .unwrap()
            .get(id)
            .copied()
            .unwrap_or(true)
    }
    /// Err message when a command is hard-off by a GUI toggle.
    pub fn gui_permission_block(&self, name: &str) -> Option<String> {
        // vision_click also needs to see the screen to find its target.
        let ids: &[&str] = if name == "vision_click" || name == "screenshot_to_clipboard" {
            &["type_and_click", "screen_view"]
        } else {
            match permission_id_for(name) {
                Some(id) => return self.block_for(id),
                None => return None,
            }
        };
        ids.iter().find_map(|id| self.block_for(id))
    }
    fn block_for(&self, id: &str) -> Option<String> {
        if self.gui_permission_enabled(id) {
            None
        } else {
            Some(format!(
                "\"{}\" is turned off. Turn it on in Permissions on the PC if you want it.",
                permission_title(id)
            ))
        }
    }


    // ---- settings: private mode, autonomy, instructions, usage ----

    /// Sync enforced settings from the persisted config. Call at
    /// startup and after every settings change (same pattern as
    /// `sync_gui_permissions`).
    pub fn sync_settings_from_config(&self, cfg: &AgentConfig) {
        *self.settings.lock().unwrap() = DispatcherSettings::from_config(cfg);
    }
    pub fn settings(&self) -> DispatcherSettings {
        let mut settings = self.settings.lock().unwrap().clone();
        settings.usage = settings.usage.for_today();
        settings
    }
    pub fn set_private_mode(&self, enabled: bool) {
        self.settings.lock().unwrap().private_mode = enabled;
    }
    pub fn private_mode(&self) -> bool {
        self.settings.lock().unwrap().private_mode
    }
    pub fn set_autonomy_level(&self, level: AutonomyLevel) {
        self.settings.lock().unwrap().autonomy_level = level;
    }
    pub fn autonomy_level(&self) -> AutonomyLevel {
        self.settings.lock().unwrap().autonomy_level
    }
    pub fn set_custom_instructions(&self, text: &str) {
        self.settings.lock().unwrap().custom_instructions =
            text.trim().chars().take(crate::config::MAX_CUSTOM_INSTRUCTIONS_CHARS).collect();
    }
    /// Raw standing instructions as stored (may be empty).
    pub fn custom_instructions(&self) -> String {
        self.settings.lock().unwrap().custom_instructions.clone()
    }
    /// Standing instructions ready to append to a brain system
    /// prompt; `None` when none are stored.
    pub fn custom_instructions_for_prompt(&self) -> Option<String> {
        let mut cfg = AgentConfig::default();
        cfg.custom_instructions = self.custom_instructions();
        cfg.custom_instructions_for_prompt()
    }
    /// Today's usage counters. Persist them back into the config
    /// (they are incremented here on every dispatched command).
    pub fn usage_today(&self) -> UsageCounters {
        self.settings.lock().unwrap().usage.for_today()
    }
    /// Count one live voice session starting today. The live-voice
    /// layer calls this when a session starts; returns the updated
    /// counters so it can show "session N today" and persist them.
    pub fn record_live_session_started(&self) -> UsageCounters {
        let mut settings = self.settings.lock().unwrap();
        settings.usage.record_live_session();
        settings.usage.for_today()
    }
    fn record_command_today(&self) {
        self.settings.lock().unwrap().usage.record_command();
    }

    /// Desk GUI hook for timer-finished notices (toast/status).
    pub fn set_notice_sink(&self, sink: Option<NoticeSink>) {
        *self.notice_sink.lock().unwrap() = sink;
    }

    /// Running timers, soonest first.
    pub fn running_timers(&self) -> Vec<TimerInfo> {
        let now = Instant::now();
        let mut infos: Vec<TimerInfo> = self
            .timers
            .lock()
            .unwrap()
            .entries
            .iter()
            .map(|e| TimerInfo {
                id: e.id,
                label: e.label.clone(),
                seconds: e.seconds,
                remaining_seconds: e.fire_at.saturating_duration_since(now).as_secs(),
            })
            .collect();
        infos.sort_by_key(|t| t.remaining_seconds);
        infos
    }

    pub fn dry_run(&self) -> bool {
        self.settings.lock().unwrap().dry_run
    }
    pub fn voice_reply(&self) -> bool {
        self.settings.lock().unwrap().voice_reply
    }
    pub fn cloud_screen_consent(&self) -> bool {
        self.settings.lock().unwrap().cloud_screen_consent
    }
    /// Record a granted one-time cloud-screen consent and ask the
    /// GUI layer to persist it.
    pub fn grant_cloud_screen_consent(&self) {
        self.settings.lock().unwrap().cloud_screen_consent = true;
        if let Some(sink) = self.consent_sink.lock().unwrap().clone() {
            sink();
        }
    }
    pub fn set_usage_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.usage_sink.lock().unwrap() = sink;
    }
    pub fn set_consent_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.consent_sink.lock().unwrap() = sink;
    }
    /// Phone settings_update persistence: the GUI layer saves the
    /// config (dispatcher.settings().apply_to_config) when this fires.
    pub fn set_settings_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.settings_sink.lock().unwrap() = sink;
    }
    pub fn persist_settings(&self) {
        if let Some(sink) = self.settings_sink.lock().unwrap().clone() {
            sink();
        }
    }
    /// Settings as the phone sees them (settings_request reply and
    /// settings_update acknowledgement share this shape).
    pub fn settings_json(&self) -> Value {
        let s = self.settings();
        json!({
            "privateMode": s.private_mode,
            "autonomy": s.autonomy_level.as_str(),
            "autonomyLevel": s.autonomy_level.as_str(),
            "voiceReply": s.voice_reply,
            "speakReplies": s.voice_reply,
            "customInstructions": s.custom_instructions,
            "annotateOnly": s.annotate_only,
            "pauseOnUserInput": s.pause_on_user_input,
            "clipboardSync": s.clipboard_sync,
            "workSpeed": s.work_speed.as_str(),
            "keepTimeline": s.keep_timeline,
            "dryRun": s.dry_run,
            "cloudScreenConsent": s.cloud_screen_consent,
            "excludeCaptureApps": s.exclude_capture_apps,
            "commandsToday": s.usage.commands_today,
            "liveSessionsToday": s.usage.live_sessions_today,
            "date": s.usage.date,
        })
    }
    /// Apply a partial phone settings_update. Unknown keys and
    /// wrong types are ignored; returns the full current settings.
    pub fn apply_settings_update(&self, update: &Map<String, Value>) -> Value {
        {
            let mut s = self.settings.lock().unwrap();
            if let Some(v) = update.get("privateMode").and_then(|v| v.as_bool()) {
                s.private_mode = v;
            }
            if let Some(v) = update
                .get("autonomy")
                .or_else(|| update.get("autonomyLevel"))
                .and_then(|v| v.as_str())
            {
                if let Some(level) = AutonomyLevel::from_str_loose(v) {
                    s.autonomy_level = level;
                }
            }
            if let Some(v) = update
                .get("voiceReply")
                .or_else(|| update.get("speakReplies"))
                .and_then(|v| v.as_bool())
            {
                s.voice_reply = v;
            }
            if let Some(v) = update.get("customInstructions").and_then(|v| v.as_str()) {
                s.custom_instructions = v
                    .trim()
                    .chars()
                    .take(crate::config::MAX_CUSTOM_INSTRUCTIONS_CHARS)
                    .collect();
            }
            if let Some(v) = update.get("annotateOnly").and_then(|v| v.as_bool()) {
                s.annotate_only = v;
            }
            if let Some(v) = update.get("pauseOnUserInput").and_then(|v| v.as_bool()) {
                s.pause_on_user_input = v;
            }
            if let Some(v) = update
                .get("workSpeed")
                .and_then(|v| v.as_str())
                .and_then(crate::brain::WorkSpeed::parse)
            {
                s.work_speed = v;
            }
            if let Some(v) = update.get("clipboardSync").and_then(|v| v.as_bool()) {
                s.clipboard_sync = v;
            }
            if let Some(v) = update.get("keepTimeline").and_then(|v| v.as_bool()) {
                s.keep_timeline = v;
            }
            if let Some(v) = update.get("dryRun").and_then(|v| v.as_bool()) {
                s.dry_run = v;
            }
            if update.contains_key("excludeCaptureApps") {
                s.exclude_capture_apps =
                    crate::masking::parse_exclude_apps(update.get("excludeCaptureApps"));
            }
        }
        self.persist_settings();
        self.settings_json()
    }
    /// Ask the GUI layer to persist today's usage counters now.
    pub fn persist_usage(&self) {
        if let Some(sink) = self.usage_sink.lock().unwrap().clone() {
            sink();
        }
    }
    /// The live brain handle: redirect / pause / resume / annotate /
    /// events. The runtime's control when a brain is installed, so
    /// the GUI and the loop always share one handle.
    pub fn brain_control(&self) -> crate::brain::BrainControl {
        match self.brain.lock().unwrap().as_ref() {
            Some(runtime) => runtime.control(),
            None => self.fallback_control.clone(),
        }
    }
    /// Current brain config (settings + control), for provider
    /// refreshes that must carry both over to the new runtime.
    pub fn brain_config(&self) -> Option<crate::brain::BrainConfig> {
        self.brain.lock().unwrap().as_ref().map(|r| r.config.clone())
    }
    /// Push persisted settings into the installed brain runtime
    /// (mouse speed, monitor, voice reply, pause-on-input, ...)
    /// without rebuilding the router. Control and pause timings
    /// already on the runtime are preserved.
    pub fn apply_brain_settings_from_config(&self, cfg: &AgentConfig) {
        if let Some(runtime) = self.brain.lock().unwrap().as_mut() {
            let mut settings = crate::brain::BrainSettings::from_agent_config(cfg);
            settings.pause_idle_resume = runtime.config.settings.pause_idle_resume;
            settings.pause_max = runtime.config.settings.pause_max;
            runtime.config.settings = settings;
        }
    }
    /// A new free-text instruction while the brain is running
    /// redirects the running task instead of queueing a second one.
    /// Parsed built-in commands (stop, volume, ...) are not
    /// instructions and return false so they run as themselves.
    pub fn redirect_if_running(&self, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() || !matches!(phrases::read(text), phrases::Reading::Unknown) {
            return false;
        }
        let control = self.brain_control();
        control.is_running() && control.redirect(text)
    }

    pub fn set_live_voice(&self, handler: Option<Arc<dyn crate::voice::LiveVoiceHandler>>) {
        *self.live_voice.lock().unwrap() = handler;
    }
    pub fn live_voice(&self) -> Option<Arc<dyn crate::voice::LiveVoiceHandler>> {
        self.live_voice.lock().unwrap().clone()
    }
    pub fn planner_name(&self) -> Option<String> {
        self.planner.lock().unwrap().as_ref().map(|p| p.name().to_string())
    }

    /// Connect the agent-loop brain (strongest-first provider router
    /// + recipes). When set, unknown free text runs the brain loop
    /// (screenshot -> one action -> verify) instead of the one-shot
    /// planner; the planner remains the fallback when no brain is
    /// connected and no recipe matches.
    pub fn set_brain(&self, brain: Option<crate::brain::BrainRuntime>) {
        *self.brain.lock().unwrap() = brain;
    }
    /// "AI: ChatGPT" / "Brain: Gemini free - ..." for GUI status.
    pub fn brain_status_line(&self) -> Option<String> {
        self.brain.lock().unwrap().as_ref().map(|b| b.status_line())
    }
    pub fn brain_connected(&self) -> bool {
        self.brain
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|b| b.router.has_brain())
    }

    /// Run one goal through the brain loop directly (phone surface).
    /// Stop via the usual stop command.
    pub async fn execute_brain_goal(&self, goal: &str) -> CommandResult {
        self.execute_brain_goal_from(goal, crate::brain::GoalSource::Phone, None)
            .await
    }

    /// Dual-mode entry: desk voice (push-to-talk hotkey), desk type
    /// (Windows app input box) and phone goals all run the identical
    /// brain pipeline. `desk_channel` is the GUI surface for
    /// progress/confirmation/clarification; desk goals also mirror
    /// progress to the phone and either surface can answer.
    pub async fn execute_brain_goal_from(
        &self,
        goal: &str,
        source: crate::brain::GoalSource,
        desk_channel: Option<Arc<dyn crate::brain::PhoneChannel>>,
    ) -> CommandResult {
        let request = CommandRequest::new_text(goal);
        let started = Instant::now();
        if self.asleep() {
            return CommandResult::err(&request.id, Some("brain"), "asleep", Self::OFF_MESSAGE, None);
        }
        // A new instruction while a task runs changes that task at
        // its next step; it never starts a second loop beside it.
        {
            let control = self.brain_control();
            if control.is_running() && control.redirect(goal) {
                let result = CommandResult::ok(
                    &request.id, "brain",
                    format!("OK, changing to: {}", goal.trim()),
                    Some(json!({"redirected": true})),
                );
                self.log_result(&request, source.as_str(), Some("brain"),
                    &Map::new(), &result, started);
                return result;
            }
        }
        let runtime = self.brain.lock().unwrap().clone();
        match runtime {
            Some(runtime) => {
                let result = self
                    .run_brain(&request, source, desk_channel, goal, runtime)
                    .await;
                self.log_result(
                    &request,
                    source.as_str(),
                    Some("brain"),
                    &Map::new(),
                    &result,
                    started,
                );
                result
            }
            None => CommandResult::err(
                &request.id, Some("brain"), "no_brain",
                "No AI brain is connected yet. Connect ChatGPT, Claude or Gemini in the PC app.",
                None,
            ),
        }
    }

    async fn run_brain(
        &self,
        request: &CommandRequest,
        source: crate::brain::GoalSource,
        desk_channel: Option<Arc<dyn crate::brain::PhoneChannel>>,
        goal: &str,
        mut runtime: crate::brain::BrainRuntime,
    ) -> CommandResult {
        // Enforced user settings travel into the loop: private mode
        // (cloud brains never see the screen; recipes/local only),
        // autonomy level and custom instructions. Only these three
        // fields are overwritten, so brain-only settings the GUI set
        // on the runtime (mouse speed, monitor, voice reply, ...)
        // survive.
        {
            let settings = self.settings();
            let mut cfg = AgentConfig::default();
            settings.apply_to_config(&mut cfg);
            let bridged = crate::brain::BrainSettings::from_agent_config(&cfg);
            runtime.config.settings.private_mode = bridged.private_mode;
            runtime.config.settings.autonomy = bridged.autonomy;
            runtime.config.settings.custom_instructions = bridged.custom_instructions;
            runtime.config.memory = match settings.keep_timeline {
                true => self.memory.for_the_ai(goal, chrono::Utc::now().timestamp()),
                false => Vec::new(),
            };
        }
        use crate::brain::{
            run_brain_loop, BrainDeps, BrainStatus, DispatcherExecutor, DispatcherPhone,
            DispatcherScreen, DualSurfaceChannel,
        };
        let cancel = CancelToken::new();
        *self.brain_cancel.lock().unwrap() = Some(cancel.clone());
        let screen = DispatcherScreen(self);
        let executor = DispatcherExecutor(self);
        // Progress/clarification: originating surface + phone.
        let phone = DualSurfaceChannel::new(
            source,
            desk_channel,
            Some(Box::new(DispatcherPhone(self))),
        );
        // One-time consent before the screen first goes to a cloud
        // AI. Local-only brains, private mode and saved recipes
        // never share the screen, so they never ask.
        let cloud_brain = runtime
            .router
            .connected()
            .iter()
            .any(|p| !p.identity().local);
        if cloud_brain
            && !runtime.config.settings.private_mode
            && !self.cloud_screen_consent()
            && runtime.recipes.find(goal).is_none()
        {
            use crate::brain::PhoneChannel as _;
            let ask = phone
                .confirm(
                    "SayDesk will send screenshots of this PC to your cloud AI so it can see where to click. Private screens stay hidden. Allow this? You will only be asked once.",
                    Duration::from_secs(120),
                )
                .await;
            if ask == AskResult::Approved {
                self.grant_cloud_screen_consent();
            } else {
                *self.brain_cancel.lock().unwrap() = None;
                return CommandResult::err(
                    &request.id, Some("brain"), "permission_denied",
                    "OK, your screen was not shared, so the AI could not look. Built-in commands still work. Allow screen sharing in the PC app (Settings) when you want AI help.",
                    None,
                );
            }
        }
        // Dry run: plan and show the steps, execute nothing.
        if self.dry_run() {
            let result = self
                .dry_run_brain(request, source, &phone, goal, &runtime, &cancel)
                .await;
            *self.brain_cancel.lock().unwrap() = None;
            return result;
        }
        let began = Instant::now();
        if self.settings().keep_timeline {
            self.timeline.begin(goal);
        }
        let mut outcome = run_brain_loop(
            goal,
            &BrainDeps {
                source,
                router: &runtime.router,
                screen: &screen,
                executor: &executor,
                phone: &phone,
                recipes: Some(runtime.recipes.as_ref()),
                config: &runtime.config,
                cancel: &cancel,
            },
        )
        .await;
        *self.brain_cancel.lock().unwrap() = None;
        let long = began.elapsed() >= TOLD_WHEN_LONGER;
        let picture = match outcome.steps_taken > 0 && (long || self.settings().keep_timeline) {
            true => {
                let monitor = runtime.config.settings.monitor.capture_param();
                screen.picture(&monitor, 720, 70).await.ok().filter(|p| !p.masked)
            }
            false => None,
        };
        let good = outcome.status.is_success();
        self.timeline.end(good, &outcome.message, picture.as_ref());
        if outcome.status != BrainStatus::Stopped {
            outcome.next = self.remember_job(goal, good, Some(&outcome));
            Self::add_next(source.as_str(), &outcome.next, &mut outcome.message);
        }
        if long && outcome.status != BrainStatus::Stopped {
            self.tell_phones_it_is_done(goal, good, &outcome.message, picture.as_ref());
        }
        let data = outcome.to_json();
        if outcome.status.is_success() {
            CommandResult::ok(&request.id, "brain", outcome.message, Some(data))
        } else {
            let code = match outcome.status {
                BrainStatus::Stopped => "cancelled",
                BrainStatus::Denied => "permission_denied",
                BrainStatus::NoBrain => "no_brain",
                BrainStatus::ProviderError => "provider_error",
                _ => "brain_failed",
            };
            CommandResult::err(&request.id, Some("brain"), code, outcome.message, Some(data))
        }
    }
    /// A long job is over: a phone in the pocket shows a notification
    /// with the last picture.
    fn tell_phones_it_is_done(
        &self,
        goal: &str,
        ok: bool,
        message: &str,
        picture: Option<&crate::platform::Capture>,
    ) {
        use base64::Engine;
        let Some(hub) = self.hub() else { return };
        let mut done = json!({"type": "task_done", "ok": ok, "message": message,
                              "goal": goal.chars().take(120).collect::<String>()});
        if let Some(picture) = picture {
            done["image"] = json!(base64::engine::general_purpose::STANDARD.encode(&picture.bytes));
        }
        hub.broadcast(&done.to_string());
    }

    /// Dry run: ask the brain for its plan step by step against the
    /// current screenshot, show each step, execute none of them.
    /// History tells the brain to assume each step worked, so the
    /// plan can run to its natural end (Done / Cannot / Ask).
    async fn dry_run_brain(
        &self,
        request: &CommandRequest,
        source: crate::brain::GoalSource,
        phone: &crate::brain::DualSurfaceChannel<'_>,
        goal: &str,
        runtime: &crate::brain::BrainRuntime,
        cancel: &CancelToken,
    ) -> CommandResult {
        use crate::brain::{
            system_prompt_with, BrainAction, PhoneChannel as _, ScreenSource as _,
            StepRecord, StepRequest,
        };
        let private = runtime.config.settings.private_mode;
        if private && !runtime.router.has_local_brain() {
            return CommandResult::err(
                &request.id, Some("brain"), "private_mode", PRIVATE_MODE_MESSAGE, None,
            );
        }
        if !runtime.router.has_brain() {
            return CommandResult::err(
                &request.id, Some("brain"), "no_brain",
                "No AI brain is connected yet. Connect ChatGPT, Claude or Gemini in the PC app.",
                None,
            );
        }
        phone.progress("Dry run: planning only, nothing will be done on this PC.");
        let screen_source = crate::brain::DispatcherScreen(self);
        let monitor = runtime.config.settings.monitor.capture_param();
        let (screen, screen_note) = match screen_source.capture_monitor(&monitor).await {
            Ok(capture) if !capture.masked => (Some(capture), None),
            Ok(_) => (None, Some("The screen is private right now, so no screenshot was taken.".to_string())),
            Err(e) => (None, Some(e.message)),
        };
        let max_steps = runtime.config.max_steps.clamp(1, 12);
        let prompt = system_prompt_with(
            max_steps,
            &runtime.config.settings.custom_instructions,
        );
        let mut history: Vec<StepRecord> = Vec::new();
        let mut steps: Vec<String> = Vec::new();
        for step in 1..=max_steps {
            if cancel.cancelled() {
                return CommandResult::err(
                    &request.id, Some("brain"), "cancelled",
                    "Dry run stopped. Nothing was done.", None,
                );
            }
            let step_request = StepRequest {
                goal: goal.to_string(),
                source,
                screen: screen.clone(),
                screen_note: screen_note.clone(),
                history: history.clone(),
                step,
                max_steps,
                system_prompt: prompt.clone(),
                items: Vec::new(),
                words: Vec::new(),
                screen_rect: (0, 0, 1000, 1000),
                window: None,
                notes: Vec::new(),
                listener: None,
                memory: Vec::new(),
                guides: Vec::new(),
                hard: false,
            };
            let step_started = Instant::now();
            let asked = runtime.router.plan_step_filtered(&step_request, private);
            let Some(answer) = crate::brain::with_cancel(asked, cancel).await else { continue };
            let (decision, _identity) = match answer {
                Ok(pair) => pair,
                Err(err) => {
                    return CommandResult::err(
                        &request.id, Some("brain"), "provider_error",
                        err.user_message(),
                        Some(json!({"dryRun": true, "steps": steps})),
                    );
                }
            };
            let label = decision.progress_label();
            match &decision.action {
                BrainAction::Done { message } => {
                    let listing = if steps.is_empty() {
                        "Dry run: the AI says nothing needs doing.".to_string()
                    } else {
                        format!(
                            "Dry run plan (nothing was done):\n{}\n{}",
                            steps
                                .iter()
                                .enumerate()
                                .map(|(i, s)| format!("{}. {s}", i + 1))
                                .collect::<Vec<_>>()
                                .join("\n"),
                            message
                        )
                    };
                    phone.progress(&listing);
                    return CommandResult::ok(
                        &request.id, "brain", listing,
                        Some(json!({"dryRun": true, "steps": steps})),
                    );
                }
                BrainAction::Cannot { message } => {
                    phone.progress(message);
                    return CommandResult::err(
                        &request.id, Some("brain"), "brain_failed",
                        format!("Dry run: {message}"),
                        Some(json!({"dryRun": true, "steps": steps})),
                    );
                }
                BrainAction::Ask { question } => {
                    let text = format!(
                        "Dry run plan so far:\n{}\nThen it would ask you: {question}",
                        steps
                            .iter()
                            .enumerate()
                            .map(|(i, s)| format!("{}. {s}", i + 1))
                            .collect::<Vec<_>>()
                            .join("\n")
                    );
                    phone.progress(&text);
                    return CommandResult::ok(
                        &request.id, "brain", text,
                        Some(json!({"dryRun": true, "steps": steps})),
                    );
                }
                action => {
                    steps.push(label.clone());
                    phone.progress_step(
                        &format!("Dry run step {step}: {label} (not done)"),
                        step,
                        max_steps,
                        Some(step_started.elapsed().as_millis() as u64),
                    );
                    history.push(StepRecord {
                        step,
                        action: serde_json::to_value(action).unwrap_or(Value::Null),
                        progress: label,
                        result: "Dry run: this step was NOT executed. Assume it worked and give the next step.".to_string(),
                        ok: true,
                        screen_changed: None,
                        duration_ms: step_started.elapsed().as_millis() as u64,
                    });
                }
            }
        }
        let listing = format!(
            "Dry run plan (nothing was done):\n{}",
            steps
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{}. {s}", i + 1))
                .collect::<Vec<_>>()
                .join("\n")
        );
        phone.progress(&listing);
        CommandResult::ok(
            &request.id, "brain", listing,
            Some(json!({"dryRun": true, "steps": steps})),
        )
    }

    pub fn routines(&self) -> &Arc<RoutineStore> {
        &self.routines
    }
    pub fn platform(&self) -> &Arc<dyn Platform> {
        &self.platform
    }
    pub fn hub(&self) -> Option<&Arc<ConfirmHub>> {
        self.hub.as_ref()
    }

    pub fn stop_current(&self) -> Option<String> {
        self.stop_epoch.fetch_add(1, Ordering::SeqCst);
        // Stop works at any moment, including mid brain-loop
        // and mid screen-recording.
        let brain = self.brain_cancel.lock().unwrap().clone();
        if let Some(token) = &brain {
            token.cancel();
        }
        let recording = self.stop_recording();
        let current = self.current.lock().unwrap().clone();
        match current {
            Some((name, token)) => {
                token.cancel();
                Some(name)
            }
            None if recording.is_some() => Some("screen recording".to_string()),
            None => brain.map(|_| "brain task".to_string()),
        }
    }

    /// End a running screen recording early (the file is kept).
    /// Returns where it is saving, or `None` if none is running.
    pub fn stop_recording(&self) -> Option<std::path::PathBuf> {
        let guard = self.recording.lock().unwrap();
        guard.as_ref().map(|rec| {
            rec.stop.cancel();
            rec.path.clone()
        })
    }

    /// The running recording's facts, for status display.
    pub fn recording_status(&self) -> Option<(std::path::PathBuf, u64, u64)> {
        self.recording.lock().unwrap().as_ref().map(|rec| {
            (
                rec.path.clone(),
                rec.seconds,
                rec.started.elapsed().as_secs(),
            )
        })
    }

    /// Main entry: structured or free-text request (v1 ExecuteAsync).
    pub async fn execute(&self, request: CommandRequest, source: &str) -> CommandResult {
        let started = Instant::now();
        let mut request = request;
        let mut offered = false;
        // "Yes" to what was offered after the last job.
        if request.command.as_deref().is_none_or(|c| c.trim().is_empty()) && self.waiting_answer.lock().unwrap().is_none() {
            match request.text.as_deref().and_then(|said| self.memory.answer(said)) {
                Some(crate::memory::Answer::Do(next)) => {
                    offered = true;
                    request.text = Some(next);
                }
                Some(crate::memory::Answer::No) => {
                    let result = CommandResult::ok(&request.id, "offer", "OK.".to_string(), None);
                    self.log_result(&request, source, Some("offer"), &Map::new(), &result, started);
                    return result;
                }
                None => {}
            }
        }
        let mut command_name: Option<String> = request.command.clone();
        let mut params: Map<String, Value> = request.params.clone();

        if command_name.as_deref().map_or(true, |c| c.trim().is_empty()) {
            let text = request.text.clone().unwrap_or_default();
            if text.trim().is_empty() {
                let result = CommandResult::err(
                    &request.id, None, "empty_request",
                    "Say or type a command first.", None,
                );
                self.log_result(&request, source, None, &params, &result, started);
                return result;
            }
            let known_keys: Vec<String> = self
                .routines
                .list()
                .0
                .iter()
                .map(|r| r.key.clone())
                .collect();
            if let Some((cmd, p)) = routine_text_command(&text, &known_keys) {
                command_name = Some(cmd);
                params = p;
            } else {
                match self.understand(&text, source) {
                    phrases::Reading::Run(mut steps) if steps.len() == 1 => {
                        let step = steps.remove(0);
                        command_name = Some(step.command);
                        params = step.params;
                    }
                    phrases::Reading::Run(steps) => {
                        let mut result = self.execute_steps(&request, source, steps, started).await;
                        self.remember_command(&text, source, &mut result);
                        return result;
                    }
                    phrases::Reading::Ask(missing) => {
                        *self.waiting_answer.lock().unwrap() =
                            Some((missing, source.to_string(), Instant::now()));
                        let result = CommandResult::err(
                            &request.id, None, "need_answer", missing.question(),
                            Some(json!({"question": missing.question()})),
                        );
                        self.log_result(&request, source, None, &params, &result, started);
                        return result;
                    }
                    phrases::Reading::Unknown => {
                        return self.ask_ai(&request, source, &text, started).await;
                    }
                }
            }
        }

        let name = command_name.unwrap_or_default().trim().to_lowercase();
        let mut result = self.execute_named(&request, source, &name, params, started).await;
        // "open the status page" is not an app name: a connected AI
        // can look at the screen and do it. If the AI cannot either,
        // the first answer is the useful one.
        // What the AI offered ("Open New order") means the page it saw.
        let no_app = result.error.as_deref() == Some("app_not_found");
        if (no_app || (offered && !result.ok)) && self.can_ask_ai() {
            let text = request.text.as_deref().unwrap_or("");
            if offered || text.split_whitespace().count() >= 3 {
                let retry = self.ask_ai(&request, source, text, Instant::now()).await;
                if retry.error.as_deref() != Some("provider_error") {
                    return retry;
                }
            }
        }
        // Built-in commands are part of the habit too: "open my browser",
        // then a search. Those that only steer something are not.
        const NO_JOB: &[&str] = &["stop", "repeat_last", "volume", "mouse_scroll", "key_press", "saydesk_off", "undo", "brain"];
        if let Some(text) = request.text.clone().filter(|_| !NO_JOB.contains(&name.as_str())) {
            self.remember_command(&text, source, &mut result);
        }
        result
    }

    /// A built-in command that worked, in the user's words.
    pub fn remember_command(&self, said: &str, source: &str, result: &mut CommandResult) {
        if !result.ok {
            return;
        }
        let next = self.remember_job(said, true, None);
        if next.is_empty() {
            return;
        }
        Self::add_next(source, &next, &mut result.message);
        if let Some(data) = result.data.get_or_insert_with(|| json!({})).as_object_mut() {
            data.insert("next".into(), json!(next));
        }
    }

    /// The PC shows buttons for what may come next; a phone reads it.
    fn add_next(source: &str, next: &[String], message: &mut String) {
        if let Some(first) = next.first().filter(|_| !is_desk_source(source)) {
            message.push_str(&format!("\nNext? Say \"yes\": {first}"));
        }
    }

    /// Read a sentence, or take it as the answer to "Which app?".
    fn understand(&self, text: &str, source: &str) -> phrases::Reading {
        let waiting = self.waiting_answer.lock().unwrap().take();
        let reading = phrases::read(text);
        if let Some((missing, asked, at)) = waiting {
            let stop = matches!(&reading, phrases::Reading::Run(steps)
                if steps.iter().any(|s| s.command == "stop"));
            if asked == source && at.elapsed() < ANSWER_WINDOW && !stop {
                if let Some(command) = missing.answer(text) {
                    return phrases::Reading::Run(vec![command]);
                }
            }
        }
        // For "play X" SayDesk alone can only open the search page;
        // an AI can press play.
        if self.can_ask_ai() && phrases::better_with_ai(text) {
            return phrases::Reading::Unknown;
        }
        reading
    }

    fn can_ask_ai(&self) -> bool {
        let private = self.private_mode();
        self.brain.lock().unwrap().as_ref().is_some_and(|b| {
            if private { b.router.has_local_brain() } else { b.router.has_brain() }
        })
    }

    /// Run the steps of one sentence in order. Every step passes the
    /// same permission checks as a command said alone, and the first
    /// one that fails stops the rest.
    async fn execute_steps(
        &self,
        request: &CommandRequest,
        source: &str,
        steps: Vec<parser::ParsedCommand>,
        _started: Instant,
    ) -> CommandResult {
        let epoch = self.stop_epoch();
        let total = steps.len();
        let mut done: Vec<String> = Vec::new();
        let mut last_data = None;
        for (index, step) in steps.into_iter().enumerate() {
            if self.stop_epoch() != epoch {
                return CommandResult::err(
                    &request.id, Some("steps"), "cancelled",
                    format!("Stopped after step {index} of {total}."), None,
                );
            }
            let result = self
                .execute_named(request, source, &step.command, step.params, Instant::now())
                .await;
            if !result.ok {
                if done.is_empty() {
                    return result;
                }
                return CommandResult::err(
                    &request.id, Some("steps"),
                    result.error.as_deref().unwrap_or("step_failed"),
                    format!("{} Then it stopped: {}", done.join(" "), result.message),
                    result.data,
                );
            }
            let mut message = result.message.trim().to_string();
            if !message.ends_with(['.', '!', '?']) {
                message.push('.');
            }
            done.push(message);
            let asks = result.data.as_ref()
                .and_then(|d| d.get("needsConfirmation"))
                .and_then(|v| v.as_bool()) == Some(true);
            last_data = result.data.or(last_data);
            if asks && index + 1 < total {
                done.push("The steps after this were not done; say them again after your answer.".into());
                break;
            }
        }
        CommandResult::ok(&request.id, "steps", done.join(" "), last_data)
    }

    /// Not a built-in command: the AI does it, or the user hears
    /// plainly why it could not.
    async fn ask_ai(
        &self,
        request: &CommandRequest,
        source: &str,
        text: &str,
        started: Instant,
    ) -> CommandResult {
        let params = request.params.clone();
        if self.asleep() {
            let result = CommandResult::err(&request.id, None, "asleep", Self::OFF_MESSAGE, None);
            self.log_result(request, source, None, &params, &result, started);
            return result;
        }
        // A goal given at the PC shows its progress and questions there.
        let desk = if is_desk_source(source) {
            self.desk_asker.lock().unwrap().clone()
        } else {
            None
        };
        if self.private_mode() && self.brain.lock().unwrap().is_none() {
            // Private mode with no brain loop wired: the one-shot
            // planner is a cloud provider, so it stays blocked.
            // (With a brain runtime, the loop below runs saved
            // recipes / a local brain only.)
            let result = CommandResult::err(
                &request.id, None, "private_mode", PRIVATE_MODE_MESSAGE,
                Some(json!({"suggestions": parser::suggest(text)})),
            );
            self.log_result(request, source, None, &params, &result, started);
            return result;
        } else {
            // Unknown text: the agent-loop brain runs first when
            // connected (or a saved recipe matches); the one-shot
            // provider planner MUST still be tried when no brain
            // is connected, before giving up.
            let control = self.brain_control();
            if control.is_running() && control.redirect(text.trim()) {
                let result = CommandResult::ok(
                    &request.id, "brain",
                    format!("OK, changing to: {}", text.trim()),
                    Some(json!({"redirected": true})),
                );
                self.log_result(request, source, Some("brain"), &params, &result, started);
                return result;
            }
            let brain_runtime = self.brain.lock().unwrap().clone();
            if let Some(runtime) = brain_runtime {
                let result = self
                    .run_brain(
                        request,
                        crate::brain::GoalSource::from_source_str(source),
                        desk,
                        text,
                        runtime,
                    )
                    .await;
                let no_brain = result.error.as_deref() == Some("no_brain");
                if !no_brain
                    || self.private_mode()
                    || self.planner.lock().unwrap().is_none()
                {
                    self.log_result(request, source, Some("brain"), &params, &result, started);
                    return result;
                }
            }
            let planner = self.planner.lock().unwrap().clone();
            match planner {
                Some(planner) => match planner.plan(text).await {
                    PlanOutcome::Plan { steps, message } => {
                        return self
                            .execute_plan(request, source, steps, message, started)
                            .await;
                    }
                    PlanOutcome::Cannot { message } => {
                        let result = CommandResult::err(
                            &request.id, None, "not_understood", message,
                            Some(json!({"suggestions": parser::suggest(text)})),
                        );
                        self.log_result(request, source, None, &params, &result, started);
                        return result;
                    }
                    PlanOutcome::Error(err) => {
                        let result = CommandResult::err(
                            &request.id, None, "provider_error",
                            err.user_message(),
                            Some(json!({
                                "providerError": err.to_json(),
                                "suggestions": parser::suggest(text),
                            })),
                        );
                        self.log_result(request, source, None, &params, &result, started);
                        return result;
                    }
                    PlanOutcome::NoProvider => {
                        return self.not_understood(request, source, text, &params, started);
                    }
                },
                None => {
                    return self.not_understood(request, source, text, &params, started);
                }
            }
        }
    }

    fn not_understood(
        &self,
        request: &CommandRequest,
        source: &str,
        text: &str,
        params: &Map<String, Value>,
        started: Instant,
    ) -> CommandResult {
        let suggestions = parser::suggest(text);
        let result = CommandResult::err(
            &request.id,
            None,
            "not_understood",
            "That command is not in the built-in list. Connect Gemini or ChatGPT in the PC app to use new commands like this.",
            Some(json!({"suggestions": suggestions})),
        );
        self.log_result(request, source, None, params, &result, started);
        result
    }

    /// Structured execution entry (live-voice function calls, plan steps).
    pub async fn execute_structured(
        &self,
        command: &str,
        params: Map<String, Value>,
        source: &str,
    ) -> CommandResult {
        let request = CommandRequest {
            id: short_id(),
            command: Some(command.to_string()),
            text: None,
            params: params.clone(),
        };
        let started = Instant::now();
        self.execute_named(&request, source, &command.trim().to_lowercase(), params, started)
            .await
    }

    /// Live-voice function-call entry: name + JSON args -> JSON result
    /// the provider can read back. Errors keep code + message.
    pub async fn execute_function_call(&self, name: &str, args: Value) -> Value {
        let params = args.as_object().cloned().unwrap_or_default();
        let result = self.execute_structured(name, params, "live-voice").await;
        json!({
            "ok": result.ok,
            "command": result.command,
            "message": result.message,
            "error": result.error,
            "data": result.data,
        })
    }

    async fn execute_named(
        &self,
        request: &CommandRequest,
        source: &str,
        name: &str,
        params: Map<String, Value>,
        started: Instant,
    ) -> CommandResult {
        if name == "stop" {
            let stopped = self.stop_current();
            let result = CommandResult::ok(
                &request.id,
                "stop",
                match stopped {
                    None => "Nothing is running right now.".to_string(),
                    Some(cmd) => format!("Stopped: {}.", cmd.replace('_', " ")),
                },
                None,
            );
            self.log_result(request, source, Some(name), &params, &result, started);
            return result;
        }

        if matches!(name, "saydesk_on" | "saydesk_off") {
            let on = name == "saydesk_on";
            let said = self.set_power(on);
            let result = CommandResult::ok(&request.id, name, said, Some(json!({"on": on})));
            self.log_result(request, source, Some(name), &params, &result, started);
            return result;
        }
        if self.asleep() && !matches!(name, "ping" | "help") {
            let result = CommandResult::err(&request.id, Some(name), "asleep", Self::OFF_MESSAGE, None);
            self.log_result(request, source, Some(name), &params, &result, started);
            return result;
        }

        if catalog::entry(name).is_none() {
            let result = CommandResult::err(
                &request.id, Some(name), "unknown_command",
                format!("There is no command called '{name}'. Send \"help\" to see the list."),
                None,
            );
            self.log_result(request, source, Some(name), &params, &result, started);
            return result;
        }

        // Follow-up: "a little more / আরেকটু / আবার / less"
        // resolves to the last scroll/volume/zoom (reversed for
        // "less") and then runs through every gate below as that
        // command. Nothing recent to repeat is an honest error,
        // never a guess at what the user meant.
        let (name_owned, params) = if name == "repeat_last" {
            let direction = param_string(&params, "direction")
                .unwrap_or_else(|| "more".to_string());
            match self.resolve_repeat(&direction) {
                Ok(resolved) => resolved,
                Err(message) => {
                    let result = CommandResult::err(
                        &request.id, Some(name), "nothing_to_repeat", message, None,
                    );
                    self.log_result(request, source, Some(name), &params, &result, started);
                    return result;
                }
            }
        } else {
            (name.to_string(), params)
        };
        let name: &str = &name_owned;

        // GUI permission toggles: hard off on every path (phone,
        // desk, brain, planner, live voice, routines). Checked
        // before the ask-first gate so a disabled action never
        // even prompts. `stop` returned above and is never blocked.
        if let Some(message) = self.gui_permission_block(name) {
            let result = CommandResult::err(
                &request.id, Some(name), "permission_denied", message, None,
            );
            self.log_result(request, source, Some(name), &params, &result, started);
            return result;
        }

        // Dry run: read-only commands still answer; anything that
        // would change the PC is shown, not done. Show-me vision
        // only marks the screen, so it stays allowed.
        if self.dry_run() {
            const READ_ONLY: &[&str] = &[
                "ping", "help", "demo", "usage_status", "timer_list", "routine_list",
                "screenshot", "system_info", "disk_space", "battery_status",
                "wifi_status", "clipboard_get", "unlock_info", "list_screen",
            ];
            let show_only = name == "vision_click"
                && (param_string(&params, "mode").as_deref() == Some("show")
                    || self.settings.lock().unwrap().annotate_only);
            // Ending a recording early is always allowed, dry
            // run or not: it only stops something already running.
            let record_stop = name == "screen_record"
                && param_string(&params, "action").as_deref() == Some("stop");
            if !READ_ONLY.contains(&name) && !show_only && !record_stop {
                let result = CommandResult::ok(
                    &request.id, name,
                    format!(
                        "Dry run is on, so I did not run \"{}\". Turn dry run off in Settings on the PC to do it for real.",
                        name.replace('_', " ")
                    ),
                    Some(json!({"dryRun": true, "wouldRun": name})),
                );
                self.log_result(request, source, Some(name), &params, &result, started);
                return result;
            }
        }

        // Usage counter: every dispatched catalog command counts
        // for today except meta reads (ping/help/usage itself) and
        // scheduled routine replays.
        if source != "routine" && !matches!(name, "ping" | "help" | "demo" | "usage_status") {
            self.record_command_today();
        }

        // Permission gate, shaped by the autonomy level:
        // ask-risky-only (default) asks before gated commands;
        // ask-every-action asks before every action command;
        // ask-never-except-destructive asks only before destructive
        // ones. Nobody there to answer -> denied. Routine
        // replays pass (the user pre-approved the routine);
        // brain-confirmed steps pass except under ask-every-action,
        // where the dispatcher asks as well.
        if self.gate_enabled {
            if let Some(message) = gate_ask_message(name, &params, self.autonomy_level(), source) {
                let ask = self.ask_user(source, &message).await;
                if ask != AskResult::Approved {
                    let result = CommandResult::err(
                        &request.id, Some(name), "permission_denied",
                        not_approved_message(ask), None,
                    );
                    self.log_result(request, source, Some(name), &params, &result, started);
                    return result;
                }
            }
        }

        // Zip undo is only recorded when the archive is new:
        // overwriting an existing zip cannot be reversed honestly.
        let zip_existed_before = if name == "zip_path" {
            param_string(&params, "path")
                .map(|path| {
                    crate::platform::shared::resolve_user_path(&path)
                        .with_extension("zip")
                        .exists()
                })
                .unwrap_or(true)
        } else {
            true
        };

        let cancel = CancelToken::new();
        {
            let mut current = self.current.lock().unwrap();
            *current = Some((name.to_string(), cancel.clone()));
        }
        let outcome = self.run_handler(name, &params, cancel.clone()).await;
        {
            let mut current = self.current.lock().unwrap();
            if current.as_ref().is_some_and(|(n, _)| n == name) {
                *current = None;
            }
        }

        if let Ok(output) = &outcome {
            self.record_reversible(name, output.data.as_ref(), zip_existed_before);
        }

        let result = match outcome {
            Ok(output) => CommandResult::ok(&request.id, name, output.message, output.data),
            Err(e) if cancel.cancelled() && e.code == "cancelled" => CommandResult::err(
                &request.id, Some(name), "cancelled", e.message, e.data,
            ),
            Err(e) => CommandResult::err(&request.id, Some(name), &e.code, e.message, e.data),
        };
        self.log_result(request, source, Some(name), &params, &result, started);

        // Remember scroll/volume/zoom for "a little more".
        // Routine replays do not count: the user did not just
        // ask for that action themselves.
        if result.ok && source != "routine" {
            self.remember_repeatable(name, &params);
        }

        // Voice reply: speak direct catalog results on the PC when
        // the user turned it on. Brain/plan steps already speak
        // their final result once, so they are excluded here.
        if result.ok
            && self.voice_reply()
            && !matches!(source, "brain-confirmed" | "ai-plan" | "desk-plan" | "routine")
        {
            let mut settings = crate::brain::BrainSettings::default();
            settings.voice_reply = true;
            crate::brain::speak_reply(&settings, &self.brain_control(), &result.message);
        }

        // Routine learning (off the reply path for proposals).
        if let Some(proposal) = self.routines.record(name, &params, result.ok, source) {
            self.deliver_proposal(proposal);
        }
        result
    }

    fn deliver_proposal(&self, proposal: PendingProposal) {
        let Some(hub) = self.hub.clone() else { return };
        let routines = self.routines.clone();
        tokio::spawn(async move {
            // No phone -> proposal stays pending (v1). Connected phone
            // ignoring it for 5 min counts as rejection (v1).
            match hub.ask("routine", &proposal.message(), Duration::from_secs(300)).await {
                AskResult::Approved => routines.resolve_proposal(&proposal.id, true),
                AskResult::Denied | AskResult::Timeout => {
                    routines.resolve_proposal(&proposal.id, false)
                }
                AskResult::NoSessions => {}
            }
        });
    }

    async fn run_handler(
        &self,
        name: &str,
        params: &Map<String, Value>,
        cancel: CancelToken,
    ) -> CmdResult {
        match name {
            "ping" => Ok(HandlerOutput::with_data(
                "Your PC is ready.",
                json!({"machineName": machine_name(), "agentVersion": AGENT_VERSION}),
            )),
            "help" => Ok(HandlerOutput::with_data(
                "Here is what I can do.",
                json!({"commands": catalog::to_json()}),
            )),
            "screenshot" => self.screenshot(params).await,
            "vision_click" => self.vision_click(params).await,
            "click_path" => self.click_path(params, cancel).await,
            "list_screen" => self.list_screen(params).await,
            "draw_picture" => self.draw_picture(params, cancel).await,
            "type_text" => self.type_text(params, cancel).await,
            "mouse_click" if params.contains_key("item") => self.press_item(params, cancel).await,
            "mouse_scroll" => {
                // Where an AI pointed, on the 0-1000 grid.
                let mut params = params.clone();
                let at = (params.remove("at_x"), params.remove("at_y"));
                if let (Some(x), Some(y)) =
                    (at.0.and_then(|v| v.as_f64()), at.1.and_then(|v| v.as_f64()))
                {
                    let monitor = self
                        .brain
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|r| r.config.settings.monitor.capture_param())
                        .unwrap_or_else(|| "all".to_string());
                    let rect = self
                        .platform
                        .monitor_rect(&monitor)
                        .unwrap_or_else(|| self.platform.virtual_screen());
                    let (x, y) = map_normalized(x.clamp(0.0, 1000.0), y.clamp(0.0, 1000.0), rect);
                    params.insert("x".into(), json!(x));
                    params.insert("y".into(), json!(y));
                }
                self.platform.execute("mouse_scroll", &params, cancel).await
            }
            "routine_list" => Ok(self.routine_list()),
            "routine_disable" => Ok(self.routine_toggle(params, false)),
            "routine_enable" => Ok(self.routine_toggle(params, true)),
            "timer_set" => self.timer_set(params),
            "timer_list" => Ok(self.timer_list()),
            "timer_cancel" => self.timer_cancel(params),
            "undo_last" => self.undo_last().await,
            "send_file" => self.send_file(params).await,
            "screen_record" => self.screen_record(params),
            "demo" => Ok(demo_output()),
            "usage_status" => Ok(self.usage_status()),
            "find_in_page" => self.find_in_page(params).await,
            // Windows does this to the window itself; the menu keys
            // are for systems without that.
            "minimize_window" | "maximize_window" => {
                match self.platform.execute(name, params, cancel).await {
                    Err(e) if e.code == "windows_only" => self.key_shortcut(name).await,
                    done => done,
                }
            }
            _ if key_combos_for(name).is_some() => self.key_shortcut(name).await,
            _ => self.platform.execute(name, params, cancel).await,
        }
    }

    async fn screenshot(&self, params: &Map<String, Value>) -> CmdResult {
        let monitor = param_string(params, "monitor").unwrap_or_else(|| "all".into());
        let format = param_string(params, "format").unwrap_or_else(|| "jpeg".into());
        let format = if format == "png" { "png" } else { "jpeg" };
        let quality = param_int(params, "quality", 80).clamp(10, 100) as u8;
        let max_width = param_int(params, "maxWidth", 0).max(0) as u32;
        let capture = self
            .platform
            .capture(&monitor, format, quality, max_width, &self.mask_toggle.privacy())
            .await?;
        let message = if capture.masked {
            let reason = capture.mask_reason;
            format!(
                "{}: {}",
                crate::masking::MASK_LABEL,
                reason.map(|r| r.reason_text()).unwrap_or("")
            )
        } else {
            "Screenshot taken.".to_string()
        };
        Ok(HandlerOutput::with_data(message, capture.to_data()))
    }

    async fn vision_click(&self, params: &Map<String, Value>) -> CmdResult {
        // Confirm step: `confirm` key present -> target ignored.
        if let Some(confirm) = params.get("confirm") {
            let approved = confirm.as_bool().unwrap_or(false);
            let pending = self.vision_pending.lock().unwrap().take();
            match pending {
                Some(p) if approved && Instant::now() < p.expires => {
                    let mut click_params = Map::new();
                    click_params.insert("button".into(), json!(p.button));
                    click_params.insert("x".into(), json!(p.x));
                    click_params.insert("y".into(), json!(p.y));
                    if p.double {
                        click_params.insert("double".into(), json!(true));
                    }
                    self.platform
                        .execute("mouse_click", &click_params, CancelToken::new())
                        .await?;
                    return Ok(HandlerOutput::with_data(
                        "Clicked.",
                        json!({"x": p.x, "y": p.y, "button": p.button, "double": p.double}),
                    ));
                }
                Some(_) if !approved => {
                    return Ok(HandlerOutput::msg("OK, I did not click."));
                }
                _ => {
                    return Ok(HandlerOutput::msg(
                        "Nothing is waiting for a yes. Say again where to click.",
                    ));
                }
            }
        }

        let target = require_string(params, "target", "Where to click")?;
        let button = param_string(params, "button").unwrap_or_else(|| "left".into());
        let double = param_bool(params, "double", false);
        // Show-me: mark it with a circle + label, never click.
        // Explicit mode:"show", or the standing annotate-only setting.
        let show_only = param_string(params, "mode").as_deref() == Some("show")
            || param_bool(params, "show", false)
            || self.settings.lock().unwrap().annotate_only;
        let monitor = param_string(params, "monitor").unwrap_or_else(|| {
            self.brain
                .lock()
                .unwrap()
                .as_ref()
                .map(|r| r.config.settings.monitor.capture_param())
                .unwrap_or_else(|| "all".to_string())
        });
        let rect = self
            .platform
            .monitor_rect(&monitor)
            .unwrap_or_else(|| self.platform.virtual_screen());
        self.refuse_private_screen()?;
        // Where an AI that sees the screen pointed, on the 0-1000 grid.
        let point = |x: &str, y: &str| -> Option<(f64, f64)> {
            let (x, y) = (params.get(x)?.as_f64()?, params.get(y)?.as_f64()?);
            ((0.0..=1000.0).contains(&x) && (0.0..=1000.0).contains(&y)).then_some((x, y))
        };
        let near = point("x", "y").map(|(x, y)| map_normalized(x, y, rect));
        let to = point("to_x", "to_y").map(|(x, y)| map_normalized(x, y, rect));

        // A number from the list: that thing and no other.
        let numbered = match param_int(params, "number", 0) {
            0 => None,
            number => {
                let item = usize::try_from(number - 1)
                    .ok()
                    .and_then(|at| self.numbered.lock().unwrap().get(at).cloned())
                    .ok_or_else(|| {
                        CmdError::new("bad_number", format!("There is no number {number}. Ask for the list again."))
                    })?;
                use crate::elements::Pressed;
                match self.platform.press_item(&item, false).await {
                    Ok(Pressed::Done(found) | Pressed::NeedsMouse(found)) => Some(crate::elements::Found {
                        button: item.kind == crate::elements::ElementKind::Button,
                        ..found
                    }),
                    Err(why) => return Err(CmdError::new("not_found", why)),
                }
            }
        };
        // First Windows itself: a thing with a name is found at once
        // and exactly. A drag starts where the AI pointed (the handle
        // of a slider has no name of its own).
        let found = if numbered.is_some() {
            numbered
        } else if to.is_some() && near.is_some() {
            None
        } else {
            self.platform.find_element(&target, near).await
        };
        // What Windows calls the place, when only the AI pointed at it.
        let mut there_name = None;
        let by_name = found.is_some();
        if let (None, Some(place), None, false) = (&found, near, to, show_only) {
            self.doubt(&target, place).await?;
        }
        let (x, y, label, is_button) = match (found, near) {
            (Some(found), _) => (found.x, found.y, found.name, found.button),
            (None, Some((x, y))) => match self.platform.element_at(x, y).await {
                Some(there) => {
                    there_name = Some(there.name);
                    (x, y, target.clone(), there.button)
                }
                None => (x, y, target.clone(), false),
            },
            (None, None) => {
                let (x, y, label) = self.locate_with_ai(&target, &monitor, rect).await?;
                (x, y, label, false)
            }
        };
        *self.vision_pending.lock().unwrap() = None;
        if show_only {
            let (x1000, y1000) = (
                (x - rect.0) as f64 * 1000.0 / rect.2.max(1) as f64,
                (y - rect.1) as f64 * 1000.0 / rect.3.max(1) as f64,
            );
            let annotation = crate::brain::annotation_from_locate(
                &label, x1000, y1000, Some(rect), &monitor,
            );
            // Desk overlay + phone both get the marker.
            self.brain_control()
                .emit(crate::brain::BrainEvent::Annotation(annotation.clone()));
            if let Some(hub) = &self.hub {
                hub.broadcast(&annotation.to_json().to_string());
            }
            return Ok(HandlerOutput::with_data(
                format!("Here it is: {label} - marked on your screen. I did not click."),
                json!({
                    "shown": true, "needsConfirmation": false,
                    "target": target, "description": label,
                    "annotation": annotation.to_json(),
                }),
            ));
        }

        // Deleting, sending, paying: ask first. Everything else is done
        // the moment it is said.
        let risky = param_bool(params, "ask", false)
            || param_bool(params, "risky", false)
            || crate::elements::risky_name(&target, is_button)
            || crate::elements::risky_name(&label, is_button)
            || there_name
                .as_deref()
                .is_some_and(|name| crate::elements::risky_name(name, is_button));
        if risky && to.is_none() {
            let mut move_params = Map::new();
            move_params.insert("x".into(), json!(x));
            move_params.insert("y".into(), json!(y));
            let _ = self.platform.execute("mouse_move", &move_params, CancelToken::new()).await;
            *self.vision_pending.lock().unwrap() = Some(PendingVision {
                x,
                y,
                button: button.clone(),
                double,
                expires: Instant::now() + Duration::from_secs(90),
            });
            return Ok(HandlerOutput::with_data(
                format!("Found {label}. The mouse is on it. Click it? Say yes or no."),
                json!({
                    "needsConfirmation": true, "target": target,
                    "description": label, "x": x, "y": y, "button": button,
                    "double": double, "expiresInSeconds": 90,
                }),
            ));
        }
        self.show_pointer(&label, (x, y), rect, &monitor);
        // A thing with a name is pressed without taking the mouse away
        // from the user. Asked for again soon after, perhaps it did not
        // feel that, so then it gets a real click.
        if by_name && button == "left" && !double && to.is_none() {
            let place = (x, y, 0, 0);
            let again = {
                let mut last = self.quiet_press.lock().unwrap();
                let again = last.take().is_some_and(|(name, rect, at)| {
                    name == label && rect == place && at.elapsed() < Duration::from_secs(60)
                });
                if !again {
                    *last = Some((label.clone(), place, Instant::now()));
                }
                again
            };
            if !again && self.platform.press_named(&label, (x, y)).await {
                return Ok(HandlerOutput::with_data(
                    format!("Clicked {label}."),
                    json!({"clicked": true, "target": target, "description": label, "x": x, "y": y, "quiet": true}),
                ));
            }
        }
        let mut click = Map::new();
        click.insert("x".into(), json!(x));
        click.insert("y".into(), json!(y));
        click.insert("button".into(), json!(button));
        click.insert("animate".into(), json!("fast"));
        click.insert("guardUserInput".into(), json!(false));
        if double {
            click.insert("double".into(), json!(true));
        }
        if let Some((to_x, to_y)) = to {
            click.insert("toX".into(), json!(to_x));
            click.insert("toY".into(), json!(to_y));
        }
        let screen = self.platform.virtual_screen();
        let before = self.look_at(screen).await;
        self.platform.execute("mouse_click", &click, CancelToken::new()).await?;
        let mut unmoved = "";
        if let Some((then, _)) = before {
            tokio::time::sleep(Duration::from_millis(450)).await;
            if let Some((now, _)) = self.look_at(screen).await {
                let then = crate::brain::ScreenPrint::from_gray(then);
                if !crate::brain::ScreenPrint::from_gray(now).changed_since(&then) {
                    unmoved = " But nothing on the screen changed, so it may have missed. Do not say it is done: look again, or use list_screen and click by number.";
                }
            }
        }
        let verb = match (to.is_some(), button.as_str(), double) {
            (true, _, _) => "Dragged",
            (_, "right", _) => "Right-clicked",
            (_, _, true) => "Double-clicked",
            _ => "Clicked",
        };
        // The AI may have pointed one row off. Say what was really there,
        // so that it can put it right instead of telling the user "done".
        let there = there_name
            .filter(|name| crate::elements::looks_different(&target, name))
            .map(|name| {
                let name: String = name.chars().take(80).collect();
                format!(" But that place is called \"{name}\". If it is the wrong one, go back and click the right one.")
            })
            .unwrap_or_default();
        Ok(HandlerOutput::with_data(
            format!("{verb} {label}.{there}{unmoved}"),
            json!({"clicked": true, "target": target, "description": label, "x": x, "y": y}),
        ))
    }

    /// A bank page or a password box is never touched blindly.
    fn refuse_private_screen(&self) -> Result<(), CmdError> {
        let privacy = self.mask_toggle.privacy();
        let private_screen = privacy.active()
            && self.platform.foreground_info().is_some_and(|front| {
                crate::masking::classify_privacy(&front, &privacy).masked()
            });
        if private_screen {
            return Err(CmdError::new(
                "private_screen",
                "A private screen is open (like a bank or a password), so I did not click. Please do this one yourself.",
            ));
        }
        Ok(())
    }

    /// The AI pointed at a place, but nothing here has the name it gave.
    /// When that place is plainly something else, or nothing that can be
    /// pressed, a click would hit the wrong thing: tell what is there.
    async fn doubt(&self, target: &str, near: (i64, i64)) -> Result<(), CmdError> {
        use crate::elements::{hits_danger, looks_different, ElementKind};
        let sure = self.doubted.lock().unwrap().take().is_some_and(|(name, at)| {
            name == target && at.elapsed() < Duration::from_secs(45)
        });
        if sure {
            return Ok(());
        }
        let there = self.platform.element_at(near.0, near.1).await;
        let wrong = there
            .as_ref()
            .filter(|t| looks_different(target, &t.name) || (t.button && hits_danger(target, &t.name)))
            .map(|t| t.name.chars().take(80).collect::<String>());
        let (items, _) = self.platform.screen_items(false).await;
        let items = crate::elements::keep_useful(items, 400);
        let on_a_thing = items.iter().any(|i| {
            let (x, y, w, h) = i.rect;
            (x..=x + w).contains(&near.0) && (y..=y + h).contains(&near.1)
        });
        // Only a window that names its buttons can say "nothing there".
        let tells = items.iter().filter(|i| i.kind == ElementKind::Button).count() >= 12;
        let is_control = {
            let said = target.to_lowercase();
            ["icon", "button", "tool", "shape", "option", "menu", "tab", "checkbox", "আইকন", "বাটন", "অপশন",
             "মেনু", "টুল", "শেপ", "ট্যাব"].iter().any(|w| said.contains(w))
        };
        if wrong.is_none() && (on_a_thing || !tells || !is_control) {
            return Ok(());
        }
        *self.doubted.lock().unwrap() = Some((target.to_string(), Instant::now()));
        let place = match wrong {
            Some(name) => format!("at that place is \"{name}\""),
            None => "there is nothing to press at that place".to_string(),
        };
        let list = self.number(target, Some(near), items, 14);
        Err(CmdError::new(
            "not_that_one",
            format!(
                "Not clicked: {place}, and nothing here is called \"{target}\". What is near it:\n{list}\
Call again with \"number\" for one of these, scroll to it, or open the menu it is in. If the place was right after all, call the same again."
            ),
        ))
    }

    /// Keep a short numbered list and write it down for the AI.
    fn number(
        &self,
        about: &str,
        near: Option<(i64, i64)>,
        items: Vec<crate::elements::ScreenItem>,
        most: usize,
    ) -> String {
        let chosen: Vec<_> = crate::elements::nearest(about, near, &items, most)
            .into_iter()
            .map(|i| items[i].clone())
            .collect();
        let text = crate::elements::describe(&chosen, self.brain_screen());
        *self.numbered.lock().unwrap() = chosen;
        text
    }

    /// The display the AI looks at, in pixels.
    fn brain_screen(&self) -> (i64, i64, i64, i64) {
        let monitor = self
            .brain
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.config.settings.monitor.capture_param())
            .unwrap_or_else(|| "all".to_string());
        self.platform.monitor_rect(&monitor).unwrap_or_else(|| self.platform.virtual_screen())
    }

    async fn list_screen(&self, params: &Map<String, Value>) -> CmdResult {
        self.refuse_private_screen()?;
        let (items, _) = self.platform.screen_items(false).await;
        let items = crate::elements::keep_useful(items, 400);
        if items.is_empty() {
            return Err(CmdError::new(
                "nothing_listed",
                "This window does not tell the names of its parts. Use the picture.",
            ));
        }
        let many = items.len();
        let about = param_string(params, "about").unwrap_or_default();
        let list = self.number(&about, None, items, 90);
        Ok(HandlerOutput::with_data(
            format!("{many} things. Number, kind, name, place (0-1000):\n{list}"),
            json!({"count": many}),
        ))
    }

    /// "File > Save as > PNG picture": open one level after the other
    /// and press the last. Each level is waited for, scrolled to, and
    /// opened with the real mouse when the quiet press did not open it.
    async fn click_path(&self, params: &Map<String, Value>, cancel: CancelToken) -> CmdResult {
        let names = path_names(params.get("path"));
        if names.is_empty() || names.len() > 8 || names.iter().any(|n| n.chars().count() > 120) {
            return Err(CmdError::new("missing_param", "Say the names in their order, like File > Save as."));
        }
        self.refuse_private_screen()?;
        let rect = self.brain_screen();
        let button = param_string(params, "button").unwrap_or_else(|| "left".into());
        let show_only = self.settings.lock().unwrap().annotate_only;
        let mut opened: Vec<String> = Vec::new();
        let mut before: Option<crate::elements::Found> = None;
        let mut quiet = false;
        for (index, name) in names.iter().enumerate() {
            if cancel.cancelled() {
                return Err(CmdError::new("cancelled", "Stopped."));
            }
            if index > 0 {
                // What was just opened may be a private one.
                self.refuse_private_screen()?;
            }
            let mut found = self.platform.find_element(name, None).await;
            if let (None, Some(last)) = (&found, &before) {
                // Two of the same name: the one beside the open menu.
                found = self.platform.find_element(name, Some((last.x, last.y))).await;
                // Some menus open only under a real mouse. After a real
                // click a second one would only close it again.
                let real_mouse: &[&str] = if quiet { &["mouse_move", "mouse_click"] } else { &["mouse_move"] };
                for command in real_mouse {
                    if found.is_some() || cancel.cancelled() {
                        break;
                    }
                    let mut at = Map::new();
                    at.insert("x".into(), json!(last.x));
                    at.insert("y".into(), json!(last.y));
                    at.insert("animate".into(), json!("fast"));
                    at.insert("guardUserInput".into(), json!(false));
                    self.platform.execute(command, &at, cancel.clone()).await?;
                    tokio::time::sleep(Duration::from_millis(450)).await;
                    found = self.platform.find_element(name, Some((last.x, last.y))).await;
                }
            }
            if found.is_none() {
                found = self.platform.seek_element(name).await;
            }
            let Some(found) = found else {
                let (items, _) = self.platform.screen_items(false).await;
                let list = self.number(name, before.as_ref().map(|f| (f.x, f.y)), crate::elements::keep_useful(items, 400), 25);
                let so_far = match opened.is_empty() {
                    true => String::new(),
                    false => format!(" Opened so far: {}.", opened.join(" > ")),
                };
                return Err(CmdError::new(
                    "not_found",
                    format!("Nothing here is called \"{name}\".{so_far} What is here now:\n{list}"),
                ));
            };
            if show_only {
                // Marked where the user presses next, never pressed.
                return self.vision_click(&Map::from_iter([
                    ("target".to_string(), json!(found.name)),
                    ("mode".to_string(), json!("show")),
                ])).await;
            }
            let last = index + 1 == names.len();
            let risky = crate::elements::risky_name(&found.name, found.button)
                || crate::elements::risky_name(name, found.button);
            // On the way too: "Delete > Yes" must not press Delete unasked.
            if risky && !param_bool(params, "sure", false) {
                *self.vision_pending.lock().unwrap() = Some(PendingVision {
                    x: found.x,
                    y: found.y,
                    button: button.clone(),
                    double: false,
                    expires: Instant::now() + Duration::from_secs(90),
                });
                return Ok(HandlerOutput::with_data(
                    format!("Found {}. Click it? Say yes or no.", found.name),
                    json!({
                        "needsConfirmation": true, "target": name, "description": found.name,
                        "x": found.x, "y": found.y, "button": button, "expiresInSeconds": 90,
                    }),
                ));
            }
            self.show_pointer(&found.name, (found.x, found.y), rect, "all");
            quiet = !(last && button != "left")
                && self.platform.press_named(&found.name, (found.x, found.y)).await;
            if !quiet {
                let mut click = Map::new();
                click.insert("x".into(), json!(found.x));
                click.insert("y".into(), json!(found.y));
                click.insert("button".into(), json!(if last { button.as_str() } else { "left" }));
                click.insert("animate".into(), json!("fast"));
                click.insert("guardUserInput".into(), json!(false));
                self.platform.execute("mouse_click", &click, cancel.clone()).await?;
            }
            opened.push(found.name.clone());
            before = Some(found);
            if !last {
                tokio::time::sleep(Duration::from_millis(280)).await;
            }
        }
        Ok(HandlerOutput::with_data(
            format!("Clicked {}.", opened.join(" > ")),
            json!({"clicked": true, "path": opened}),
        ))
    }

    /// Draw a picture made of lines: with the mouse on a canvas, or as a
    /// drawing over the screen.
    async fn draw_picture(&self, params: &Map<String, Value>, cancel: CancelToken) -> CmdResult {
        let what = param_string(params, "what").unwrap_or_default();
        let svg = param_string(params, "svg").filter(|s| !s.trim().is_empty());
        let coloured = svg.as_deref().is_some_and(|svg| {
            crate::sketch::from_svg(svg)
                .is_ok_and(|s| s.iter().any(|s| s.color.is_some() || s.fill.is_some()))
        });
        let strokes = match (&svg, crate::sketch::known(&what, true).filter(|_| !coloured)) {
            // The pictures here were looked at by a person.
            (_, Some(known)) => crate::sketch::from_svg(known),
            (Some(svg), None) => crate::sketch::from_svg(svg),
            (None, None) => match crate::sketch::known(&what, false) {
                Some(near) => crate::sketch::from_svg(near),
                None => {
                    return Err(CmdError::new(
                        "picture_unknown",
                        format!(
                            "I do not know how to draw \"{what}\" by myself. Call draw_picture again with \"svg\": 10 to 60 path, circle, ellipse, line or polygon elements on a 0-1000 grid, without transform."
                        ),
                    ))
                }
            },
        }
        .map_err(|why| CmdError::new("bad_picture", why))?;
        let front = self.platform.front_window().map(|(_, program)| program.to_lowercase()).unwrap_or_default();
        let paint_in_front = front.contains("mspaint");
        let place = param_string(params, "where").unwrap_or_else(|| {
            if paint_in_front { "paint".into() } else { "screen".into() }
        });
        // Show only: over the screen, where no mouse is needed.
        let place = if self.settings.lock().unwrap().annotate_only { "screen".into() } else { place };
        let name = if what.trim().is_empty() { "the picture".to_string() } else { what.trim().to_string() };
        if place == "screen" {
            let screen = self.brain_screen();
            // In the middle, clear of the notch and the taskbar.
            let (w, h) = (screen.2 * 6 / 10, screen.3 * 7 / 10);
            let rect = (screen.0 + (screen.2 - w) / 2, screen.1 + (screen.3 - h) / 2, w, h);
            let marks = crate::marks::sketch(&strokes, rect);
            self.brain_control().emit(crate::brain::BrainEvent::Drawing { marks, screen });
            let note = match strokes.iter().any(|s| s.fill.is_some()) {
                true => " Only the lines: over the screen nothing can be filled with colour. For colour, draw in Paint.",
                false => "",
            };
            return Ok(HandlerOutput::with_data(
                format!("Drew {name} on the user's screen.{note}"),
                json!({"drawn": true, "where": "screen", "lines": strokes.len()}),
            ));
        }
        self.refuse_private_screen()?;
        if place == "paint" && !paint_in_front {
            let mut app = Map::new();
            app.insert("name".into(), json!("paint"));
            self.platform.execute("open_app", &app, cancel.clone()).await?;
        }
        let mut canvas = None;
        for _ in 0..16 {
            if cancel.cancelled() {
                return Err(CmdError::new("cancelled", "Stopped."));
            }
            canvas = self.platform.canvas().await;
            if canvas.is_some_and(|(_, named)| named || place != "paint") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let Some(((x, y, w, h), _)) = canvas else {
            return Err(CmdError::new("no_canvas", "I found no place to draw in this window."));
        };
        // The mouse must not drag things about in some other window.
        let in_front = self.platform.front_window().map(|(_, program)| program.to_lowercase()).unwrap_or_default();
        if place == "paint" && !in_front.contains("mspaint") {
            return Err(CmdError::new("no_canvas", "I found no place to draw in this window."));
        }
        let is_paint = place == "paint" || paint_in_front;
        let tool = |name: &'static str| {
            let cancel = cancel.clone();
            async move {
                let Some(found) = self.platform.find_element(name, None).await else { return false };
                if self.platform.press_named(&found.name, (found.x, found.y)).await {
                    return true;
                }
                let mut click = Map::new();
                click.insert("x".into(), json!(found.x));
                click.insert("y".into(), json!(found.y));
                click.insert("animate".into(), json!("fast"));
                click.insert("guardUserInput".into(), json!(false));
                self.platform.execute("mouse_click", &click, cancel).await.is_ok()
            }
        };
        if is_paint {
            tool("Pencil").await;
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let canvas = (x, y, w, h);
        let before = self.look_at(canvas).await;
        let mut free = canvas;
        if let (Some((picture, scale)), false) = (&before, param_bool(params, "on_top", false)) {
            let Some((left, top, width, height)) = crate::check::free_place(picture) else {
                return Err(CmdError::new(
                    "canvas_full",
                    "Not drawn: the canvas has no free place, so it would lie over what is there. Ask the user: a new page, or clear this one? To add to the picture that is there on purpose, call again with on_top true.",
                ));
            };
            let back = |v: u32| (v as f64 / scale).round() as i64;
            free = (x + back(left), y + back(top), back(width).min(w), back(height).min(h));
        }
        let (fx, fy, fw, fh) = free;
        let rect = (fx + fw / 14, fy + fh / 14, fw - fw / 7, fh - fh / 7);
        let lines = crate::sketch::fit(&strokes, rect);
        // All lines of one colour together, in the order of the picture.
        let mut colors: Vec<Option<&'static str>> = Vec::new();
        let of = |s: &crate::sketch::Stroke| s.color.as_deref().and_then(crate::sketch::paint_color);
        for stroke in &strokes {
            if !colors.contains(&of(stroke)) {
                colors.push(of(stroke));
            }
        }
        for color in &colors {
            if is_paint && (color.is_some() || colors.len() > 1) {
                tool(color.unwrap_or("Black")).await;
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            let part: Vec<Vec<(i64, i64)>> = lines
                .iter()
                .zip(&strokes)
                .filter(|(_, s)| of(s) == *color)
                .map(|(line, _)| line.clone())
                .collect();
            self.platform.draw_strokes(&part, cancel.clone()).await?;
        }
        if let Some((then, _)) = &before {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if let Some((now, _)) = self.look_at(canvas).await {
                let then = crate::brain::ScreenPrint::from_gray(then.clone());
                if !crate::brain::ScreenPrint::from_gray(now).changed_since(&then) {
                    return Err(CmdError::new(
                        "not_drawn",
                        "Nothing new appeared on the canvas. Choose the pencil or a brush in the app, then draw again.",
                    ));
                }
            }
        }
        // Colour the inside of the closed shapes, after every outline is there.
        let spots: Vec<(&'static str, (i64, i64))> = strokes
            .iter()
            .enumerate()
            .filter_map(|(at, s)| {
                let colour = crate::sketch::paint_color(s.fill.as_deref()?)?;
                Some((colour, crate::check::fill_point(&lines, at)?))
            })
            .collect();
        let mut note = String::new();
        if !spots.is_empty() && is_paint && (tool("Fill with color").await || tool("Fill").await) {
            for (colour, (px, py)) in &spots {
                if cancel.cancelled() {
                    return Err(CmdError::new("cancelled", "Stopped."));
                }
                tool(*colour).await;
                tokio::time::sleep(Duration::from_millis(150)).await;
                let mut click = Map::new();
                click.insert("x".into(), json!(px));
                click.insert("y".into(), json!(py));
                click.insert("animate".into(), json!("fast"));
                click.insert("guardUserInput".into(), json!(false));
                self.platform.execute("mouse_click", &click, cancel.clone()).await?;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            note = format!(" Coloured {} shapes.", spots.len());
        } else if !spots.is_empty() {
            let screen = self.platform.virtual_screen();
            let places: Vec<String> = spots
                .iter()
                .map(|(colour, (px, py))| {
                    format!(
                        "{colour} at x {} y {}",
                        (px - screen.0) * 1000 / screen.2.max(1),
                        (py - screen.1) * 1000 / screen.3.max(1)
                    )
                })
                .collect();
            note = format!(
                " The lines are there but NOT coloured yet. Choose the app's fill tool, then for each choose the colour and vision_click there: {}.",
                places.join("; ")
            );
        }
        Ok(HandlerOutput::with_data(
            format!("Drew {name}.{note}"),
            json!({"drawn": true, "where": place, "lines": strokes.len()}),
        ))
    }

    /// A grey picture of one part of the screen, and how many of its points
    /// make one point of the screen. `None`: the screen may not be seen.
    async fn look_at(&self, (x, y, w, h): (i64, i64, i64, i64)) -> Option<(image::GrayImage, f64)> {
        let capture = self.capture_frame(1600, 90).await.ok().filter(|c| !c.masked)?;
        let picture = image::load_from_memory(&capture.bytes).ok()?.into_luma8();
        let screen = self.platform.virtual_screen();
        let scale = picture.width() as f64 / screen.2.max(1) as f64;
        let at = |v: i64| (v.max(0) as f64 * scale).round() as u32;
        let (left, top) = (at(x - screen.0), at(y - screen.1));
        let width = at(w).min(picture.width().checked_sub(left)?);
        let height = at(h).min(picture.height().checked_sub(top)?);
        if width == 0 || height == 0 {
            return None;
        }
        let part = image::imageops::crop_imm(&picture, left, top, width, height).to_image();
        Some((part, scale))
    }

    /// A script of the AI (see [`crate::workshop`]). Only the brain loop
    /// comes here, after it asked the user. There is no command for it,
    /// so no phone, routine or phrase can send one.
    pub(crate) async fn run_script(
        &self,
        script: &str,
        seconds: u64,
        cancel: &CancelToken,
        tell: &(dyn Fn(&str) + Send + Sync),
    ) -> Result<String, String> {
        if let Some(message) = self.gui_permission_block("run_script") {
            return Err(message);
        }
        let started = Instant::now();
        // Told once. The same script again means it.
        static TOLD: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        if *TOLD.lock().unwrap() != script {
            let (platform, text) = (self.platform.clone(), script.to_string());
            let guess = tokio::task::spawn_blocking(move || {
                let home = crate::workshop::home_of_scripts();
                crate::workshop::guessed_place(&text, &home, &|name| platform.find_folder(name))
            });
            if let Some(no) = guess.await.ok().flatten() {
                *TOLD.lock().unwrap() = script.to_string();
                return Err(no);
            }
        }
        let folder = crate::workshop::folder()?;
        let result = crate::workshop::run(script, seconds, &folder, cancel, tell).await;
        let first = |text: &str| text.lines().next().unwrap_or("").to_string();
        let kept = result.as_ref().map(|t| first(t)).map_err(|e| first(e));
        self.timeline.step("Working on the files", &kept);
        let request = CommandRequest::new_text("");
        let mut params = Map::new();
        params.insert("script".into(), json!(script.chars().take(4_000).collect::<String>()));
        let answer = match &kept {
            Ok(text) => CommandResult::ok(&request.id, "run_script", text.clone(), None),
            Err(text) => CommandResult::err(&request.id, Some("run_script"), "failed", text.clone(), None),
        };
        self.log_result(&request, "brain", Some("run_script"), &params, &answer, started);
        result
    }

    /// Use a tool inside another program.
    pub(crate) async fn app_tool(
        &self, app: &str, tool: &str, args: &Map<String, Value>, cancel: &CancelToken,
    ) -> Result<(String, Option<(crate::platform::Capture, String)>), String> {
        if let Some(message) = self.gui_permission_block("run_script") {
            return Err(message);
        }
        let started = Instant::now();
        let folder = crate::workshop::folder()?;
        let since = std::time::SystemTime::now() - Duration::from_millis(50);
        let mut result = crate::apps::call(app, tool, args, &folder, cancel).await;
        if let Ok((text, picture)) = &mut result {
            let (place, named) = (folder.clone(), Value::Object(args.clone()).to_string().replace("\\\\", "\\"));
            let proof = tokio::task::spawn_blocking(move || crate::workshop::proof(since, &place, &named)).await.ok().flatten();
            if let Some((made, sheet)) = proof {
                text.push_str(&format!("\n{made}"));
                *picture = sheet.or(picture.take());
            }
        }
        let first = |text: &str| text.lines().next().unwrap_or("").chars().take(300).collect::<String>();
        let kept = result.as_ref().map(|(t, _)| first(t)).map_err(|e| first(e));
        self.timeline.step(&format!("Working inside {app}"), &kept);
        let request = CommandRequest::new_text("");
        let mut params = Map::new();
        params.insert("app".into(), json!(app));
        params.insert("tool".into(), json!(tool));
        params.insert("args".into(), json!(Value::Object(args.clone()).to_string().chars().take(4_000).collect::<String>()));
        let answer = match &kept {
            Ok(text) => CommandResult::ok(&request.id, "app_tool", text.clone(), None),
            Err(text) => CommandResult::err(&request.id, Some("app_tool"), "failed", text.clone(), None),
        };
        self.log_result(&request, "brain", Some("app_tool"), &params, &answer, started);
        let (text, picture) = result?;
        let seen = picture.and_then(|p| {
            let path = p.display().to_string();
            crate::workshop::look(&path, &folder).ok().map(|c| (c, path))
        });
        Ok((text, seen))
    }

    /// Look for a free picture; only the word goes out.
    pub(crate) async fn find_media(&self, what: &str, kind: &str) -> Result<(String, Option<crate::platform::Capture>), String> {
        if let Some(message) = self.gui_permission_block("run_script") {
            return Err(message);
        }
        if self.settings().private_mode {
            return Err("Private mode is on, so nothing is looked for on the internet. Draw it yourself or use the user's files.".into());
        }
        let folder = crate::workshop::folder()?;
        let (what, kind) = (what.to_string(), kind.to_string());
        let (w, k) = (what.clone(), kind.clone());
        let result = tokio::task::spawn_blocking(move || crate::media::find(&w, &k, &folder)).await.map_err(|e| e.to_string())?;
        self.timeline.step(&format!("Looking for a picture of {what}"), &result.as_ref().map(|_| String::new()).map_err(|e| e.clone()));
        result
    }

    /// Show where SayDesk is about to act, on the PC and on the phone.
    fn show_pointer(
        &self,
        label: &str,
        (x, y): (i64, i64),
        rect: (i64, i64, i64, i64),
        monitor: &str,
    ) {
        let mut pointer = crate::brain::annotation_from_locate(
            label,
            (x - rect.0) as f64 * 1000.0 / rect.2.max(1) as f64,
            (y - rect.1) as f64 * 1000.0 / rect.3.max(1) as f64,
            Some(rect),
            monitor,
        );
        pointer.acting = true;
        self.brain_control().emit(crate::brain::BrainEvent::Annotation(pointer));
    }

    /// Ask the AI that sees the screen where something is.
    async fn locate_with_ai(
        &self,
        target: &str,
        monitor: &str,
        rect: (i64, i64, i64, i64),
    ) -> Result<(i64, i64, String), CmdError> {
        if self.private_mode() {
            // Vision locate sends a screenshot to a cloud provider.
            return Err(CmdError::new("private_mode", PRIVATE_MODE_MESSAGE));
        }
        let planner = self.planner.lock().unwrap().clone();
        let Some(planner) = planner else {
            return Err(CmdError::new(
                "gemini_key_missing",
                format!("Nothing on the screen is called '{target}'. To find it by its look I need an AI. Connect one in the PC app."),
            ));
        };
        let capture = self
            .platform
            .capture(monitor, "jpeg", 85, 1600, &self.mask_toggle.privacy())
            .await?;
        if capture.masked {
            return Err(CmdError::new(
                "private_screen",
                "The screen is private right now, so I did not look at it or click.",
            ));
        }
        let located = planner.locate(target, &capture).await.map_err(|err| {
            CmdError::with_data(
                match err.http_status {
                    Some(400 | 401 | 403) => "gemini_key_rejected",
                    Some(429) => "gemini_quota",
                    None => "gemini_no_internet",
                    _ => "gemini_failed",
                },
                err.user_message(),
                json!({"providerError": err.to_json()}),
            )
        })?;
        let Some(located) = located.filter(|l| {
            l.confidence >= 0.6
                && (0.0..=1000.0).contains(&l.x1000)
                && (0.0..=1000.0).contains(&l.y1000)
        }) else {
            *self.vision_pending.lock().unwrap() = None;
            return Err(CmdError::new(
                "vision_not_found",
                format!("I could not find '{target}' on the screen, so I did not click."),
            ));
        };
        let (x, y) = map_normalized(located.x1000, located.y1000, rect);
        let label =
            if located.description.is_empty() { target.to_string() } else { located.description };
        Ok((x, y, label))
    }

    /// Press a thing from the list, if possible without the mouse.
    async fn press_item(&self, params: &Map<String, Value>, cancel: CancelToken) -> CmdResult {
        use crate::elements::{Pressed, ScreenItem};
        let mut params = params.clone();
        let item = params.remove("item").unwrap_or_default();
        let item: ScreenItem = serde_json::from_value(item)
            .map_err(|_| CmdError::new("bad_params", "That thing is not known."))?;
        let plain = param_string(&params, "button").is_none_or(|b| b == "left")
            && !param_bool(&params, "double", false);
        // Pressed a moment ago and asked for again: perhaps it did not
        // feel the quiet press, so now it gets a real click.
        let again = {
            let mut last = self.quiet_press.lock().unwrap();
            let again = last.take().is_some_and(|(name, rect, at)| {
                name == item.name && rect == item.rect && at.elapsed() < Duration::from_secs(60)
            });
            if plain && !again {
                *last = Some((item.name.clone(), item.rect, Instant::now()));
            }
            again
        };
        let pressed = self.platform.press_item(&item, plain && !again).await;
        let (found, quiet) = match pressed.map_err(|m| CmdError::new("not_found", m))? {
            Pressed::Done(found) => (found, true),
            Pressed::NeedsMouse(found) => (found, false),
        };
        params.insert("x".into(), json!(found.x));
        params.insert("y".into(), json!(found.y));
        if !quiet {
            self.platform.execute("mouse_click", &params, cancel).await?;
        }
        Ok(HandlerOutput::with_data(
            format!("Clicked \"{}\".", item.label()),
            json!({"x": found.x, "y": found.y, "quiet": quiet}),
        ))
    }

    /// Type, and when asked first click the box ("in the search box")
    /// and press Enter after it: one spoken sentence, one step.
    async fn type_text(&self, params: &Map<String, Value>, cancel: CancelToken) -> CmdResult {
        let fill = || crate::platform::FillText {
            text: param_string(params, "text").unwrap_or_default(),
            enter: param_bool(params, "enter", false),
            append: params.get("append").and_then(|v| v.as_bool()),
        };
        // The AI chose a box from the list.
        if let Some(item) = params.get("item") {
            let item: crate::elements::ScreenItem = serde_json::from_value(item.clone())
                .map_err(|_| CmdError::new("bad_params", "That box is not known."))?;
            return self.platform.fill_item(&item, &fill(), params).await;
        }
        if let Some(into) = param_string(params, "into").filter(|t| !t.trim().is_empty()) {
            // The box itself, written in and checked. Only a box Windows
            // does not list is clicked by its look.
            let point = |key: &str| params.get(key).and_then(|v| v.as_f64());
            let screen = self.platform.virtual_screen();
            let near = point("x").zip(point("y")).map(|(x, y)| map_normalized(x, y, screen));
            use crate::elements::{best_box, is_address_bar, means_address_bar};
            let (mut items, _) = self.platform.screen_items(false).await;
            let mut at = best_box(&into, near, &items);
            // "Write in the search box" on a page that is scrolled down:
            // the page's own box is meant, not the browser's address bar.
            if at.is_some_and(|at| is_address_bar(&items[at].name))
                && !means_address_bar(&into)
                && self.platform.bring_box(&into).await
            {
                for _ in 0..8 {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    let (mut now, _) = self.platform.screen_items(false).await;
                    now.retain(|item| !is_address_bar(&item.name));
                    if let Some(found) = best_box(&into, None, &now) {
                        (items, at) = (now, Some(found));
                        break;
                    }
                }
            }
            if let Some(at) = at {
                let mut mouse = Map::new();
                mouse.insert("animate".into(), json!("fast"));
                mouse.insert("guardUserInput".into(), json!(false));
                return self.platform.fill_item(&items[at], &fill(), &mouse).await;
            }
            let mut click = Map::new();
            click.insert("target".into(), json!(into));
            for key in ["x", "y"] {
                if let Some(v) = params.get(key) {
                    click.insert(key.into(), v.clone());
                }
            }
            let clicked = self.vision_click(&click).await?;
            if clicked.data.as_ref().is_none_or(|d| d.get("clicked").is_none()) {
                return Ok(clicked);
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let mut only_text = Map::new();
        if let Some(text) = params.get("text") {
            only_text.insert("text".into(), text.clone());
        }
        if param_bool(params, "join", false) {
            only_text.insert("join".into(), json!(true));
        }
        let mut done = self.platform.execute("type_text", &only_text, cancel.clone()).await?;
        if param_bool(params, "enter", false) {
            let mut key = Map::new();
            key.insert("keys".into(), json!("enter"));
            self.platform.execute("key_press", &key, cancel).await?;
            done.message = format!("{} Then pressed Enter.", done.message);
        }
        Ok(done)
    }

    /// Masked frame capture for the live stream / vision.
    pub async fn capture_frame(&self, max_width: u32, quality: u8) -> Result<Capture, CmdError> {
        // Live stream and the brain loop see the screen through here;
        // the "See the screen" toggle governs both, not just the
        // screenshot command.
        if let Some(message) = self.block_for("screen_view") {
            return Err(CmdError {
                code: "permission_denied".into(),
                message,
                data: None,
            });
        }
        self.platform
            .capture("all", "jpeg", quality, max_width, &self.mask_toggle.privacy())
            .await
    }

    /// May the phone see the screen now, and what must be covered?
    pub fn view_privacy(&self) -> Result<crate::masking::CapturePrivacy, CmdError> {
        match self.block_for("screen_view") {
            Some(message) => Err(CmdError::new("permission_denied", message)),
            None => Ok(self.mask_toggle.privacy()),
        }
    }

    // ---- timers / reminders -------------------------------------------

    fn timer_set(&self, params: &Map<String, Value>) -> CmdResult {
        let seconds = param_int(params, "seconds", 0);
        if !(1..=7 * 24 * 3600).contains(&seconds) {
            return Err(CmdError::new(
                "bad_timer",
                "Timer length must be between 1 second and 7 days.",
            ));
        }
        let seconds = seconds as u64;
        let label = param_string(params, "text")
            .map(|t| t.trim().chars().take(200).collect::<String>())
            .filter(|t| !t.is_empty());
        let id = {
            let mut state = self.timers.lock().unwrap();
            state.next_id += 1;
            let id = state.next_id;
            state.entries.push(TimerEntry {
                id,
                label: label.clone(),
                seconds,
                fire_at: Instant::now() + Duration::from_secs(seconds),
            });
            id
        };
        // Fire task: sleeps, then notifies only if the entry is
        // still present (a cancel simply removes it first).
        let timers = self.timers.clone();
        let hub = self.hub.clone();
        let notice_sink = self.notice_sink.clone();
        let log = self.log.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            let fired = {
                let mut state = timers.lock().unwrap();
                let pos = state.entries.iter().position(|e| e.id == id);
                pos.map(|pos| state.entries.remove(pos))
            };
            let Some(entry) = fired else { return };
            let message = match &entry.label {
                Some(label) => format!("Reminder: {label}"),
                None => format!("Timer finished ({}).", human_duration(entry.seconds)),
            };
            if let Some(hub) = &hub {
                hub.broadcast(
                    &json!({"type": "notice", "kind": "timer", "message": message})
                        .to_string(),
                );
            }
            if let Some(sink) = notice_sink.lock().unwrap().as_ref() {
                sink(message.clone());
            }
            log.log(
                &format!("timer-{id}"), "timer", Some("timer_set"), None,
                &Map::new(), true, &message, 0,
            );
        });
        let message = match &label {
            Some(label) => format!(
                "Reminder set for {} from now: {label}",
                human_duration(seconds)
            ),
            None => format!("Timer set for {}.", human_duration(seconds)),
        };
        Ok(HandlerOutput::with_data(message, json!({
            "id": id, "seconds": seconds, "label": label,
        })))
    }

    fn timer_list(&self) -> HandlerOutput {
        let timers = self.running_timers();
        let message = if timers.is_empty() {
            "No timer is running.".to_string()
        } else {
            timers
                .iter()
                .map(|t| match &t.label {
                    Some(label) => format!(
                        "Timer {}: {label}, {} left",
                        t.id,
                        human_duration(t.remaining_seconds)
                    ),
                    None => format!(
                        "Timer {}: {} left",
                        t.id,
                        human_duration(t.remaining_seconds)
                    ),
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        HandlerOutput::with_data(message, json!({
            "timers": timers.iter().map(|t| json!({
                "id": t.id, "label": t.label, "seconds": t.seconds,
                "remainingSeconds": t.remaining_seconds,
            })).collect::<Vec<_>>(),
        }))
    }

    fn timer_cancel(&self, params: &Map<String, Value>) -> CmdResult {
        let id = params.get("id").and_then(|v| v.as_u64());
        let mut state = self.timers.lock().unwrap();
        match id {
            Some(id) => {
                let before = state.entries.len();
                state.entries.retain(|e| e.id != id);
                if state.entries.len() == before {
                    return Err(CmdError::new(
                        "timer_not_found",
                        format!("Timer {id} is not running."),
                    ));
                }
                Ok(HandlerOutput::with_data(
                    format!("Timer {id} cancelled."),
                    json!({"cancelled": 1}),
                ))
            }
            None => {
                let count = state.entries.len();
                state.entries.clear();
                Ok(HandlerOutput::with_data(
                    if count == 0 {
                        "No timer is running.".to_string()
                    } else if count == 1 {
                        "Timer cancelled.".to_string()
                    } else {
                        format!("{count} timers cancelled.")
                    },
                    json!({"cancelled": count}),
                ))
            }
        }
    }

    // ---- undo ----------------------------------------------------------

    /// Remember a successful file action for `undo_last`, from the
    /// handler's own result data (paths the platform reported).
    fn record_reversible(&self, name: &str, data: Option<&Value>, zip_existed_before: bool) {
        let Some(data) = data else { return };
        let path = |key: &str| {
            data.get(key).and_then(|v| v.as_str()).map(std::path::PathBuf::from)
        };
        let action = match name {
            "create_folder" if data.get("created").and_then(|v| v.as_bool()) == Some(true) => {
                path("path").map(|path| ReversibleAction::CreatedFolder { path })
            }
            "create_file" if data.get("created").and_then(|v| v.as_bool()) == Some(true) => {
                path("path").map(|path| ReversibleAction::CreatedFile { made: crate::action_log::written(&path), path })
            }
            "rename_path" => match (path("from"), path("to")) {
                (Some(from), Some(to)) => Some(ReversibleAction::Renamed { from, to }),
                _ => None,
            },
            "zip_path" if !zip_existed_before => {
                path("path").map(|path| ReversibleAction::CreatedFile { made: crate::action_log::written(&path), path })
            }
            _ => None,
        };
        if let Some(action) = action {
            self.log.record_reversible(action);
        }
    }

    /// Send a file to the phone, now or as soon as it is there.
    pub fn file_to_phone(&self, path: &std::path::Path) -> CmdResult {
        if !self.gui_permission_enabled("files") {
            return Err(CmdError::new("not_allowed", "Sending files is turned off in SayDesk under Settings, What it may do."));
        }
        let offer = self.files.offer(path)?;
        let here = self.hub().filter(|h| h.session_count() > 0);
        if let Some(hub) = &here {
            hub.broadcast(&offer.to_string());
        }
        let name = offer["name"].as_str().unwrap_or_default().to_string();
        let size = crate::files::size_in_words(offer["size"].as_u64().unwrap_or(0));
        Ok(HandlerOutput::with_data(
            if here.is_some() { format!("{name} ({size}) goes to your phone.") }
            else { format!("{name} ({size}) waits. It goes to your phone as soon as it is connected.") },
            json!({"name": name, "path": path.display().to_string()}),
        ))
    }

    async fn send_file(&self, params: &Map<String, Value>) -> CmdResult {
        let words = param_string(params, "query").unwrap_or_default();
        let path = match param_string(params, "path").filter(|p| !p.trim().is_empty()) {
            Some(path) => std::path::PathBuf::from(path.trim()),
            None if words.trim().is_empty() => {
                return Err(CmdError::new("bad_params", "Which file?"));
            }
            None => {
                let asked = words.clone();
                let found = tokio::task::spawn_blocking(move || crate::files::find(&asked)).await;
                found.ok().flatten().ok_or_else(|| {
                    CmdError::new("not_found", format!("I found no file for \"{}\".", words.trim()))
                })?
            }
        };
        self.file_to_phone(&path)
    }

    async fn undo_last(&self) -> CmdResult {
        match self.log.undo_last() {
            Ok(Some(message)) => Ok(HandlerOutput::with_data(
                message,
                json!({"undone": true, "remaining": self.log.reversible_len()}),
            )),
            Ok(None) => {
                // Nothing SayDesk did can be reversed; the honest
                // fallback is the app's own undo (Ctrl+Z), said out
                // loud so the user knows which undo ran.
                let mut params = Map::new();
                params.insert("keys".into(), json!("ctrl+z"));
                self.platform.execute("key_press", &params, CancelToken::new()).await?;
                Ok(HandlerOutput::with_data(
                    "No SayDesk file action to undo, so I pressed Ctrl+Z in the current app.",
                    json!({"undone": false, "fallback": "ctrl+z"}),
                ))
            }
            Err(message) => Err(CmdError::new("undo_failed", message)),
        }
    }

    // ---- usage ---------------------------------------------------------

    fn usage_status(&self) -> HandlerOutput {
        let usage = self.usage_today();
        HandlerOutput::with_data(
            format!(
                "Today: {} commands, {} live sessions.",
                usage.commands_today, usage.live_sessions_today
            ),
            json!({
                "date": usage.date,
                "commandsToday": usage.commands_today,
                "liveSessionsToday": usage.live_sessions_today,
            }),
        )
    }

    // ---- keyboard shortcuts --------------------------------------------

    async fn press_keys(&self, keys: &str) -> CmdResult {
        let mut params = Map::new();
        params.insert("keys".into(), json!(keys));
        self.platform.execute("key_press", &params, CancelToken::new()).await
    }

    async fn key_shortcut(&self, name: &str) -> CmdResult {
        let combos = key_combos_for(name).expect("checked by caller");
        for combo in combos {
            self.press_keys(combo).await?;
        }
        Ok(HandlerOutput::with_data(
            shortcut_message(name),
            json!({"keys": combos.join(", ")}),
        ))
    }

    async fn find_in_page(&self, params: &Map<String, Value>) -> CmdResult {
        self.press_keys("ctrl+f").await?;
        if let Some(query) = param_string(params, "query").filter(|q| !q.trim().is_empty()) {
            let mut type_params = Map::new();
            type_params.insert("text".into(), json!(query.trim()));
            self.platform.execute("type_text", &type_params, CancelToken::new()).await?;
            return Ok(HandlerOutput::with_data(
                format!("Finding \"{}\" on this page.", query.trim()),
                json!({"query": query.trim()}),
            ));
        }
        Ok(HandlerOutput::msg("Find box opened."))
    }


    // ---- follow-up ("a little more") ------------------------------------

    fn remember_repeatable(&self, name: &str, params: &Map<String, Value>) {
        if !is_repeatable(name, params) {
            return;
        }
        *self.last_repeatable.lock().unwrap() = Some(LastRepeatable {
            command: name.to_string(),
            params: params.clone(),
            at: Instant::now(),
        });
    }

    /// Resolve `repeat_last` to the command it repeats.
    /// `less` reverses direction where that makes sense
    /// (scroll amount flips, volume up/down swap, zoom swaps).
    fn resolve_repeat(
        &self,
        direction: &str,
    ) -> Result<(String, Map<String, Value>), String> {
        let last = self.last_repeatable.lock().unwrap().clone();
        resolve_repeat_from(last.as_ref(), direction, Instant::now())
    }

    // ---- screen recording ------------------------------------------------

    fn screen_record(&self, params: &Map<String, Value>) -> CmdResult {
        let action = param_string(params, "action")
            .unwrap_or_else(|| "start".to_string());
        if action == "stop" {
            return Ok(match self.stop_recording() {
                Some(path) => HandlerOutput::with_data(
                    format!(
                        "Recording stopped. Saving the video to {}.",
                        path.display()
                    ),
                    json!({"recording": false, "path": path.to_string_lossy()}),
                ),
                None => HandlerOutput::msg("No recording is running."),
            });
        }
        if action != "start" {
            return Err(CmdError::new(
                "bad_record_action",
                "Recording action must be start or stop.",
            ));
        }
        if let Some((path, seconds, elapsed)) = self.recording_status() {
            return Err(CmdError::new(
                "already_recording",
                format!(
                    "Already recording ({} of {} seconds). Say \"stop recording\" to end it; it is saving to {}.",
                    elapsed,
                    seconds,
                    path.display()
                ),
            ));
        }
        // Private-screen check before the first frame: an
        // excluded app or a sensitive screen refuses the start.
        // (ffmpeg then captures raw frames, so the start message
        // warns about switching apps mid-recording.)
        let privacy = self.mask_toggle.privacy();
        if privacy.active() {
            if let Some(info) = self.platform.foreground_info() {
                let plan = crate::masking::classify_privacy(&info, &privacy);
                if plan.masked() {
                    let reason = plan
                        .reason()
                        .map(|r| r.reason_text())
                        .unwrap_or("");
                    return Err(CmdError::new(
                        "private_screen",
                        format!(
                            "Recording was not started: this screen is private right now. {reason}"
                        ),
                    ));
                }
            }
        }
        let requested = param_int(params, "seconds", 0);
        let seconds = crate::record::clamp_seconds(requested);
        let capped = requested > crate::record::MAX_RECORD_SECONDS as i64;
        start_recording(self, seconds, capped)
    }

    fn routine_list(&self) -> HandlerOutput {
        let (routines, pending) = self.routines.list();
        let message = if routines.is_empty() {
            "No routine runs by itself yet.".to_string()
        } else {
            routines.iter().map(|r| r.describe()).collect::<Vec<_>>().join("\n")
        };
        HandlerOutput::with_data(message, json!({
            "routines": routines.iter().map(|r| json!({
                "id": r.id, "command": r.command, "key": r.key,
                "time": r.time_hhmm(), "enabled": r.enabled,
                "description": r.describe(),
            })).collect::<Vec<_>>(),
            "pendingProposals": pending.iter().map(|p| json!({
                "id": p.id, "message": p.message(),
            })).collect::<Vec<_>>(),
        }))
    }

    fn routine_toggle(&self, params: &Map<String, Value>, enable: bool) -> HandlerOutput {
        let target = ["target", "id", "key"]
            .iter()
            .find_map(|k| param_string(params, k));
        let changed = self.routines.toggle(target.as_deref(), enable);
        HandlerOutput::with_data(
            if changed == 0 {
                "I found no routine to change.".to_string()
            } else if enable {
                format!("Routines turned on: {changed}.")
            } else {
                format!("Routines turned off: {changed}.")
            },
            json!({"changed": changed}),
        )
    }

    // ---- provider plan execution -----------------------------------------

    async fn execute_plan(
        &self,
        request: &CommandRequest,
        source: &str,
        steps: Vec<PlanStep>,
        _plan_message: String,
        started: Instant,
    ) -> CommandResult {
        if self.dry_run() {
            let listing = steps
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{}. {}", i + 1, plan_step_summary(s)))
                .collect::<Vec<_>>()
                .join("\n");
            let result = CommandResult::ok(
                &request.id, "ai_plan",
                format!("Dry run plan (nothing was done):\n{listing}"),
                Some(json!({"dryRun": true})),
            );
            self.log_result(request, source, Some("ai_plan"), &Map::new(), &result, started);
            return result;
        }
        if let Err(e) = validate_plan(&steps) {
            let result = CommandResult::err(&request.id, None, "invalid_ai_plan", e, None);
            self.log_result(request, source, Some("ai_plan"), &Map::new(), &result, started);
            return result;
        }
        let danger_reasons = plan_danger_reasons(&steps);
        let mut asked = false;
        // Under ask-every-action each step asks in the dispatcher
        // gate, so a plan-level question would only double-ask.
        if !danger_reasons.is_empty()
            && self.autonomy_level() != AutonomyLevel::AskEveryAction
        {
            let listing = steps
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{}. {}", i + 1, plan_step_summary(s)))
                .collect::<Vec<_>>()
                .join("\n");
            let message = format!(
                "I will do this:\n{listing}\n({}) OK?",
                danger_reasons.join(", ")
            );
            let approved = self.ask_user(source, &message).await;
            asked = true;
            if approved != AskResult::Approved {
                let result = CommandResult::err(
                    &request.id, Some("ai_plan"), "permission_denied",
                    not_approved_message(approved), None,
                );
                self.log_result(request, source, Some("ai_plan"), &Map::new(), &result, started);
                return result;
            }
        }
        // One yes to the whole plan is enough; a step that still has
        // to ask, asks where the command was given.
        let step_source = if asked {
            "brain-confirmed"
        } else if is_desk_source(source) {
            "desk-plan"
        } else {
            "ai-plan"
        };
        let mut messages = Vec::new();
        let mut last_data: Option<Value> = None;
        for step in &steps {
            let step_request = CommandRequest {
                id: request.id.clone(),
                command: Some(step.command.clone()),
                text: None,
                params: step.params.clone(),
            };
            let result = self
                .execute_named(&step_request, step_source, &step.command, step.params.clone(), Instant::now())
                .await;
            messages.push(result.message.clone());
            if !result.ok {
                let final_result = CommandResult::err(
                    &request.id,
                    Some("ai_plan"),
                    result.error.as_deref().unwrap_or("ai_plan_failed"),
                    messages.join(" "),
                    result.data,
                );
                self.log_result(request, source, Some("ai_plan"), &Map::new(), &final_result, started);
                return final_result;
            }
            last_data = result.data;
        }
        // Carry needsConfirmation data up so the phone shows yes/no.
        let data = last_data.filter(|d| {
            d.get("needsConfirmation").and_then(|v| v.as_bool()) == Some(true)
        });
        let result = CommandResult::ok(&request.id, "ai_plan", messages.join(" "), data);
        self.log_result(request, source, Some("ai_plan"), &Map::new(), &result, started);
        result
    }

    fn log_result(
        &self,
        request: &CommandRequest,
        source: &str,
        command: Option<&str>,
        params: &Map<String, Value>,
        result: &CommandResult,
        started: Instant,
    ) {
        self.log.log(
            &request.id,
            source,
            command.or(result.command.as_deref()),
            request.text.as_deref(),
            params,
            result.ok,
            &result.message,
            started.elapsed().as_millis(),
        );
    }

    /// Routine scheduler: first tick +10s, then every minute (v1).
    pub fn start_scheduler(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let dispatcher = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            loop {
                for routine in dispatcher.routines.take_due() {
                    let result = dispatcher
                        .execute_structured(&routine.command, routine.replay_params(), "routine")
                        .await;
                    if let Some(notice) = dispatcher.routines.record_run(&routine.id, result.ok) {
                        if let Some(hub) = &dispatcher.hub {
                            hub.broadcast(&crate::protocol::notice(&notice));
                        }
                    }
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        })
    }
}



/// Commands "a little more" can repeat, in the shape that
/// makes sense to repeat: scrolls, volume up/down (not mute
/// or set-to-level), and zoom in/out.
fn is_repeatable(name: &str, params: &Map<String, Value>) -> bool {
    match name {
        "mouse_scroll" => param_int(params, "amount", 0) != 0,
        "volume" => matches!(
            param_string(params, "action").as_deref(),
            Some("up") | Some("down")
        ),
        "zoom_in" | "zoom_out" => true,
        _ => false,
    }
}

/// Pure follow-up resolution, split out for tests.
fn resolve_repeat_from(
    last: Option<&LastRepeatable>,
    direction: &str,
    now: Instant,
) -> Result<(String, Map<String, Value>), String> {
    let Some(last) = last else {
        return Err(
            "Nothing to repeat yet. Scroll, change the volume or zoom first, \
             then say \"a little more\"."
                .to_string(),
        );
    };
    if now.duration_since(last.at) > REPEAT_WINDOW {
        return Err(
            "That was a while ago, so I am not sure what \"a little more\" \
             means now. Say the whole command once, then \"a little more\" works again."
                .to_string(),
        );
    }
    if direction != "less" {
        return Ok((last.command.clone(), last.params.clone()));
    }
    // "Less": the same action the other way.
    let mut params = last.params.clone();
    let command = match last.command.as_str() {
        "mouse_scroll" => {
            let amount = param_int(&params, "amount", 0);
            params.insert("amount".into(), json!(-amount));
            "mouse_scroll".to_string()
        }
        "volume" => {
            let action = if param_string(&params, "action").as_deref() == Some("up") {
                "down"
            } else {
                "up"
            };
            params.insert("action".into(), json!(action));
            "volume".to_string()
        }
        "zoom_in" => "zoom_out".to_string(),
        "zoom_out" => "zoom_in".to_string(),
        other => other.to_string(),
    };
    Ok((command, params))
}

/// The demo: a sample dry-run plan plus practice commands.
/// Nothing runs and no AI is called; the steps are labelled
/// as a sample so nobody mistakes it for a real plan for
/// their screen.
pub const DEMO_STEPS: &[&str] = &[
    "Open Chrome",
    "Search for \"weather in Dhaka\"",
    "Open the first result",
    "Scroll down to tomorrow's weather",
    "Done: tell you tomorrow's weather",
];

fn demo_output() -> HandlerOutput {
    let listing = DEMO_STEPS
        .iter()
        .enumerate()
        .map(|(i, step)| format!("{}. {step} (not done)", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    HandlerOutput::with_data(
        format!(
            "Demo (no AI, nothing changes on this PC). If you asked me to check \
             tomorrow's weather, the plan would look like this:\n{listing}\n\
             Real practice that works right now, no AI needed: say \"battery status\", \
             \"set a timer for 1 minute\", \"copy a screenshot\", or \
             \"record 5\". Risky actions always ask you first, and \"stop\" ends any task."
        ),
        json!({"demo": true, "dryRun": true, "steps": DEMO_STEPS}),
    )
}

/// Start ffmpeg recording on Windows; honest errors elsewhere
/// and when ffmpeg is missing. The child lives in a waiter
/// thread that ends it cleanly at the time limit or on stop,
/// then notifies phone + desk and writes the action log.
fn start_recording(
    dispatcher: &Dispatcher,
    seconds: u64,
    capped: bool,
) -> CmdResult {
    #[cfg(not(windows))]
    {
        let _ = (dispatcher, seconds, capped);
        Err(CmdError::new(
            "windows_only",
            "Screen recording only works on the Windows PC (it uses ffmpeg's \
             Windows screen capture). Nothing was recorded.",
        ))
    }
    #[cfg(windows)]
    {
        use std::io::Write;
        use std::process::Stdio;
        let Some(ffmpeg) = crate::record::find_ffmpeg() else {
            return Err(CmdError::new(
                "ffmpeg_missing",
                crate::record::ffmpeg_missing_message(),
            ));
        };
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from("."));
        let candidates = crate::record::output_dir_candidates(&home);
        let dir = crate::record::pick_output_dir(&candidates, |p| p.is_dir())
            .unwrap_or_else(|| candidates[0].clone());
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return Err(CmdError::new(
                "record_failed",
                format!("Could not use the folder {}: {e}", dir.display()),
            ));
        }
        let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let path = dir.join(crate::record::record_file_name(&timestamp));
        let mut child = crate::platform::quiet_command(&ffmpeg)
            .args(crate::record::ffmpeg_args(seconds, &path))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                CmdError::new(
                    "record_failed",
                    format!(
                        "ffmpeg could not start ({e}), so nothing was recorded. \
                         Reinstalling ffmpeg (winget install Gyan.FFmpeg) usually fixes this."
                    ),
                )
            })?;
        let stop = CancelToken::new();
        *dispatcher.recording.lock().unwrap() = Some(RecordingState {
            stop: stop.clone(),
            path: path.clone(),
            seconds,
            started: Instant::now(),
        });
        // Waiter: end ffmpeg cleanly ('q' on stdin finalizes the
        // MP4) at the limit or on stop, then report honestly.
        let recording = dispatcher.recording.clone();
        let hub = dispatcher.hub.clone();
        let notice_sink = dispatcher.notice_sink.clone();
        let log = dispatcher.log.clone();
        let wait_path = path.clone();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(seconds);
            while Instant::now() < deadline && !stop.cancelled() {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    _ => std::thread::sleep(Duration::from_millis(100)),
                }
            }
            let stopped_early = stop.cancelled();
            if matches!(child.try_wait(), Ok(None)) {
                if let Some(stdin) = child.stdin.as_mut() {
                    let _ = stdin.write_all(b"q\n");
                    let _ = stdin.flush();
                }
                let give_up = Instant::now() + Duration::from_secs(5);
                while Instant::now() < give_up {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                if matches!(child.try_wait(), Ok(None)) {
                    let _ = child.kill();
                }
            }
            let status = child.wait().ok();
            let size = std::fs::metadata(&wait_path).map(|m| m.len()).unwrap_or(0);
            {
                let mut guard = recording.lock().unwrap();
                if guard.as_ref().is_some_and(|rec| rec.path == wait_path) {
                    *guard = None;
                }
            }
            let (ok, message) = if size > 0 {
                (
                    true,
                    format!(
                        "Recording {} saved to {} ({} KB).",
                        if stopped_early { "stopped early and" } else { "finished and" },
                        wait_path.display(),
                        size / 1024
                    ),
                )
            } else {
                (
                    false,
                    format!(
                        "Recording did not produce a video file (ffmpeg exit: {}). \
                         Nothing was saved. A common cause is an ffmpeg build without \
                         the libx264 encoder; reinstalling with winget install \
                         Gyan.FFmpeg usually fixes it.",
                        status
                            .and_then(|s| s.code())
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "unknown".to_string())
                    ),
                )
            };
            if let Some(hub) = &hub {
                hub.broadcast(
                    &json!({"type": "notice", "kind": "screen_record", "message": message})
                        .to_string(),
                );
            }
            if let Some(sink) = notice_sink.lock().unwrap().as_ref() {
                sink(message.clone());
            }
            log.log(
                "screen-record",
                "screen_record",
                Some("screen_record"),
                None,
                &Map::new(),
                ok,
                &message,
                0,
            );
        });
        let cap_note = if capped {
            " Recordings are at most 60 seconds, so this one is 60."
        } else {
            ""
        };
        Ok(HandlerOutput::with_data(
            format!(
                "Recording the screen for {seconds} seconds. The video will save to {}.{cap_note} \
                 Say \"stop recording\" to end early. Note: the video stays on this PC, \
                 and if you switch to a private app while recording, it will be in the video.",
                path.display()
            ),
            json!({
                "recording": true,
                "seconds": seconds,
                "path": path.to_string_lossy(),
            }),
        ))
    }
}

/// Key combos for the shortcut catalog commands, as sequences for
/// the platform `key_press` primitive (minimize needs two combos:
/// Alt+Space opens the window menu, N picks Minimize).
pub fn key_combos_for(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "next_tab" => &["ctrl+tab"],
        "previous_tab" => &["ctrl+shift+tab"],
        "new_tab" => &["ctrl+t"],
        "close_tab" => &["ctrl+w"],
        "zoom_in" => &["ctrl+equals"],
        "zoom_out" => &["ctrl+minus"],
        "zoom_reset" => &["ctrl+0"],
        "bold_selection" => &["ctrl+b"],
        "italic_selection" => &["ctrl+i"],
        "underline_selection" => &["ctrl+u"],
        "select_all" => &["ctrl+a"],
        "copy" => &["ctrl+c"],
        "paste" => &["ctrl+v"],
        "cut" => &["ctrl+x"],
        "redo" => &["ctrl+y"],
        "refresh_page" => &["ctrl+r"],
        "browser_back" => &["alt+left"],
        "browser_forward" => &["alt+right"],
        "minimize_window" => &["alt+space", "n"],
        "maximize_window" => &["win+up"],
        "task_view" => &["win+tab"],
        // Print Screen copies the whole screen to the clipboard.
        "screenshot_to_clipboard" => &["printscreen"],
        _ => return None,
    })
}

fn shortcut_message(name: &str) -> &'static str {
    match name {
        "next_tab" => "Next tab.",
        "previous_tab" => "Previous tab.",
        "new_tab" => "New tab opened.",
        "close_tab" => "Tab closed.",
        "zoom_in" => "Zoomed in.",
        "zoom_out" => "Zoomed out.",
        "zoom_reset" => "Zoom reset to 100%.",
        "bold_selection" => "Bold toggled on the selection.",
        "italic_selection" => "Italic toggled on the selection.",
        "underline_selection" => "Underline toggled on the selection.",
        "select_all" => "Everything selected.",
        "copy" => "Copied.",
        "paste" => "Pasted.",
        "cut" => "Cut.",
        "redo" => "Redone.",
        "refresh_page" => "Page refreshed.",
        "browser_back" => "Went back.",
        "browser_forward" => "Went forward.",
        "minimize_window" => "Window minimized.",
        "maximize_window" => "Window maximized.",
        "task_view" => "Task View opened.",
        "screenshot_to_clipboard" => "Screenshot copied to the clipboard.",
        _ => "Done.",
    }
}

/// Map normalized 0-1000 coords into a virtual-screen rect (v1).
pub fn map_normalized(x1000: f64, y1000: f64, rect: (i64, i64, i64, i64)) -> (i64, i64) {
    let (left, top, width, height) = rect;
    let x = left + ((x1000 / 1000.0) * (width - 1) as f64).round() as i64;
    let y = top + ((y1000 / 1000.0) * (height - 1) as f64).round() as i64;
    (x, y)
}

// ---- plan validation (allowlist, v1 §8.1 + housekeeping) ----------------

fn allowed_params(command: &str) -> Option<&'static [&'static str]> {
    Some(match command {
        "open_app" | "close_app" => &["name"],
        "open_folder" => &["path"],
        "search_file" => &["query", "maxResults"],
        "send_file" => &["query", "path"],
        "screenshot" => &["format", "quality", "maxWidth", "monitor"],
        "volume" | "brightness" => &["action", "level", "amount"],
        "sleep" | "lock" | "unlock_info" | "clipboard_get" | "system_info"
        | "empty_recycle_bin" | "disk_space" | "battery_status" | "restart_pc"
        | "shutdown_pc" | "show_desktop" | "open_task_manager" | "open_settings"
        | "empty_temp_files" | "wifi_status" => &[],
        "clipboard_set" => &["text"],
        "type_text" => &["text", "into", "x", "y", "enter", "join", "item", "append"],
        "open_url" => &["url"],
        "mouse_move" => &["x", "y"],
        "mouse_click" => &["button", "x", "y", "double"],
        "mouse_scroll" => &["amount", "axis", "at", "at_x", "at_y"],
        "vision_click" => &[
            "target", "number", "button", "double", "mode", "x", "y", "to_x", "to_y", "risky",
        ],
        "click_path" => &["path", "button"],
        "list_screen" => &["about"],
        "draw_picture" => &["what", "where", "svg", "on_top"],
        "key_press" => &["keys"],
        "media_control" | "wifi_control" | "dark_mode" => &["action"],
        "create_folder" => &["name", "parent"],
        "create_file" => &["name", "parent", "text"],
        "zip_path" => &["path"],
        "rename_path" => &["path", "newName"],
        "timer_set" => &["seconds", "text"],
        "screen_record" => &["seconds", "action"],
        "repeat_last" => &["direction"],
        "timer_cancel" => &["id"],
        "find_in_page" => &["query"],
        "timer_list" | "usage_status" | "undo_last" | "demo"
        | "next_tab" | "previous_tab" | "new_tab" | "close_tab"
        | "zoom_in" | "zoom_out" | "zoom_reset"
        | "bold_selection" | "italic_selection" | "underline_selection"
        | "select_all" | "copy" | "paste" | "cut" | "redo"
        | "refresh_page" | "browser_back" | "browser_forward"
        | "minimize_window" | "maximize_window" | "task_view"
        | "screenshot_to_clipboard" => &[],
        _ => return None, // stop/ping/help/routine_* not plannable
    })
}

pub fn validate_plan(steps: &[PlanStep]) -> Result<(), String> {
    if steps.is_empty() || steps.len() > 5 {
        return Err("Plan must have 1-5 steps.".to_string());
    }
    for step in steps {
        let allowed = allowed_params(&step.command)
            .ok_or_else(|| format!("Command '{}' is not allowed in a plan.", step.command))?;
        for key in step.params.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(format!("Param '{key}' is not allowed for '{}'.", step.command));
            }
        }
        validate_step_safety(step)?;
    }
    Ok(())
}

/// The names of a way through menus: a list, or "File > Save as".
pub(crate) fn path_names(value: Option<&Value>) -> Vec<String> {
    let list: Vec<String> = match value {
        Some(Value::Array(list)) => list.iter().filter_map(|v| v.as_str()).map(str::to_string).collect(),
        Some(Value::String(text)) => text.split(['>', '→', '»', '›']).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    list.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect()
}

/// Shells and script hosts an AI plan must never open: open_app +
/// type_text + Enter is arbitrary command execution, so the shell
/// itself is outside the planner/brain/live-voice allowlist. The
/// user can still open a terminal themselves on the PC.
///
/// A loose name counts too: "Windows PowerShell ISE", or "powershel",
/// which the app matcher would correct to PowerShell.
pub fn is_shell_app_name(name: &str) -> bool {
    fn names_a_shell(name: &str) -> bool {
        let name = name.trim().to_lowercase();
        name == "wt"
            || name.contains("command prompt")
            || name.contains("registry editor")
            || name.split(|c: char| !c.is_alphanumeric()).any(|word| {
                matches!(
                    word,
                    "cmd" | "powershell" | "pwsh" | "terminal" | "bash" | "wsl" | "ubuntu"
                        | "debian" | "kali" | "wscript" | "cscript" | "mshta" | "rundll32"
                        | "regedit"
                )
            })
    }
    names_a_shell(name)
        || crate::app_launch::resolve_known_app(name)
            .is_some_and(|found| names_a_shell(found.app.canonical))
}

/// One plan step with the parameters the user is approving. Typed /
/// clipboard text is shown as a length only, never verbatim.
fn plan_step_summary(step: &PlanStep) -> String {
    let p = &step.params;
    let s = |k: &str| param_string(p, k).unwrap_or_default();
    match step.command.as_str() {
        "open_app" | "close_app" => format!("{} \"{}\"", step.command, s("name")),
        "open_url" => format!("open_url {}", s("url")),
        "open_folder" | "zip_path" => format!("{} \"{}\"", step.command, s("path")),
        "rename_path" => format!("rename_path \"{}\" to \"{}\"", s("path"), s("newName")),
        "create_folder" | "create_file" => {
            let parent = s("parent");
            let place = if parent.is_empty() { String::new() } else { format!(" in \"{parent}\"") };
            format!("{} \"{}\"{place}", step.command, s("name"))
        }
        "send_file" => format!("send_file \"{}{}\"", s("query"), s("path")),
        "key_press" => format!("key_press {}", s("keys")),
        "timer_set" => format!(
            "timer_set {} seconds{}",
            param_int(p, "seconds", 0),
            if s("text").is_empty() { String::new() } else { format!(": {}", s("text")) }
        ),
        "vision_click" => format!("vision_click \"{}\"", s("target")),
        "type_text" | "clipboard_set" => {
            format!("{} [{} chars]", step.command, s("text").chars().count())
        }
        other => other.to_string(),
    }
}

fn validate_step_safety(step: &PlanStep) -> Result<(), String> {
    let p = &step.params;
    let s = |k: &str| p.get(k).and_then(|v| v.as_str()).map(|v| v.to_string());
    // Control chars rejected in strings (except newline).
    for v in p.values() {
        if let Some(text) = v.as_str() {
            if text.chars().any(|c| c.is_control() && c != '\n') {
                return Err("Plan text contains control characters.".into());
            }
        }
    }
    match step.command.as_str() {
        "open_app" | "close_app" => {
            let name = s("name").ok_or("app name required")?;
            // Before the generic unsafe-name check, so the brain
            // gets told how to fix a phrase-named app step.
            if parser::app_name_looks_like_instruction(&name) {
                return Err(format!(
                    "'{name}' is a whole instruction, not an app name. \
                     Split it into steps: open the app first, then type/save."
                ));
            }
            if name.chars().count() > 80
                || name.starts_with('-')
                || name.chars().any(|c| ";&|<>`$/\\:\"".contains(c) || c == '\n')
                || [".exe", ".bat", ".cmd", ".ps1", ".msi", ".com", ".scr"]
                    .iter().any(|ext| name.to_lowercase().ends_with(ext))
            {
                return Err(format!("Unsafe app name in plan: {name}"));
            }
            if step.command == "open_app" && is_shell_app_name(&name) {
                return Err(format!(
                    "Opening a shell/terminal ({name}) is not allowed in an AI plan."
                ));
            }
        }
        "open_folder" | "zip_path" | "rename_path" => {
            let path = s("path").ok_or("path required")?;
            if path.chars().count() > 260 || path.starts_with("\\\\") || path.contains(['*', '?']) {
                return Err("Unsafe path in plan.".into());
            }
            if step.command == "rename_path" {
                let new_name = s("newName").ok_or("newName required")?;
                if new_name.contains(['/', '\\']) || new_name.chars().count() > 120 {
                    return Err("Unsafe new name in plan.".into());
                }
            }
        }
        "create_folder" | "create_file" => {
            let name = s("name").ok_or("name required")?;
            let odd = |path: &str| path.starts_with("\\\\") || path.starts_with("//") || path.contains(['*', '?', '<', '>', '|']);
            if name.chars().count() > 120 || odd(&name) {
                return Err("Unsafe file name in plan.".into());
            }
            if s("parent").is_some_and(|parent| parent.chars().count() > 260 || odd(&parent)) {
                return Err("Unsafe path in plan.".into());
            }
            if s("text").is_some_and(|text| text.len() > 400_000) {
                return Err("Text too long in plan.".into());
            }
        }
        "open_url" => {
            let url = s("url").ok_or("url required")?;
            let mut params = Map::new();
            params.insert("url".into(), json!(url));
            let validated = shared::validate_url(&params)
                .map_err(|_| "Unsafe URL in plan.".to_string())?;
            let host = crate::platform::host_of(&validated).to_lowercase();
            if host == "localhost" || host.starts_with("127.") || host.starts_with("10.")
                || host.starts_with("192.168.") || host.starts_with("169.254.")
                // A name before the address hides where it leads; a
                // channel page ("/@name") is fine.
                || validated.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next())
                    .is_some_and(|place| place.contains('@'))
            {
                return Err("Plan URL must be a public website.".into());
            }
        }
        "volume" | "brightness" => {
            let action = s("action").ok_or("action required")?;
            if !matches!(action.as_str(), "up" | "down" | "set" | "mute" | "unmute" | "get") {
                return Err("Bad volume/brightness action in plan.".into());
            }
            if action == "set" && p.get("level").is_none() {
                return Err("set requires level.".into());
            }
        }
        "media_control" => {
            let action = s("action").ok_or("action required")?;
            if !matches!(action.as_str(), "play_pause" | "next" | "previous") {
                return Err("Bad media action in plan.".into());
            }
        }
        "wifi_control" | "dark_mode" => {
            let action = s("action").ok_or("action required")?;
            if !matches!(action.as_str(), "on" | "off" | "toggle") {
                return Err("Bad on/off action in plan.".into());
            }
        }
        "search_file" => {
            let q = s("query").ok_or("query required")?;
            if q.chars().count() > 120 {
                return Err("Search query too long in plan.".into());
            }
        }
        "send_file" => {
            if s("query").or(s("path")).is_none_or(|q| q.trim().is_empty() || q.chars().count() > 260) {
                return Err("send_file needs a query or a path.".into());
            }
        }
        "clipboard_set" | "type_text" => {
            let text = s("text").ok_or("text required")?;
            if text.chars().count() > 2000 {
                return Err("Text too long in plan.".into());
            }
        }
        "key_press" => {
            let keys = s("keys").ok_or("keys required")?.to_lowercase();
            let parts: Vec<&str> = keys
                .split('+')
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .collect();
            let has = |k: &str| parts.contains(&k);
            if keys.chars().count() > 40
                || (has("win") && has("r"))
                || (has("ctrl") && has("alt") && has("delete"))
            {
                return Err("Unsafe keys in plan.".into());
            }
        }
        "click_path" => {
            let names = path_names(p.get("path"));
            if names.is_empty() || names.len() > 8 || names.iter().any(|n| n.chars().count() > 120) {
                return Err("click_path needs 1-8 short names, in their order.".into());
            }
        }
        "draw_picture" => {
            if s("what").is_none_or(|w| w.trim().is_empty() || w.chars().count() > 200) {
                return Err("draw_picture needs \"what\", in a few words.".into());
            }
            if s("where").is_some_and(|w| !matches!(w.as_str(), "screen" | "paint" | "app")) {
                return Err("draw_picture: where is screen, paint or app.".into());
            }
            if let Some(svg) = s("svg").filter(|s| !s.trim().is_empty()) {
                crate::sketch::from_svg(&svg)?;
            }
        }
        "vision_click" => {
            let target = s("target").ok_or("target required")?;
            if target.chars().count() > 120 {
                return Err("Vision target too long in plan.".into());
            }
        }
        "timer_set" => {
            let seconds = param_int(p, "seconds", 0);
            if !(1..=7 * 24 * 3600).contains(&seconds) {
                return Err("Timer length out of range in plan.".into());
            }
            if let Some(text) = s("text") {
                if text.chars().count() > 200 {
                    return Err("Reminder text too long in plan.".into());
                }
            }
        }
        "find_in_page" => {
            if let Some(query) = s("query") {
                if query.chars().count() > 120 {
                    return Err("Find query too long in plan.".into());
                }
            }
        }
        "mouse_scroll" => {
            let amount = param_int(p, "amount", 0);
            if amount == 0 || !(-100..=100).contains(&amount) {
                return Err("Scroll amount out of range in plan.".into());
            }
        }
        "screen_record" => {
            let seconds = param_int(p, "seconds", 5);
            if !(1..=60).contains(&seconds) {
                return Err("Recording length must be 1-60 seconds in a plan.".into());
            }
            if let Some(action) = s("action") {
                if !matches!(action.as_str(), "start" | "stop") {
                    return Err("Bad recording action in plan.".into());
                }
            }
        }
        "repeat_last" => {
            if let Some(direction) = s("direction") {
                if !matches!(direction.as_str(), "more" | "less") {
                    return Err("Bad repeat direction in plan.".into());
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn plan_danger_reasons(steps: &[PlanStep]) -> Vec<String> {
    let mut reasons = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        if catalog::is_dangerous(&step.command) {
            reasons.push(format!("{}: {}", step.command, danger_reason(&step.command)));
        }
        if step.command == "type_text" {
            let text = param_string(&step.params, "text").unwrap_or_default();
            if text.contains('\n') {
                reasons.push("typed text contains Enter, which submits it".to_string());
            }
        }
        if step.command == "key_press" {
            let keys = param_string(&step.params, "keys").unwrap_or_default().to_lowercase();
            if keys.contains("enter") || keys.contains("delete") || keys.contains("backspace")
                || keys == "alt+f4" || keys == "ctrl+w" || keys == "ctrl+q"
            {
                reasons.push(format!("key_press {keys} can close or delete things"));
            }
            if i > 0 && steps[i - 1].command == "type_text" && keys.contains("enter") {
                reasons.push("typing followed by Enter submits the text".to_string());
            }
        }
    }
    reasons
}

fn danger_reason(command: &str) -> &'static str {
    match command {
        "lock" => "locks the PC",
        "sleep" => "puts the PC to sleep",
        "restart_pc" => "restarts the PC",
        "shutdown_pc" => "shuts down the PC",
        "empty_recycle_bin" => "permanently deletes Recycle Bin contents",
        "empty_temp_files" => "deletes temp files",
        "close_app" => "closes an app (unsaved work may be lost)",
        "vision_click" | "mouse_click" => "clicks on screen",
        "wifi_control" => "changes Wi-Fi state",
        "zip_path" => "creates a zip archive",
        "rename_path" => "renames a file/folder",
        "close_tab" => "closes the current tab",
        "undo_last" => "undoes the last file action",
        _ => "cannot be undone easily",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::StubPlatform;

    fn test_dispatcher(hub: Option<Arc<ConfirmHub>>) -> Arc<Dispatcher> {
        let dir = std::env::temp_dir().join(format!("rpca-disp-{}", short_id()));
        Dispatcher::new(
            Arc::new(StubPlatform),
            Arc::new(RoutineStore::new(dir.join("history.json"))),
            Arc::new(ActionLog::new(dir.join("logs"))),
            hub,
            Arc::new(MaskToggle::new(dir.join("config.json"))),
        )
    }

    #[test]
    fn phone_settings_update_partial_and_json() {
        let dispatcher = test_dispatcher(None);
        let before = dispatcher.settings_json();
        assert_eq!(before["privateMode"], false);
        assert_eq!(before["pauseOnUserInput"], true);
        let update = json!({
            "privateMode": true,
            "autonomy": "ask-every-action",
            "speakReplies": true,
            "customInstructions": "  Always use the browser.  ",
            "annotateOnly": true,
            "pauseOnUserInput": false,
            "workSpeed": "fast",
            "unknownKey": 123,
            "dryRun": "not-a-bool",
        });
        let after = dispatcher.apply_settings_update(update.as_object().unwrap());
        assert_eq!(after["privateMode"], true);
        assert_eq!(after["autonomyLevel"], "ask-every-action");
        assert_eq!(after["voiceReply"], true);
        assert_eq!(after["customInstructions"], "Always use the browser.");
        assert_eq!(after["annotateOnly"], true);
        assert_eq!(after["pauseOnUserInput"], false);
        assert_eq!(after["dryRun"], false);
        assert_eq!(after["workSpeed"], "fast");
        let mut saved = AgentConfig::default();
        dispatcher.settings().apply_to_config(&mut saved);
        assert_eq!(DispatcherSettings::from_config(&saved).work_speed.as_str(), "fast");
        assert!(dispatcher.private_mode());
    }

    #[tokio::test]
    async fn a_phone_is_told_when_a_question_is_over() {
        let hub = ConfirmHub::new();
        let (tx, mut rx) = mpsc::channel::<Frame>(16);
        hub.register_session(1, tx);
        let answer = hub.ask("confirm", "Shut down?", Duration::from_millis(30)).await;
        assert!(matches!(answer, AskResult::Timeout));
        let mut seen = Vec::new();
        while let Ok(Frame::Text(frame)) = rx.try_recv() {
            seen.push(serde_json::from_str::<Value>(&frame).unwrap());
        }
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1]["type"], "question_closed");
        assert_eq!(seen[1]["id"], seen[0]["id"]);
    }

    #[tokio::test]
    async fn gate_denial_prevents_lock() {
        let hub = ConfirmHub::new();
        // Register a fake phone session that answers "no".
        let (tx, mut rx) = mpsc::channel::<Frame>(16);
        hub.register_session(1, tx);
        let hub2 = hub.clone();
        tokio::spawn(async move {
            while let Some(Frame::Text(frame)) = rx.recv().await {
                let v: Value = serde_json::from_str(&frame).unwrap();
                if v["type"] == "confirm" {
                    hub2.resolve(v["id"].as_str().unwrap(), false);
                }
            }
        });
        let dispatcher = test_dispatcher(Some(hub));
        let result = dispatcher
            .execute(CommandRequest::new_command("lock", Map::new()), "selftest")
            .await;
        assert!(!result.ok);
        assert_eq!(result.error.as_deref(), Some("permission_denied"));
    }

    #[tokio::test]
    async fn unknown_text_no_provider_plain_english() {
        let dispatcher = test_dispatcher(None);
        let result = dispatcher
            .execute(CommandRequest::new_text("আজ আবহাওয়া কেমন"), "selftest")
            .await;
        assert!(!result.ok);
        assert_eq!(result.error.as_deref(), Some("not_understood"));
        assert!(result.message.contains("not in the built-in list"));
        assert!(result.message.contains("Connect Gemini or ChatGPT"));
        assert!(result.data.unwrap()["suggestions"].as_array().is_some_and(|a| !a.is_empty()));
    }

    struct FakePlanner(PlanOutcome);
    impl ProviderPlanner for FakePlanner {
        fn name(&self) -> &str { "Gemini" }
        fn plan<'a>(&'a self, _text: &'a str) -> BoxFuture<'a, PlanOutcome> {
            let outcome = self.0.clone();
            Box::pin(async move { outcome })
        }
    }

    #[tokio::test]
    async fn provider_error_propagates_with_status() {
        let dispatcher = test_dispatcher(None);
        dispatcher.set_planner(Some(Arc::new(FakePlanner(PlanOutcome::Error(
            ProviderError::http("Gemini", 429, "Quota exceeded for quota metric"),
        )))));
        let result = dispatcher
            .execute(CommandRequest::new_text("কিছু একটা করো"), "phone")
            .await;
        assert_eq!(result.error.as_deref(), Some("provider_error"));
        assert!(result.message.contains("HTTP 429"), "{}", result.message);
        assert!(result.message.contains("Quota exceeded"));
        let data = result.data.unwrap();
        assert_eq!(data["providerError"]["httpStatus"], 429);
        assert_eq!(data["providerError"]["retryable"], true);
    }

    #[tokio::test]
    async fn provider_plan_runs_and_validates() {
        let dispatcher = test_dispatcher(None);
        let mut params = Map::new();
        params.insert("name".into(), json!("chrome; rm -rf"));
        dispatcher.set_planner(Some(Arc::new(FakePlanner(PlanOutcome::Plan {
            steps: vec![PlanStep { command: "open_app".into(), params }],
            message: "ok".into(),
        }))));
        let result = dispatcher
            .execute(CommandRequest::new_text("কিছু করো"), "phone")
            .await;
        assert_eq!(result.error.as_deref(), Some("invalid_ai_plan"));
    }

    #[tokio::test]
    async fn multi_step_text_reaches_planner() {
        // Parser returns None for multi-step goals; with no brain
        // runtime the connected planner must be consulted, not a
        // bare not_understood error.
        let dispatcher = test_dispatcher(None);
        dispatcher.set_planner(Some(Arc::new(FakePlanner(PlanOutcome::Cannot {
            message: "planner was asked".into(),
        }))));
        let result = dispatcher
            .execute(
                CommandRequest::new_text("open notepad then write a story then save it"),
                "phone",
            )
            .await;
        assert_eq!(result.message, "planner was asked");
    }

    #[test]
    fn plan_rejects_phrase_as_app_name() {
        let step = |name: &str| {
            let mut params = Map::new();
            params.insert("name".into(), json!(name));
            PlanStep { command: "open_app".into(), params }
        };
        let err = validate_plan(&[step("notepad write assalamu alaikum")]).unwrap_err();
        assert!(err.contains("whole instruction"), "{err}");
        assert!(validate_plan(&[step("notepad")]).is_ok());
        assert!(validate_plan(&[step("Google Chrome")]).is_ok());
        assert!(validate_plan(&[step("Visual Studio Code")]).is_ok());
    }

    #[test]
    fn a_shell_stays_closed_under_any_of_its_names() {
        for name in [
            "powershell", "Windows PowerShell", "PowerShell ISE", "powershel", "cmd", "wt",
            "Developer Command Prompt for VS", "Git Bash", "Windows Terminal", "Ubuntu 24.04",
            "Registry Editor",
        ] {
            assert!(is_shell_app_name(name), "{name}");
        }
        for name in ["Word", "Google Chrome", "Calculator", "Paint", "Notepad"] {
            assert!(!is_shell_app_name(name), "{name}");
        }
    }

    #[tokio::test]
    async fn retry_only_429_503() {
        let attempts = Arc::new(Mutex::new(0));
        let a = attempts.clone();
        let result: Result<(), ProviderError> = with_provider_retry(3, move || {
            let a = a.clone();
            async move {
                *a.lock().unwrap() += 1;
                Err(ProviderError::http("Gemini", 401, "bad key"))
            }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(*attempts.lock().unwrap(), 1, "401 must not retry");
    }

    #[tokio::test]
    async fn gui_permission_toggle_blocks_every_source() {
        let dispatcher = test_dispatcher(None);
        dispatcher.set_gui_permission("shutdown_pc", false);
        dispatcher.set_gui_permission("type_and_click", false);
        dispatcher.set_gui_permission("screen_view", false);
        // Phone text, structured quick action, brain-confirmed step
        // and routine replay all hit the same hard off.
        for (cmd, source) in [
            ("shutdown_pc", "websocket"),
            ("shutdown_pc", "brain-confirmed"),
            ("type_text", "live-voice"),
            ("mouse_click", "routine"),
            ("screenshot", "websocket"),
        ] {
            let result = dispatcher
                .execute_structured(cmd, Map::new(), source)
                .await;
            assert!(!result.ok, "{cmd} from {source} should be blocked");
            assert_eq!(result.error.as_deref(), Some("permission_denied"));
            assert!(result.message.contains("turned off"), "{}", result.message);
        }
        // Live stream / brain screen capture is blocked too.
        assert!(dispatcher.capture_frame(800, 70).await.is_err());
        // Stop is never blocked, and re-enabling works at once.
        let stop = dispatcher
            .execute_structured("stop", Map::new(), "websocket")
            .await;
        assert!(stop.ok);
        dispatcher.set_gui_permission("type_and_click", true);
        let mut params = Map::new();
        params.insert("text".into(), json!("hi"));
        let typed = dispatcher
            .execute_structured("type_text", params, "websocket")
            .await;
        assert_ne!(typed.error.as_deref(), Some("permission_denied"));
    }

    #[test]
    fn vision_mapping() {
        assert_eq!(map_normalized(500.0, 500.0, (0, 0, 1920, 1080)), (960, 540));
        assert_eq!(map_normalized(0.0, 0.0, (-1920, 0, 3840, 1080)), (-1920, 0));
        assert_eq!(map_normalized(1000.0, 1000.0, (0, 0, 1920, 1080)), (1919, 1079));
    }
}

#[cfg(test)]
mod yes_names {
    use super::*;

    #[test]
    fn the_yes_button_says_what_it_does() {
        for (question, label) in [
            ("Shut down this PC now? Open work may be lost.", "Shut down"),
            ("Lock this PC now?", "Lock"),
            ("Put this PC to sleep now?", "Sleep"),
            ("Click \"Send\"?", "Click it"),
            ("Locker rental page: go on?", "Yes, do it"),
            ("Is this the right file?", "Yes, do it"),
        ] {
            assert_eq!(yes_for_question(question), label, "{question}");
        }
        // The questions the app itself asks are all covered.
        for command in ["empty_recycle_bin", "restart_pc", "shutdown_pc", "lock", "sleep", "empty_temp_files", "undo_last", "close_tab", "close_app", "rename_path", "zip_path", "wifi_control", "new_folder"] {
            let question = gate_message(command, &Map::new());
            assert_ne!(yes_for_question(&question), "Yes, do it", "{command}: {question}");
        }
    }
}
