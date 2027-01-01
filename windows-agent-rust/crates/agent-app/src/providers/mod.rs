//! AI provider connections for the Connect AI screen.
//!
//! Honest status rules: a card says "Connected" only after a real check
//! passed. Keys are verified with one small call, stored only through
//! [`secret_store`], and never logged or shown back.

pub mod chatgpt;
pub mod claude_code;
pub mod gemini_models;
pub mod listen;
pub mod ollama;
pub mod openai_compat;
pub mod planner;
#[cfg(all(test, windows, feature = "core"))]
mod real_tasks;
#[cfg(all(test, windows, feature = "core"))]
mod hidden_tasks;
pub mod secret_store;

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub use secret_store::{default_store, SecretStore};

pub const AI_STUDIO_URL: &str = "https://aistudio.google.com/apikey";
pub const CLAUDE_CONSOLE_URL: &str = "https://console.anthropic.com/settings/keys";
pub const CLAUDE_CODE_INSTALL_URL: &str = "https://code.claude.com/docs/en/setup";
pub const OPENAI_KEYS_URL: &str = "https://platform.openai.com/api-keys";
pub const OLLAMA_URL: &str = "https://ollama.com/download";

/// Model used for Claude API key planning. Config constant: verify the
/// current model name in the Claude Console before release.
pub const CLAUDE_API_MODEL: &str = "claude-haiku-5-5";
/// Model used for OpenAI API key planning. Config constant: verify the
/// current model name on the OpenAI platform before release.
pub const OPENAI_API_MODEL: &str = "gpt-6-luna";
/// Gemini text/planning models. 2.5 models are deprecated/routed: do not
/// use them. Primary for command planning; fallback also does vision.
pub const GEMINI_PRIMARY_MODEL: &str = "gemini-3.5-flash-lite";
pub const GEMINI_FALLBACK_MODEL: &str = "gemini-3.8-flash";
pub const GEMINI_THIRD_MODEL: &str = "gemini-3.6-flash";

/// Folder holding `config.json` and provider settings. With the real
/// core this is exactly core's config folder (`%APPDATA%\RemotePcAgent`
/// on Windows); the mock-only build falls back to the live module's
/// folder, which is the same place on Windows.
pub fn app_config_dir() -> PathBuf {
    #[cfg(feature = "core")]
    {
        agent_core::config::config_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(crate::live::app_data_dir)
    }
    #[cfg(not(feature = "core"))]
    {
        crate::live::app_data_dir()
    }
}

pub fn config_path() -> PathBuf {
    app_config_dir().join("config.json")
}

/// Calls to an AI over one line that stays open. Knocking anew for every
/// step cost up to half a second each time.
pub fn web() -> &'static ureq::Agent {
    static WEB: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .max_idle_connections_per_host(3)
            .build()
    });
    &WEB
}

/// AIs on this PC that the user told SayDesk not to use.
static LEFT_OUT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn left_out(brain: &str) -> bool {
    LEFT_OUT.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|b| b == brain)
}

pub fn leave_out(brain: &str, on: bool) {
    let mut list = LEFT_OUT.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|b| b != brain);
    if on {
        list.push(brain.to_string());
    }
}

/// Raw `config.json` as JSON, if present and readable. Provider code
/// reads only the extra keys it owns; core remains the writer of the
/// known keys.
pub fn config_json() -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(config_path()).ok()?;
    serde_json::from_str(&text).ok()
}

/// Private mode: nothing leaves this PC. When on, brain routing uses
/// only built-in commands, recipes, and loopback local models — every
/// cloud provider (including Claude Code / agy subprocesses, which
/// talk to the cloud) is skipped.
///
/// The flag itself is owned by core config / the Settings UI; until
/// that lands it is read defensively from `config.json` extra keys
/// (`privateMode`, `private_mode`, `privateModeEnabled`, or
/// `privacy.privateMode`) and the `SAYDESK_PRIVATE_MODE` environment
/// variable (which wins when set). Default off.
pub fn private_mode() -> bool {
    if let Ok(v) = std::env::var("SAYDESK_PRIVATE_MODE") {
        match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => return true,
            "0" | "false" | "no" | "off" => return false,
            _ => {}
        }
    }
    let Some(cfg) = config_json() else { return false };
    private_mode_from_json(&cfg)
}

pub fn private_mode_from_json(cfg: &serde_json::Value) -> bool {
    for key in ["privateMode", "private_mode", "privateModeEnabled", "private"] {
        if let Some(b) = cfg[key].as_bool() {
            return b;
        }
    }
    cfg["privacy"]["privateMode"].as_bool().unwrap_or(false)
}

/// A helper program that never opens a console window of its own.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn open_url(url: &str) -> Result<String, String> {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = quiet_command("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn()
        .map(|_| "Opened in your browser.".to_string())
        .map_err(|_| "Could not open the browser. Please open it yourself.".to_string())
}

// ---------------------------------------------------------------------------
// Real provider errors: HTTP status + the provider's own message, a plain
// English explanation, and a fix hint. The key is never shown or logged.
// (v1 hid all of this behind a generic error; that bug must not return.)
// ---------------------------------------------------------------------------

pub fn sanitize_provider_text(text: &str, secret: &str) -> String {
    let mut out = text.to_string();
    let secret = secret.trim();
    if secret.len() >= 8 {
        out = out.replace(secret, "[key hidden]");
    }
    // Also hide anything that looks like a key in a URL query.
    // Scan with an advancing offset: searching from the start after
    // each replacement re-finds the same marker, and the inserted
    // "[key hidden]" grows the string forever (infinite loop).
    for marker in ["key=", "api_key=", "access_token="] {
        let mut from = 0;
        while let Some(rel) = out[from..].find(marker) {
            let value_start = from + rel + marker.len();
            let tail = &out[value_start..];
            let end = tail
                .find(|c: char| c == '&' || c == '"' || c.is_whitespace())
                .unwrap_or(tail.len());
            out = format!(
                "{}[key hidden]{}",
                &out[..value_start],
                &tail[end..]
            );
            from = value_start + "[key hidden]".len();
        }
    }
    if out.chars().count() > 320 {
        out = out.chars().take(320).collect::<String>() + "...";
    }
    out.trim().to_string()
}

fn explain_http(_provider: &str, code: u16) -> (&'static str, &'static str) {
    match code {
        // Almost never the key: something in the request itself.
        400 | 422 => (
            "This model did not accept the request.",
            "Try again, or pick another model under AI.",
        ),
        402 => (
            "This account has no credit left.",
            "Add credit on the provider page, or connect another AI.",
        ),
        401 => (
            "The key was not accepted. It may be wrong, deleted, or for a different account.",
            "Make a new key on the provider page and paste it here.",
        ),
        403 => (
            "The key is not allowed to use this API. The API may not be turned on, or the key may be restricted.",
            "Open the provider page, turn the API on for this key's project, and remove key restrictions. For Gemini, make the key in Google AI Studio.",
        ),
        404 => (
            "The model was not found for this key. The model name may be old, or this key cannot use it yet.",
            "The app will try the backup model. If it still fails, make a fresh key and try again.",
        ),
        429 => (
            "The provider's quota or rate limit has been reached.",
            "Wait a few minutes and try again. Built-in commands still work without AI.",
        ),
        500 | 502 | 503 => (
            "The provider's service is having trouble right now.",
            "Wait a minute and try again. Built-in commands still work without AI.",
        ),
        _ => (
            "The provider answered with an error.",
            "Read the provider message above, fix that, and try again.",
        ),
    }
}
/// Plain words for the errors of the ChatGPT plan route.
pub fn plan_problem(code: &str) -> Option<&'static str> {
    Some(match code {
        "subscription_sharing_usage_limit_exceeded" => {
            "Your ChatGPT plan limit is reached. See ChatGPT Settings, Usage. Another connected AI can take over."
        }
        "subscription_sharing_user_not_eligible" => {
            "Your ChatGPT plan or workspace does not allow this app. Connect another AI."
        }
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            "ChatGPT is busy right now. Try again in a minute."
        }
        "subscription_sharing_unsupported_capability" => {
            "This ChatGPT model does not accept this request. Pick another model under AI."
        }
        _ => return None,
    })
}

/// The model the user picked for a brain, kept by the app's settings.
static MODEL_CHOICES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub fn model_choice(brain: &str) -> Option<String> {
    let choices = MODEL_CHOICES.lock().unwrap();
    choices.iter().find(|(b, _)| b == brain).map(|(_, m)| m.clone())
}

thread_local! {
    static HARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Ask with more thinking and a stronger model while `work` runs.
pub fn with_strength<T>(hard: bool, work: impl FnOnce() -> T) -> T {
    HARD.with(|h| h.set(hard));
    let out = work();
    HARD.with(|h| h.set(false));
    out
}

pub fn is_hard() -> bool {
    HARD.with(|h| h.get())
}

pub fn set_model_choice(brain: &str, model: &str) {
    let mut choices = MODEL_CHOICES.lock().unwrap();
    choices.retain(|(b, _)| b != brain);
    if !model.trim().is_empty() {
        choices.push((brain.to_string(), model.trim().to_string()));
    }
}

/// Extract the provider's own error message from a JSON error body.
pub fn provider_message_from_body(body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        for path in [
            &["error", "message"][..],
            &["error", "status"][..],
            &["message"][..],
            &["detail"][..],
        ] {
            let mut cur = &v;
            let mut ok = true;
            for k in path {
                match cur.get(k) {
                    Some(next) => cur = next,
                    None => { ok = false; break; }
                }
            }
            if ok {
                if let Some(s) = cur.as_str() {
                    if !s.trim().is_empty() {
                        return s.trim().to_string();
                    }
                }
            }
        }
        if let Some(s) = v["error"].as_str() {
            return s.to_string();
        }
    }
    body.trim().chars().take(240).collect()
}

/// Format + log a provider HTTP error. Returns the UI string.
pub fn format_provider_error(provider: &str, code: u16, body: &str, secret: &str) -> String {
    let plan_code = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().and_then(plan_problem));
    if let Some(said) = plan_code {
        let text = format!("{provider} error {code}: {said}");
        log_provider_error(&text);
        return text;
    }
    let raw = provider_message_from_body(body);
    let message = sanitize_provider_text(&raw, secret);
    let message = message.trim_end_matches('.');
    let (why, fix) = explain_http(provider, code);
    let text = if message.is_empty() {
        format!("{provider} error {code}. {why} Fix: {fix}")
    } else {
        format!("{provider} error {code}: {message}. {why} Fix: {fix}")
    };
    log_provider_error(&text);
    text
}

pub fn log_provider_error(text: &str) {
    eprintln!("[provider] {text}");
    // Made-up errors of a test do not belong in the user's log.
    if cfg!(test) {
        return;
    }
    let dir = crate::live::app_data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("provider-errors.log"))
    {
        let _ = writeln!(f, "{secs} {text}");
    }
}

/// Run an HTTP call, retrying ONLY 429/503 with backoff (1s, 2s, 4s).
/// `on_status` shows the retrying state in the UI. Final errors carry
/// the real status + provider message.
pub fn call_with_retry<F>(
    provider: &str,
    secret: &str,
    on_status: &dyn Fn(&str),
    make_call: F,
) -> Result<ureq::Response, String>
where
    F: FnMut() -> Result<ureq::Response, ureq::Error>,
{
    call_with(3, provider, secret, on_status, make_call)
}

/// [`call_with_retry`] with a chosen number of retries.
pub fn call_with<F>(
    retries: u32,
    provider: &str,
    secret: &str,
    on_status: &dyn Fn(&str),
    mut make_call: F,
) -> Result<ureq::Response, String>
where
    F: FnMut() -> Result<ureq::Response, ureq::Error>,
{
    let mut attempt = 0u32;
    loop {
        match make_call() {
            Ok(r) => return Ok(r),
            Err(ureq::Error::Status(code, resp)) => {
                let body = resp.into_string().unwrap_or_default();
                if (code == 429 || code == 503) && attempt < retries {
                    let wait = 1u64 << attempt;
                    on_status(&format!(
                        "{provider} is busy (error {code}). Trying again in {wait} second{}...",
                        if wait == 1 { "" } else { "s" }
                    ));
                    log_provider_error(&format!(
                        "{provider} error {code}, retry {} after {wait}s: {}",
                        attempt + 1,
                        sanitize_provider_text(&provider_message_from_body(&body), secret)
                    ));
                    std::thread::sleep(Duration::from_secs(wait));
                    attempt += 1;
                    continue;
                }
                return Err(format_provider_error(provider, code, &body, secret));
            }
            Err(e) => {
                let detail = sanitize_provider_text(&e.to_string(), secret);
                // The internet is only to blame when no line came about.
                let text = match e.kind() {
                    ureq::ErrorKind::Io => format!(
                        "{provider} did not answer in time. It is very busy or the line broke; try again in a minute. ({detail})"
                    ),
                    _ => format!("Could not reach {provider}. Check your internet connection. ({detail})"),
                };
                log_provider_error(&text);
                return Err(text);
            }
        }
    }
}

/// Real Gemini test: one tiny generateContent call on the primary
/// model, falling back to the backup model on 404. Shows the exact
/// result or the exact provider error.
pub fn test_gemini_key(key: &str, on_status: &dyn Fn(&str)) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Paste your Gemini key first. Get a key opens the page for it.".into());
    }
    let mut last_err = String::new();
    let _ = gemini_models::look_up(key);
    for (i, model) in [GEMINI_PRIMARY_MODEL, GEMINI_FALLBACK_MODEL].iter().enumerate() {
        on_status(&format!("Testing Gemini ({model})..."));
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
        );
        let body = serde_json::json!({
            "contents": [{ "parts": [{ "text": "Reply with only: OK" }] }],
            "generationConfig": { "maxOutputTokens": 8 }
        });
        match call_with_retry("Gemini", key, on_status, || {
            web()
                .post(&url)
                .set("x-goog-api-key", key)
                .timeout(Duration::from_secs(30))
                .send_json(body.clone())
        }) {
            Ok(resp) => {
                let v: serde_json::Value = resp.into_json().unwrap_or_default();
                let text = v["candidates"][0]["content"]["parts"][0]["text"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                return Ok(format!(
                    "Gemini works. Model {model} answered{}",
                    if text.is_empty() { ".".into() } else { format!(": {text}") }
                ));
            }
            Err(e) => {
                let is_404 = e.contains("error 404");
                last_err = e;
                if is_404 && i == 0 {
                    on_status("That model was not found. Trying the backup model...");
                    continue;
                }
                return Err(last_err);
            }
        }
    }
    Err(last_err)
}

/// Real Claude API test: one tiny Messages call.
pub fn test_claude_key(key: &str, on_status: &dyn Fn(&str)) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Paste your Claude API key first.".into());
    }
    on_status("Testing Claude API key...");
    let body = serde_json::json!({
        "model": CLAUDE_API_MODEL,
        "max_tokens": 8,
        "messages": [{ "role": "user", "content": "Reply with only: OK" }]
    });
    let resp = call_with_retry("Claude", key, on_status, || {
        web().post("https://api.anthropic.com/v1/messages")
            .set("x-api-key", key)
            .set("anthropic-version", "2023-06-01")
            .timeout(Duration::from_secs(30))
            .send_json(body.clone())
    })?;
    let v: serde_json::Value = resp.into_json().unwrap_or_default();
    let text = v["content"][0]["text"].as_str().unwrap_or("").trim();
    Ok(format!(
        "Claude API key works. Model {CLAUDE_API_MODEL} answered{}",
        if text.is_empty() { ".".into() } else { format!(": {text}") }
    ))
}

/// Real OpenAI API test: one tiny Responses call.
pub fn test_openai_key(key: &str, on_status: &dyn Fn(&str)) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Paste your OpenAI API key first.".into());
    }
    on_status("Testing OpenAI API key...");
    let body = serde_json::json!({
        "model": OPENAI_API_MODEL,
        "input": "Reply with only: OK",
        "max_output_tokens": 16
    });
    let resp = call_with_retry("OpenAI", key, on_status, || {
        web().post("https://api.openai.com/v1/responses")
            .set("Authorization", &format!("Bearer {key}"))
            .timeout(Duration::from_secs(30))
            .send_json(body.clone())
    })?;
    let v: serde_json::Value = resp.into_json().unwrap_or_default();
    let text = v["output"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|item| item["content"][0]["text"].as_str())
        .unwrap_or("")
        .trim();
    Ok(format!(
        "OpenAI API key works. Model {OPENAI_API_MODEL} answered{}",
        if text.is_empty() { ".".into() } else { format!(": {text}") }
    ))
}

/// Model names on the local Ollama server, or None when Ollama is
/// not running / has no model. Used by brain routing (no side
/// effects: this never starts Ollama).
pub fn ollama_models() -> Option<Vec<String>> {
    if left_out("ollama") {
        return None;
    }
    ollama::models()
}

/// Detect a local Ollama server and list its models. Starts Ollama
/// first when it is installed but not running (Check button path);
/// honest install guidance when it is absent.
pub fn check_ollama() -> Result<String, String> {
    ollama::check()
}

/// Find a program on PATH (and common Windows install folders).
pub fn find_binary(name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    if name == "claude" {
        // Explorer can have an older PATH than the terminal. Prefer the
        // actual executable over the npm .cmd shim, including spaced paths.
        for (env, sub) in [
            ("USERPROFILE", ".local/bin/claude.exe"),
            ("APPDATA", "npm/node_modules/@anthropic-ai/claude-code/bin/claude.exe"),
            ("LOCALAPPDATA", "Programs/ClaudeCode/claude.exe"),
        ] {
            if let Some(dir) = std::env::var_os(env) {
                let candidate = PathBuf::from(dir).join(sub);
                if candidate.is_file() { return Some(candidate); }
            }
        }
    }
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for ext in exts {
                let cand = dir.join(format!("{name}{ext}"));
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    #[cfg(windows)]
    {
        if let Ok(home) = std::env::var("USERPROFILE") {
            for sub in [
                format!(".local\\bin\\{name}.exe"),
                format!("AppData\\Roaming\\npm\\{name}.cmd"),
                format!("AppData\\Local\\Programs\\{name}\\{name}.exe"),
            ] {
                let cand = PathBuf::from(&home).join(sub);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

/// Run a program, capture stdout, kill it after `timeout`.
pub fn run_capture(
    program: &PathBuf,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    let mut child = quiet_command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "That program could not start.".to_string())?;
    // Drain both pipes while waiting: reading only after exit
    // deadlocks once the program fills the pipe buffer (~64 KB),
    // which a long Claude Code answer easily does.
    let mut out_pipe = child.stdout.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(so) = out_pipe.as_mut() {
            let _ = so.read_to_string(&mut buf);
        }
        buf
    });
    let mut err_pipe = child.stderr.take();
    let err_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(se) = err_pipe.as_mut() {
            let _ = se.read_to_string(&mut buf);
        }
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("That took too long, so it was stopped.".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return Err("That program stopped with an error.".into()),
        }
    };
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();

    if !status.success() && out.trim().is_empty() {
        let detail = err.trim().lines().last().unwrap_or("").trim();
        return Err(if detail.is_empty() {
            "That program stopped with an error.".into()
        } else {
            format!("That program stopped with an error: {detail}")
        });
    }
    Ok(out.trim().to_string())
}

pub struct CliStatus {
    pub found: bool,
    pub detail: String,
}

pub static CLAUDE_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn claude_signed_in(s: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(s).ok()
        .and_then(|v| v["loggedIn"].as_bool()) == Some(true)
}
#[test]
fn claude_status_requires_a_valid_login() {
    assert!(claude_signed_in(r#"{"loggedIn":true}"#));
    assert!(!claude_signed_in(r#"{"loggedIn":false}"#));
    assert!(!claude_signed_in("version 2"));
}

/// Detect Claude Code. We never ask for a Claude login in this app:
/// the user installs Claude Code and signs in through Anthropic's own
/// flow; we only drive the unmodified binary as a subprocess.
pub fn check_claude_code() -> CliStatus {
    match find_binary("claude") {
        None => CliStatus {
            found: false,
            detail: "Claude Code was not found on this PC. Install it, sign in there with your Claude account, then check again.".into(),
        },
        Some(path) => {
            let status = run_capture(&path, &["auth", "status"], Duration::from_secs(15));
            let found = status.as_deref().is_ok_and(claude_signed_in);
            CliStatus {
                found,
                detail: if found {
                    "Connected. Claude Code sees the screen and does the work on your Claude plan.".into()
                } else {
                    "Claude Code is installed but signed out. Run claude auth login in a terminal, then press Connect.".into()
                },
            }
        }
    }
}

/// Signed in is not yet working: ask one tiny question as well.
pub fn test_claude_code() -> CliStatus {
    let mut status = check_claude_code();
    if status.found {
        match claude_code::ask("Reply with one word.", "Reply with only: OK", None) {
            Ok(_) => {}
            // Out of plan for now is still connected.
            Err(e) => status = CliStatus { found: e.to_lowercase().contains("limit"), detail: e },
        }
    }
    status
}

/// Optional Antigravity CLI (`agy`), text only.
/// UNVERIFIED: the exact prompt flags of `agy` could not be confirmed;
/// they live in this one constant so they are easy to fix.
pub const AGY_PROMPT_ARGS: &[&str] = &["-p"];

pub fn check_agy() -> CliStatus {
    match find_binary("agy") {
        None => CliStatus {
            found: false,
            detail: "Antigravity CLI (agy) was not found. This one is optional.".into(),
        },
        Some(path) => {
            let version = run_capture(&path, &["--version"], Duration::from_secs(5))
                .unwrap_or_else(|_| "version unknown".into());
            CliStatus {
                found: true,
                detail: format!("Antigravity CLI found ({version}). Text only."),
            }
        }
    }
}

pub fn agy_plan(prompt: &str) -> Result<String, String> {
    let path = find_binary("agy").ok_or_else(|| check_agy().detail)?;
    let mut args: Vec<&str> = AGY_PROMPT_ARGS.to_vec();
    args.push(prompt);
    let out = run_capture(&path, &args, Duration::from_secs(120))?;
    if out.is_empty() {
        Err("Antigravity CLI gave no answer.".into())
    } else {
        Ok(out)
    }
}

#[cfg(test)]
mod private_mode_tests {
    use super::*;

    #[test]
    fn private_flag_read_defensively() {
        assert!(!private_mode_from_json(&serde_json::json!({})));
        assert!(private_mode_from_json(&serde_json::json!({"privateMode": true})));
        assert!(private_mode_from_json(&serde_json::json!({"private_mode": true})));
        assert!(private_mode_from_json(
            &serde_json::json!({"privacy": {"privateMode": true}})
        ));
        assert!(!private_mode_from_json(&serde_json::json!({"privateMode": false})));
    }
}
