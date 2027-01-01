//! Headless CLI mode: `saydesk doctor`, `saydesk try <text>`,
//! `saydesk "<request>"`, `saydesk mcp` (see [`crate::mcp`]).
//!
//! These run the exact same core dispatcher / brain router as the
//! GUI — no window, no separate command path. Permission gates are
//! the same: gated commands ask yes/no in the terminal (the user is
//! sitting right there), brain-loop confirmations and clarification
//! questions also come to the terminal, and GUI permission toggles
//! still hard-block. `--yes` pre-answers the gate for scripts; it is
//! the user's explicit word, never a default.

use std::io::{BufRead, IsTerminal, Write};
#[cfg(feature = "core")]
use std::sync::Arc;
use std::time::Duration;

use crate::providers::secret_store::{KEY_CLAUDE, KEY_CUSTOM_API, KEY_GEMINI, KEY_OPENAI};
use crate::providers;
#[cfg(feature = "core")]
use crate::providers::SecretStore;

const USAGE: &str = "\
SayDesk: voice control for this PC

Usage:
  saydesk                  Open the app window
  saydesk doctor           Check mic, screen, AI providers, relay, hotkey and more
  saydesk try \"<request>\"  Run one request now, without the window
  saydesk \"<request>\"      Same as try
  saydesk mcp              Run as an MCP server (stdio) for other AI assistants
  saydesk add-app <text>   Let SayDesk work inside a program: its MCP start
                           line, its address, or its \"mcpServers\" text
  saydesk --help           This help
  saydesk --version        Version

Options for try:
  --yes                    Answer yes to the safety question in advance
                           (only for commands you already decided on)

Examples:
  saydesk try \"open notepad\"
  saydesk \"volume 50\"
  saydesk doctor";

/// Entry hook from `main`: returns Some(exit code) when the arguments
/// ask for CLI mode, None to open the GUI as usual.
pub fn dispatch() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // GUI flags pass through untouched.
    let rest: Vec<&String> = args
        .iter()
        .filter(|a| a.as_str() != "--mock" && a.as_str() != "--minimized")
        .collect();
    if rest.is_empty() {
        return None;
    }
    let first = rest[0].as_str();
    match first {
        "--help" | "-h" | "help" => {
            println!("{USAGE}");
            Some(0)
        }
        "--version" | "-V" | "version" => {
            println!("SayDesk {}", env!("CARGO_PKG_VERSION"));
            Some(0)
        }
        "doctor" => Some(doctor()),
        "mcp" => Some(crate::mcp::run_stdio()),
        #[cfg(feature = "core")]
        "add-app" => Some(match agent_core::apps::add(&args[1..].join(" ")) {
            Ok(names) => {
                println!("SayDesk can work inside {names} from now on.");
                0
            }
            Err(why) => {
                eprintln!("{why}");
                2
            }
        }),
        // "Send to" in the Explorer. The running app sends them; when
        // none runs, this one opens and does it.
        #[cfg(feature = "core")]
        "--send-to-phone" => {
            crate::shelf::hand_over(&args[1..]);
            if crate::instance::held(crate::instance::APP) {
                crate::instance::show_the_other();
                return Some(0);
            }
            None
        }
        // Not in the help: mcp.rs starts it to ask the person here.
        #[cfg(feature = "core")]
        "ask-user" => Some(crate::ask::run_window()),
        "try" => {
            let (yes, text) = parse_try_args(&rest[1..]);
            if text.trim().is_empty() {
                eprintln!("Say what to try, for example: saydesk try \"open notepad\"");
                return Some(2);
            }
            Some(run_request(&text, yes))
        }
        _ if first.starts_with("--") => {
            eprintln!("Unknown option {first}.\n\n{USAGE}");
            Some(2)
        }
        _ => {
            let (yes, text) = parse_try_args(&rest);
            Some(run_request(&text, yes))
        }
    }
}

fn parse_try_args(args: &[&String]) -> (bool, String) {
    let mut yes = false;
    let mut words: Vec<&str> = Vec::new();
    for a in args {
        if a.as_str() == "--yes" || a.as_str() == "-y" {
            yes = true;
        } else {
            words.push(a.as_str());
        }
    }
    (yes, words.join(" "))
}

/// Ask yes/no in the terminal. Non-terminal stdin (script/pipe)
/// never counts as a yes.
pub fn terminal_confirm(question: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        eprintln!("{question}");
        eprintln!("Not done: this needs a yes from you. Run it in a terminal, or add --yes if you already decided.");
        return false;
    }
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes" | "হ্যাঁ")
}

fn terminal_question(question: &str) -> Option<String> {
    if !std::io::stdin().is_terminal() {
        println!("{question}");
        return None;
    }
    print!("{question} ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).ok()?;
    let answer = line.trim().to_string();
    if answer.is_empty() {
        None
    } else {
        Some(answer)
    }
}

// ---------------------------------------------------------------------------
// doctor
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Pass,
    Warn,
    Fail,
}

struct Report {
    pass: u32,
    warn: u32,
    fail: u32,
}

impl Report {
    fn line(&mut self, level: Level, label: &str, detail: &str) {
        let tag = match level {
            Level::Pass => {
                self.pass += 1;
                "PASS"
            }
            Level::Warn => {
                self.warn += 1;
                "WARN"
            }
            Level::Fail => {
                self.fail += 1;
                "FAIL"
            }
        };
        println!("[{tag}] {label}: {detail}");
    }
}

pub fn doctor() -> i32 {
    let mut r = Report { pass: 0, warn: 0, fail: 0 };
    println!("SayDesk doctor. Checking this PC. Nothing is changed.\n");
    r.line(
        Level::Pass,
        "Version",
        &format!(
            "SayDesk {} on {} ({})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    );

    let secrets = providers::default_store();
    let cfg = providers::config_json();
    let config_path = providers::config_path();
    match &cfg {
        Some(_) => r.line(
            Level::Pass,
            "Settings file",
            &format!("readable at {}", config_path.display()),
        ),
        None if config_path.exists() => r.line(
            Level::Fail,
            "Settings file",
            &format!(
                "{} exists but could not be read as JSON. SayDesk will use defaults; pairing and settings may look reset.",
                config_path.display()
            ),
        ),
        None => r.line(
            Level::Warn,
            "Settings file",
            "not created yet. Open the app once to set up pairing and settings.",
        ),
    }

    let private = providers::private_mode();
    if private {
        r.line(
            Level::Pass,
            "Private mode",
            "ON. Cloud AI is blocked; only built-in commands, saved recipes and local models run.",
        );
    } else {
        r.line(Level::Pass, "Private mode", "off (cloud AI allowed when connected).");
    }
    let mask = cfg
        .as_ref()
        .and_then(|c| c["maskSensitive"].as_bool())
        .unwrap_or(true);
    r.line(
        if mask { Level::Pass } else { Level::Warn },
        "Sensitive-screen masking",
        if mask {
            "on. Password/banking screens are hidden before any screenshot leaves the PC."
        } else {
            "OFF. Screenshots can show private screens to the AI provider. Turn it on in Settings."
        },
    );

    // Microphone (real device check on Windows; honest elsewhere).
    check_mic(&mut r);
    // Screen capture through the real core platform layer.
    check_screen(&mut r);

    // Providers / keys present (presence only, never the key).
    let key_line = |r: &mut Report, label: &str, key: &str, hint: &str| {
        if secrets.get(key).is_some() {
            r.line(Level::Pass, label, "key saved on this PC (press Test in the app to verify it live).");
        } else {
            r.line(Level::Warn, label, hint);
        }
    };
    key_line(&mut r, "Gemini", KEY_GEMINI, "Add your Google AI Studio key to enable live voice.");
    key_line(&mut r, "Claude API", KEY_CLAUDE, "no key saved (optional, pay-per-use).");
    key_line(&mut r, "OpenAI API", KEY_OPENAI, "no key saved (optional, pay-per-use).");

    match providers::chatgpt::saved_record(&secrets) {
        Some(rec) if rec.plan_usage_enabled() => {
            r.line(Level::Pass, "ChatGPT plan", "signed in and plan use is on.");
        }
        Some(_) => r.line(
            Level::Warn,
            "ChatGPT plan",
            "signed in, but plan use is not turned on for this app.",
        ),
        None => r.line(Level::Warn, "ChatGPT plan", "not signed in (optional)."),
    }
    let claude_code = providers::check_claude_code();
    if claude_code.found {
        r.line(Level::Pass, "Claude Code", &claude_code.detail);
    } else {
        r.line(Level::Warn, "Claude Code", "not found (optional).");
    }

    match providers::openai_compat::load_settings() {
        Some(s) if s.enabled => {
            let has_key = secrets.get(KEY_CUSTOM_API).is_some();
            if s.is_local() || has_key {
                r.line(
                    Level::Pass,
                    "Custom provider",
                    &format!(
                        "{} at {} with model {}{}.",
                        s.provider_name(),
                        s.base_url,
                        s.model,
                        if s.is_local() { " (on this PC)" } else { ", key saved" }
                    ),
                );
            } else {
                r.line(
                    Level::Fail,
                    "Custom provider",
                    &format!(
                        "{} is set up ({}, model {}) but no API key is saved, so it cannot run. Paste the key under AI.",
                        s.provider_name(),
                        s.base_url,
                        s.model
                    ),
                );
            }
        }
        Some(_) => r.line(Level::Warn, "Custom provider", "saved but turned off."),
        None => r.line(
            Level::Warn,
            "Custom provider",
            "none set up (optional: OpenRouter, DeepSeek, Vercel, or your own server).",
        ),
    }

    let ollama = providers::ollama::detect(Duration::from_secs(2));
    if ollama.running && !ollama.models.is_empty() {
        r.line(Level::Pass, "Local model (Ollama)", &ollama.line());
    } else if ollama.running {
        r.line(Level::Warn, "Local model (Ollama)", &ollama.line());
    } else if ollama.binary.is_some() {
        r.line(Level::Warn, "Local model (Ollama)", &ollama.line());
    } else {
        r.line(
            Level::Warn,
            "Local model (Ollama)",
            "not installed (optional). The AI page in SayDesk can download a local model.",
        );
    }

    let brain = providers::planner::pick_brain(&secrets);
    if brain.planner.is_some() {
        r.line(
            Level::Pass,
            "AI brain that will run",
            &format!("{}: {}", brain.name, brain.strength_note),
        );
    } else if private {
        r.line(
            Level::Warn,
            "AI brain that will run",
            &format!("{}: {}", brain.name, brain.strength_note),
        );
    } else {
        r.line(
            Level::Warn,
            "AI brain that will run",
            "none connected. Built-in commands work; connect Gemini (free) or another provider for new jobs.",
        );
    }

    // Relay reachability (host answers at all; the phone link itself
    // is a websocket the app opens).
    let relay_url = cfg
        .as_ref()
        .and_then(|c| c["relayUrl"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if relay_url.is_empty() {
        r.line(
            Level::Warn,
            "Phone relay",
            "Use away from home is off, so the phone can only connect on the same Wi-Fi. Switch it on in Pair phone.",
        );
    } else {
        match ureq::get(&relay_url).timeout(Duration::from_secs(6)).call() {
            Ok(resp) => r.line(
                Level::Pass,
                "Phone relay",
                &format!("{relay_url} answered (HTTP {}). The relay host is reachable.", resp.status()),
            ),
            Err(ureq::Error::Status(code, _)) => r.line(
                Level::Pass,
                "Phone relay",
                &format!("{relay_url} answered (HTTP {code}). The relay host is reachable."),
            ),
            Err(e) => r.line(
                Level::Fail,
                "Phone relay",
                &format!(
                    "could not reach {relay_url} ({e}). Check internet, or the relay address in Settings. Same-Wi-Fi phone control still works."
                ),
            ),
        }
    }

    // LAN port.
    let port = cfg
        .as_ref()
        .and_then(|c| c["port"].as_u64())
        .unwrap_or(8765) as u16;
    match std::net::TcpListener::bind(("0.0.0.0", port)) {
        Ok(listener) => {
            drop(listener);
            r.line(
                Level::Pass,
                "Phone port",
                &format!("port {port} is free, so the app can start its phone server."),
            );
        }
        Err(_) => r.line(
            Level::Warn,
            "Phone port",
            &format!(
                "port {port} is already in use. If SayDesk is open, that is expected; if not, another program holds it and the phone server cannot start."
            ),
        ),
    }

    // Hotkey (parse check; registering here would fight the GUI).
    let hotkey = cfg
        .as_ref()
        .and_then(|c| c["hotkey"].as_str())
        .unwrap_or("Ctrl+Shift+Space")
        .to_string();
    match crate::hotkey::keys_of(&hotkey) {
        Ok(_) => r.line(
            Level::Pass,
            "Push-to-talk hotkey",
            &format!("{hotkey} is a valid hotkey (it registers when the app window runs)."),
        ),
        Err(e) => r.line(Level::Fail, "Push-to-talk hotkey", &format!("\"{hotkey}\" is not usable: {e}")),
    }

    check_autostart(&mut r);

    println!(
        "\nDoctor finished: {} passed, {} warning(s), {} failed.",
        r.pass, r.warn, r.fail
    );
    if r.fail > 0 {
        println!("Fix the FAIL lines first; warnings are optional things.");
        1
    } else {
        0
    }
}

#[cfg(windows)]
fn check_mic(r: &mut Report) {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    match host.default_input_device() {
        Some(device) => {
            let name = device.name().unwrap_or_else(|_| "microphone".into());
            r.line(Level::Pass, "Microphone", &format!("default microphone found: {name}."));
        }
        None => r.line(
            Level::Fail,
            "Microphone",
            "Windows reports no default microphone. Plug one in or pick it in Windows sound settings; voice will not work until then (typing still works).",
        ),
    }
    match host.default_output_device() {
        Some(device) => {
            let name = device.name().unwrap_or_else(|_| "speaker".into());
            r.line(Level::Pass, "Speaker", &format!("default speaker found: {name}."));
        }
        None => r.line(Level::Warn, "Speaker", "Windows reports no default speaker; voice replies may be silent."),
    }
}

#[cfg(not(windows))]
fn check_mic(r: &mut Report) {
    r.line(
        Level::Warn,
        "Microphone",
        "cannot check the microphone in this non-Windows test build. On the Windows app this checks the real default device.",
    );
}

#[cfg(all(windows, feature = "core"))]
fn check_autostart(r: &mut Report) {
    if agent_core::platform_windows::autostart_enabled() {
        r.line(Level::Pass, "Start with Windows", "on. SayDesk starts when you sign in.");
    } else {
        r.line(
            Level::Warn,
            "Start with Windows",
            "off (optional). Turn it on in Settings if the phone should reach this PC after a restart.",
        );
    }
}

#[cfg(not(all(windows, feature = "core")))]
fn check_autostart(r: &mut Report) {
    r.line(
        Level::Warn,
        "Start with Windows",
        "cannot check autostart in this build (Windows app only).",
    );
}

#[cfg(feature = "core")]
fn check_screen(r: &mut Report) {
    let agent = agent_core::AgentHandle::new();
    let platform = agent.dispatcher().platform().clone();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => {
            r.line(Level::Warn, "Screen capture", "could not start the check runtime.");
            return;
        }
    };
    let capture = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(10),
            platform.capture("primary", "jpeg", 50, 320, &agent_core::masking::CapturePrivacy::default()),
        )
        .await
    });
    match capture {
        Ok(Ok(shot)) => {
            let masked = if shot.masked {
                " The screen is currently masked as sensitive, which is the safe behavior."
            } else {
                ""
            };
            r.line(
                Level::Pass,
                "Screen capture",
                &format!(
                    "works ({}x{} test frame, {} bytes, not saved or sent anywhere).{masked}",
                    shot.width,
                    shot.height,
                    shot.bytes.len()
                ),
            );
        }
        Ok(Err(e)) => r.line(
            if cfg!(windows) { Level::Fail } else { Level::Warn },
            "Screen capture",
            &format!(
                "failed: {}. Vision commands and the brain loop cannot see the screen until this works.",
                e.message
            ),
        ),
        Err(_) => r.line(
            Level::Fail,
            "Screen capture",
            "timed out after 10 seconds. Vision commands will not work until capture responds.",
        ),
    }
}

#[cfg(not(feature = "core"))]
fn check_screen(r: &mut Report) {
    r.line(
        Level::Warn,
        "Screen capture",
        "cannot check screen capture in this mock-only build (no real core).",
    );
}

// ---------------------------------------------------------------------------
// try / bare request: same dispatcher + brain router as the GUI.
// ---------------------------------------------------------------------------

#[cfg(feature = "core")]
pub struct HeadlessAgent {
    pub agent: Arc<agent_core::AgentHandle>,
    pub runtime: tokio::runtime::Runtime,
}

/// Build the core agent exactly like the GUI adapter does: brain
/// router (strongest-first, private-mode aware) + primary planner.
/// Shared by CLI and MCP so both get identical gates and routing.
#[cfg(feature = "core")]
pub fn build_headless_agent(secrets: &Arc<dyn SecretStore>) -> Result<HeadlessAgent, String> {
    let agent = agent_core::AgentHandle::new();
    let router = providers::planner::brain_router(secrets);
    let primary = router
        .connected()
        .into_iter()
        .next()
        .map(|p| p as Arc<dyn agent_core::ProviderPlanner>);
    let dispatcher = agent.dispatcher();
    dispatcher.set_planner(primary);
    dispatcher.set_brain(Some(agent_core::brain::BrainRuntime::with_file_recipes(
        router,
        agent_core::brain::BrainConfig::default(),
    )));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("saydesk-cli")
        .build()
        .map_err(|_| "Could not start the SayDesk core runtime.".to_string())?;
    Ok(HeadlessAgent { agent, runtime })
}

/// Terminal surface for the brain loop: progress lines, yes/no gate,
/// clarification questions — the desk channel, in text.
#[cfg(feature = "core")]
struct TerminalChannel {
    yes: bool,
}

#[cfg(feature = "core")]
impl agent_core::brain::PhoneChannel for TerminalChannel {
    fn progress(&self, message: &str) {
        println!("  {message}");
    }
    fn confirm<'a>(
        &'a self,
        message: &'a str,
        _timeout: Duration,
    ) -> agent_core::platform::BoxFuture<'a, agent_core::dispatcher::AskResult> {
        let yes = self.yes;
        let message = message.to_string();
        Box::pin(async move {
            if yes || terminal_confirm(&message) {
                agent_core::dispatcher::AskResult::Approved
            } else {
                agent_core::dispatcher::AskResult::Denied
            }
        })
    }
    fn ask_question<'a>(
        &'a self,
        question: &'a str,
        _timeout: Duration,
    ) -> agent_core::platform::BoxFuture<'a, Option<String>> {
        let question = question.to_string();
        Box::pin(async move { terminal_question(&question) })
    }
}

#[cfg(feature = "core")]
fn run_request(text: &str, yes: bool) -> i32 {
    let secrets = providers::default_store();
    let headless = match build_headless_agent(&secrets) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let dispatcher = headless.agent.dispatcher().clone();
    let result = headless.runtime.block_on(async {
        // Known built-in command? Run it through the dispatcher
        // directly (same parser, permissions, action log). Gated
        // commands ask in the terminal first, then run as
        // "brain-confirmed" — the user just said yes, once.
        if let Some(parsed) = agent_core::parser::parse(text) {
            if agent_core::catalog::is_gated(&parsed.command) {
                if yes || terminal_confirm(&format!("Run '{}'? This is a safety-gated command.", parsed.command)) {
                    return dispatcher
                        .execute_structured(&parsed.command, parsed.params, "brain-confirmed")
                        .await;
                }
                return agent_core::CommandResult::err(
                    "cli",
                    Some(&parsed.command),
                    "permission_denied",
                    "You said no, so it was not done.",
                    None,
                );
            }
            let result = dispatcher.execute_text_via(text).await;
            // vision_click two-step: cursor moved, click needs yes/no.
            if result.ok
                && result
                    .data
                    .as_ref()
                    .and_then(|d| d["needsConfirmation"].as_bool())
                    .unwrap_or(false)
            {
                println!("{}", result.message);
                let approved = yes || terminal_confirm("Click there?");
                let mut params = serde_json::Map::new();
                params.insert("confirm".into(), serde_json::json!(approved));
                return dispatcher
                    .execute_structured("vision_click", params, "cli")
                    .await;
            }
            return result;
        }
        // New / multi-step request: the brain loop, with the terminal
        // as the desk surface for progress, gates and questions.
        let channel: Arc<dyn agent_core::brain::PhoneChannel> =
            Arc::new(TerminalChannel { yes });
        if !matches!(agent_core::phrases::read(text), agent_core::phrases::Reading::Unknown) {
            dispatcher.set_desk_asker(Some(channel));
            return dispatcher
                .execute(agent_core::CommandRequest::new_text(text), "desk-cli")
                .await;
        }
        dispatcher
            .execute_brain_goal_from(text, agent_core::brain::GoalSource::DeskType, Some(channel))
            .await
    });
    print_result(&result);
    if result.ok {
        0
    } else {
        1
    }
}

#[cfg(not(feature = "core"))]
fn run_request(_text: &str, _yes: bool) -> i32 {
    eprintln!(
        "This build has no real core (mock-only), so it cannot run commands. Build the normal SayDesk app, or open the window with --mock for the demo."
    );
    1
}

#[cfg(feature = "core")]
fn print_result(result: &agent_core::CommandResult) {
    if !result.message.trim().is_empty() {
        println!("{}", result.message);
    }
    if let Some(data) = &result.data {
        if let Some(suggestions) = data["suggestions"].as_array() {
            let list: Vec<&str> = suggestions.iter().filter_map(|s| s.as_str()).collect();
            if !list.is_empty() {
                println!("Did you mean: {}?", list.join(", "));
            }
        }
        if data.get("imageBase64").is_some() {
            println!(
                "(screenshot {}x{}{}; not printed)",
                data["width"].as_u64().unwrap_or(0),
                data["height"].as_u64().unwrap_or(0),
                if data["masked"].as_bool().unwrap_or(false) {
                    ", masked as sensitive"
                } else {
                    ""
                }
            );
        }
    }
    if !result.ok {
        if let Some(code) = &result.error {
            eprintln!("(error: {code})");
        }
    }
}

// Small extension so the CLI reads like the GUI path: free text in,
// dispatcher decides parser vs routine vs planner.
#[cfg(feature = "core")]
trait ExecuteTextVia {
    async fn execute_text_via(&self, text: &str) -> agent_core::CommandResult;
}

#[cfg(feature = "core")]
impl ExecuteTextVia for agent_core::dispatcher::Dispatcher {
    async fn execute_text_via(&self, text: &str) -> agent_core::CommandResult {
        self.execute(agent_core::CommandRequest::new_text(text), "cli")
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn try_args_parse_yes_anywhere() {
        let args: Vec<String> = vec!["--yes".into(), "open".into(), "notepad".into()];
        let refs: Vec<&String> = args.iter().collect();
        let (yes, text) = parse_try_args(&refs);
        assert!(yes);
        assert_eq!(text, "open notepad");
        let args: Vec<String> = vec!["volume".into(), "50".into()];
        let refs: Vec<&String> = args.iter().collect();
        let (yes, text) = parse_try_args(&refs);
        assert!(!yes);
        assert_eq!(text, "volume 50");
    }
}
