//! Real core adapter: the GUI / providers / live voice wired to
//! `agent-core` (`AgentHandle` + dispatcher + brain loop).
//!
//! Wiring summary:
//! - start/stop -> `AgentHandle::start/stop` on an owned tokio runtime
//!   (LAN server + relay + routine scheduler).
//! - Typed/spoken goals -> `Dispatcher::execute_brain_goal_from`
//!   (DeskType / DeskVoice / Phone) with a desk `PhoneChannel` that
//!   feeds the GUI loop bar, confirm banner and clarification box.
//! - Planner router -> `providers::planner::brain_router` installed via
//!   `dispatcher.set_brain(...)` + `set_planner(primary)`; refreshed
//!   when provider keys/sign-ins change and before every goal.
//! - Live-voice function calls -> `Dispatcher::execute_structured`.
//!   Desk/GUI housekeeping asks Yes/No in the GUI first, then runs
//!   with the core gate bypassed (`brain-confirmed`: the user already
//!   said yes once). Phone-voice housekeeping goes straight to the
//!   core, whose gate broadcasts the existing `confirm` message to
//!   the phone and waits for `confirm_result`.
//! - Phone voice -> core routes `voice_start`/mic frames to our
//!   `LiveVoiceHandler`; we run the existing `PhoneVoiceBridge` with a
//!   `VoiceDownlink` over the core session socket (`VoiceSink`:
//!   voice_ready/state/transcript/flush + RPA1 reply frames). Core
//!   already caps live-screen at 2 fps while a voice session is open.
//! - Pairing code/QR/relay URL, settings and permissions persist in
//!   the core config.json (v1 keys + preserved extra keys); history
//!   and activity come from the core action log file.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_core::action_log::ActionLog;
use agent_core::agent::{AgentHandle, AgentStatus};
use agent_core::brain::{BrainRuntime, GoalSource, PhoneChannel};
use agent_core::catalog;
use agent_core::dispatcher::{validate_plan, AskResult, PlanStep};
use agent_core::platform::BoxFuture;
use agent_core::protocol::PcState;
use agent_core::relay::RelayState;
use agent_core::voice::{LiveVoiceHandler, VoiceSink, VoiceStart};
use tokio::sync::oneshot;

use crate::adapter::{
    confirmation_prompt, default_permissions, normalize_command, unknown_command_message,
    ActivityItem, AnnotationItem, BrainUiEvent, ChecklistItem, CommandOutcome, CommandRequest,
    CoreAdapter, GoalSourceKind, JobRecord, LoopProgress, NotchFacts, MonitorItem, PermissionItem,
    SettingsSnapshot, StatusSnapshot, StepRecord, TimerItem,
};

fn annotation_item(a: &agent_core::brain::Annotation) -> AnnotationItem {
    AnnotationItem {
        x: a.x,
        y: a.y,
        px: a.px,
        py: a.py,
        label: a.label.clone(),
        acting: a.acting,
    }
}
use crate::live::phone_voice::{self, PhoneVoiceBridge, VoiceDownlink};
use crate::providers::planner;
use crate::providers::SecretStore;

struct Inner {
    loop_progress: Option<LoopProgress>,
    confirm_prompt: Option<String>,
    pending_confirm: Option<(u64, oneshot::Sender<bool>)>,
    pending_question: Option<(u64, oneshot::Sender<String>)>,
    /// GUI-confirmed dispatch waiting for the Yes/No banner answer.
    pending_dispatch: Option<(String, CommandRequest)>,
    counter: u64,
    /// Session events (start/stop/pairing) shown above the action log.
    activity: Vec<ActivityItem>,
    phone_seen: bool,
    autostart: bool,
    paused_reason: String,
    brain_event_sink: Option<Arc<dyn Fn(BrainUiEvent) + Send + Sync>>,
}

impl Inner {
    fn log(&mut self, title: &str, detail: &str, state: &str) {
        self.activity.insert(
            0,
            ActivityItem {
                time: chrono::Local::now().format("%H:%M").to_string(),
                title: title.into(),
                detail: detail.into(),
                state: state.into(),
            },
        );
        self.activity.truncate(30);
    }
}

pub struct RealCoreAdapter {
    agent: Arc<AgentHandle>,
    runtime: tokio::runtime::Runtime,
    secrets: Arc<dyn SecretStore>,
    log: ActionLog,
    shared: Arc<Mutex<Inner>>,
}

impl RealCoreAdapter {
    /// Production wiring: v1 config/history paths, core action log.
    pub fn new(secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        let adapter = Self::from_agent(
            AgentHandle::new(),
            ActionLog::default_dir(),
            secrets,
        );
        // Local, not roaming: pictures stay on this PC.
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let folder = PathBuf::from(local).join("SayDesk");
            adapter.agent.dispatcher().timeline().keep_in(Some(folder.join("timeline")));
            adapter.agent.dispatcher().memory().keep_in(Some(folder.join("memory.json")));
            adapter.agent.dispatcher().files().remember_in(folder.join("files.json"));
        }
        adapter
    }

    /// Explicit paths (tests): config/history in a temp dir. The
    /// dispatcher's own action log still uses the default dir (core
    /// has no path knob on `AgentHandle::with_paths`); `log_dir` is
    /// where this adapter reads history from.
    #[cfg(test)]
    pub fn with_paths(
        config_path: PathBuf,
        history_path: PathBuf,
        log_dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
    ) -> Arc<Self> {
        Self::from_agent(
            AgentHandle::with_paths(config_path, history_path),
            log_dir,
            secrets,
        )
    }

    pub fn from_agent(
        agent: Arc<AgentHandle>,
        log_dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
    ) -> Arc<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("remote-pc-agent-core")
            .build()
            .expect("could not start the core runtime");
        #[cfg(windows)]
        let autostart = agent_core::platform_windows::autostart_enabled();
        #[cfg(not(windows))]
        let autostart = false;
        let adapter = Arc::new(Self {
            agent,
            runtime,
            secrets: secrets.clone(),
            log: ActionLog::new(log_dir),
            shared: Arc::new(Mutex::new(Inner {
                loop_progress: None,
                confirm_prompt: None,
                pending_confirm: None,
                pending_question: None,
                pending_dispatch: None,
                counter: 0,
                activity: Vec::new(),
                phone_seen: false,
                autostart,
                paused_reason: String::new(),
                brain_event_sink: None,
            })),
        });
        // Persist usage + granted consent into config.json whenever
        // the dispatcher counts a session or consent is granted.
        {
            let agent = adapter.agent.clone();
            adapter.agent.dispatcher().set_usage_sink(Some(Arc::new(move || {
                let _ = agent.persist_usage();
            })));
            // Phone settings_update: save the dispatcher's enforced
            // settings into config (update_config re-syncs brain).
            let agent = adapter.agent.clone();
            adapter.agent.dispatcher().set_settings_sink(Some(Arc::new(move || {
                let settings = agent.dispatcher().settings();
                let _ = agent.update_config(|cfg| settings.apply_to_config(cfg));
            })));
            let agent = adapter.agent.clone();
            adapter.agent.dispatcher().set_consent_sink(Some(Arc::new(move || {
                let _ = agent.update_config(|cfg| {
                    cfg.extra.insert(
                        "cloudScreenConsent".to_string(),
                        serde_json::json!(true),
                    );
                });
            })));
        }
        // Planner + brain router from whatever is connected right now.
        adapter.refresh_providers();
        // Brain events -> shared status + the GUI overlay sink. The
        // control handle survives provider refreshes, so this one
        // registration stays live for the app's lifetime.
        {
            let shared = adapter.shared.clone();
            let dispatcher = adapter.agent.dispatcher().clone();
            adapter
                .agent
                .dispatcher()
                .brain_control()
                .set_event_sink(Arc::new(move |event| {
                    // Phone mirror: paused/resumed/redirected reach
                    // phone sessions verbatim. Annotation already
                    // goes out through the phone channel, so it is
                    // not broadcast twice here.
                    if !matches!(event, agent_core::brain::BrainEvent::Annotation(_)) {
                        if let Some(hub) = dispatcher.hub() {
                            hub.broadcast(&event.to_json().to_string());
                        }
                    }
                    use agent_core::brain::BrainEvent;
                    let ui_event = match &event {
                        BrainEvent::Annotation(a) => {
                            BrainUiEvent::Annotation(annotation_item(a))
                        }
                        BrainEvent::Paused { reason } => {
                            BrainUiEvent::Paused { reason: reason.clone() }
                        }
                        BrainEvent::Drawing { marks, screen } => {
                            BrainUiEvent::Drawing { marks: marks.clone(), screen: *screen }
                        }
                        BrainEvent::Started => BrainUiEvent::Started,
                        BrainEvent::Finished => BrainUiEvent::Finished,
                        BrainEvent::Resumed => BrainUiEvent::Resumed,
                        BrainEvent::Redirected { goal } => {
                            BrainUiEvent::Redirected { goal: goal.clone() }
                        }
                    };
                    let sink = {
                        let mut inner = shared.lock().unwrap();
                        match &event {
                            BrainEvent::Paused { reason } => {
                                inner.paused_reason = reason.clone();
                                if let Some(progress) = inner.loop_progress.as_mut() {
                                    progress.step_text =
                                        format!("Paused: {reason}");
                                }
                            }
                            BrainEvent::Resumed => inner.paused_reason.clear(),
                            BrainEvent::Annotation(_)
                            | BrainEvent::Drawing { .. }
                            | BrainEvent::Started
                            | BrainEvent::Finished => {}
                            BrainEvent::Redirected { goal } => {
                                if let Some(progress) = inner.loop_progress.as_mut() {
                                    progress.goal = goal.clone();
                                    progress.step_text =
                                        format!("Changing to: {goal}");
                                }
                            }
                        }
                        inner.brain_event_sink.clone()
                    };
                    if let Some(sink) = sink {
                        sink(ui_event);
                    }
                }));
        }
        // Phone voice: core hands voice_start/mic audio to this
        // handler over the phone session socket (direct or relay).
        let handler = Arc::new(PhoneVoiceHandler {
            adapter: Arc::new(PhoneTaggedAdapter(adapter.clone())),
            secrets,
            bridges: Mutex::new(HashMap::new()),
        });
        adapter.agent.set_live_voice(Some(handler));
        adapter
    }

    /// Run a core future to completion from a sync GUI/voice thread.
    /// If called from inside the runtime (should not happen for our
    /// callers), hop to a scoped thread instead of panicking.
    fn block_on<F>(&self, future: F) -> F::Output
    where
        F: Future + Send,
        F::Output: Send,
    {
        if tokio::runtime::Handle::try_current().is_ok() {
            let handle = self.runtime.handle().clone();
            std::thread::scope(|scope| {
                scope
                    .spawn(move || handle.block_on(future))
                    .join()
                    .expect("core task panicked")
            })
        } else {
            self.runtime.block_on(future)
        }
    }

    fn desk_channel(&self) -> Arc<dyn PhoneChannel> {
        Arc::new(DeskChannel {
            shared: self.shared.clone(),
        })
    }

    /// Lifecycle futures (`AgentHandle::stop/restart`) are not Send
    /// (core holds a mutex guard across an await), so they run on the
    /// calling thread's block_on. Our callers are GUI/worker threads,
    /// never runtime workers.
    fn block_on_lifecycle<F>(&self, future: F) -> F::Output
    where
        F: Future,
    {
        debug_assert!(
            tokio::runtime::Handle::try_current().is_err(),
            "lifecycle block_on from inside the runtime"
        );
        self.runtime.block_on(future)
    }

    fn restart_if_running(&self) -> Result<(), String> {
        if self.agent.is_running() {
            self.block_on_lifecycle(self.agent.restart())
                .map(|_| ())
                .map_err(|e| format!("Saved, but restarting failed: {e}"))?;
        }
        Ok(())
    }

    fn permission_enabled(&self, id: &str) -> bool {
        self.agent
            .config()
            .extra
            .get("guiPermissions")
            .and_then(|v| v.get(id))
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    /// History/activity rows from the core action log (today's file,
    /// newest first). Only the fields the log itself records.
    fn log_items(&self, n: usize) -> Vec<ActivityItem> {
        self.log
            .recent(n)
            .into_iter()
            .filter_map(|line| {
                Some(activity_row(&serde_json::from_str(&line).ok()?))
            })
            .collect()
    }

    fn run_structured(&self, req: &CommandRequest, source: &str) -> CommandOutcome {
        let name = normalize_command(&req.name).to_string();
        let params = normalize_args(&name, &req.args);
        let dispatcher = self.agent.dispatcher().clone();
        let result = self.block_on(async move {
            dispatcher.execute_structured(&name, params, source).await
        });
        // vision_click two-step: core moved the cursor and asks first.
        if result.ok
            && result
                .data
                .as_ref()
                .and_then(|d| d.get("needsConfirmation"))
                .and_then(|v| v.as_bool())
                == Some(true)
        {
            let mut inner = self.shared.lock().unwrap();
            inner.counter += 1;
            let id = format!("confirm-{}", inner.counter);
            inner.pending_dispatch = Some((
                id.clone(),
                CommandRequest {
                    name: "vision_click".into(),
                    args: serde_json::json!({ "confirm": true }),
                    source: req.source.clone(),
                },
            ));
            return CommandOutcome::NeedsConfirmation {
                id,
                prompt: result.message,
            };
        }
        if result.ok {
            CommandOutcome::Done {
                message: result.message,
            }
        } else if result.error.as_deref() == Some("unknown_command") {
            CommandOutcome::Failed {
                message: unknown_command_message(&req.name),
            }
        } else {
            CommandOutcome::Failed {
                message: result.message,
            }
        }
    }
}

/// "240 ms" / "1.2 s" / "2 min 5 s" for History rows.
/// One line of the log as a person reads it: what happened, who asked,
/// and how long it took when that was long enough to notice.
fn activity_row(v: &serde_json::Value) -> ActivityItem {
    let text = |key: &str| v[key].as_str().unwrap_or("");
    let ok = v["ok"].as_bool().unwrap_or(false);
    let title = match text("message") {
        "" if ok => "Done.",
        "" => "That did not work.",
        message => message,
    };
    let from = match text("source") {
        "phone" | "websocket" | "http" => "From your phone",
        "live-voice" => "By voice",
        "brain" | "brain-confirmed" => "By the AI",
        "routine" => "By itself",
        "mcp" => "From another app",
        _ => "On this PC",
    };
    let detail = match v["durationMs"].as_u64() {
        Some(ms) if ms >= 1000 => format!("{from}  \u{b7}  {}", fmt_duration_ms(ms)),
        _ => from.to_string(),
    };
    ActivityItem {
        time: text("time").get(11..16).unwrap_or("").to_string(),
        title: title.to_string(),
        detail,
        state: if ok { "done" } else { "failed" }.into(),
    }
}

pub fn fmt_duration_ms(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{} min {} s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// Voice-tool arg shapes -> core catalog params.
fn normalize_args(
    name: &str,
    args: &serde_json::Value,
) -> serde_json::Map<String, serde_json::Value> {
    let mut params = args.as_object().cloned().unwrap_or_default();
    match name {
        "key_press" => {
            if !params.contains_key("keys") {
                if let Some(key) = params.remove("key") {
                    params.insert("keys".into(), key);
                }
            }
        }
        // Spoken text goes on after what is there, as a new word.
        "type_text" => {
            params.insert("join".into(), serde_json::json!(true));
        }
        "mouse_scroll" => {
            if !params.contains_key("amount") {
                let mut word = |key: &str| {
                    params
                        .remove(key)
                        .and_then(|v| v.as_str().map(|s| s.trim().to_lowercase()))
                        .unwrap_or_default()
                };
                let (direction, how_far) = (word("direction"), word("how_far"));
                let far = match (direction.as_str(), how_far.as_str()) {
                    ("top" | "bottom", _) => 100,
                    (_, "little") => 3,
                    (_, "lot") => 20,
                    _ => 7,
                };
                // Core: a positive amount goes up, or to the right.
                let amount = match direction.as_str() {
                    "up" | "top" | "right" => far,
                    _ => -far,
                };
                if matches!(direction.as_str(), "left" | "right") {
                    params.insert("axis".into(), "horizontal".into());
                }
                params.insert("amount".into(), serde_json::json!(amount));
            }
        }
        "volume" => {
            // Voice tool may send action "50" meaning set to 50.
            if let Some(action) = params.get("action").and_then(|v| v.as_str()) {
                if let Ok(level) = action.trim().parse::<i64>() {
                    params.insert("action".into(), serde_json::json!("set"));
                    params.insert("level".into(), serde_json::json!(level.clamp(0, 100)));
                }
            }
        }
        _ => {}
    }
    params
}

/// Which Permissions-screen row governs a catalog command.
fn permission_id_for(command: &str) -> Option<&'static str> {
    // Single mapping lives in agent-core's dispatcher, which now
    // enforces it on every path; this early check only gives the
    // live-voice surface the same message before the confirm gate.
    agent_core::dispatcher::permission_id_for(command)
}

impl CoreAdapter for RealCoreAdapter {
    fn files(&self) -> Option<&agent_core::files::FileDesk> {
        Some(self.agent.dispatcher().files())
    }
    fn send_to_phone(&self, file: &std::path::Path) -> Result<String, String> {
        match self.agent.dispatcher().file_to_phone(file) {
            Ok(output) => Ok(output.message),
            Err(e) => Err(e.message),
        }
    }
    fn notch_facts(&self) -> NotchFacts {
        let brain = self.agent.dispatcher().brain_control();
        let inner = self.shared.lock().unwrap();
        NotchFacts::of(
            inner.confirm_prompt.clone(),
            inner.loop_progress.as_ref(),
            brain.is_running(),
            brain.is_paused() || !inner.paused_reason.is_empty(),
            inner.paused_reason.clone(),
        )
    }
    fn status(&self) -> StatusSnapshot {
        let cfg = self.agent.config();
        let payload = self.agent.pairing_payload();
        let (running, relay_state, relay_problem, pc_state, sessions) = match self.agent.current_status() {
            AgentStatus::Running {
                relay,
                relay_problem,
                pc_state,
                phone_sessions,
                ..
            } => (true, relay, relay_problem, Some(pc_state), phone_sessions),
            AgentStatus::Stopped => (false, RelayState::Disconnected, String::new(), None, 0),
            AgentStatus::Error(_) => (false, RelayState::Disconnected, String::new(), None, 0),
        };
        let mut inner = self.shared.lock().unwrap();
        if sessions > 0 {
            inner.phone_seen = true;
        }
        let dispatcher = self.agent.dispatcher();
        let brain_line = dispatcher
            .brain_status_line()
            .unwrap_or_else(|| "AI: none connected yet".into());
        let brain_note = brain_note_for(&brain_line);
        StatusSnapshot {
            running,
            phone_paired: inner.phone_seen || !dispatcher.phones().list().is_empty(),
            phone_connected: sessions > 0,
            // The PC is on the relay even when the phone is not there.
            relay_connected: relay_state.is_connected(),
            relay_problem,
            relay_url: cfg.relay_url.clone(),
            pc_name: self.agent.pc_name().to_string(),
            local_address: if payload.host.is_empty() {
                format!("Port {} (no Wi-Fi address found)", payload.port)
            } else {
                format!("{}:{}", payload.host, payload.port)
            },
            pairing_code: cfg.pairing_code.clone(),
            current_task: inner
                .loop_progress
                .as_ref()
                .filter(|p| p.state == "working" || p.state == "waiting_for_answer")
                .map(|p| p.goal.clone()),
            brain_line,
            brain_note,
            pc_state: pc_state.map(|s: PcState| s.as_str().to_string()).unwrap_or_default(),
            confirm_prompt: inner.confirm_prompt.clone(),
            loop_progress: inner.loop_progress.clone(),
            usage_commands: dispatcher.usage_today().commands_today,
            usage_live_sessions: dispatcher.usage_today().live_sessions_today,
            timers: dispatcher
                .running_timers()
                .into_iter()
                .map(|t| TimerItem {
                    id: t.id,
                    label: t.label.unwrap_or_default(),
                    remaining_seconds: t.remaining_seconds,
                })
                .collect(),
            brain_running: dispatcher.brain_control().is_running(),
            brain_paused: dispatcher.brain_control().is_paused()
                || !inner.paused_reason.is_empty(),
            paused_reason: inner.paused_reason.clone(),
            screen_rect: dispatcher.platform().virtual_screen(),
        }
    }

    fn activity(&self) -> Vec<ActivityItem> {
        let mut items = self.shared.lock().unwrap().activity.clone();
        items.extend(self.log_items(20));
        items.truncate(30);
        items
    }

    fn history(&self) -> Vec<ActivityItem> {
        self.log_items(50)
    }

    fn jobs(&self) -> Vec<JobRecord> {
        let line = self.agent.dispatcher().timeline();
        line.jobs()
            .into_iter()
            .map(|job| JobRecord {
                steps: job
                    .steps
                    .iter()
                    .map(|s| StepRecord {
                        what: s.what.clone(),
                        note: s.note.clone(),
                        ok: s.ok,
                        picture: s.picture.as_ref().and_then(|p| line.picture(&job.id, p)),
                    })
                    .collect(),
                last_picture: job.last_picture.as_ref().and_then(|p| line.picture(&job.id, p)),
                id: job.id,
                goal: job.goal,
                started: job.started,
                seconds: job.seconds,
                ok: job.ok,
                message: job.message,
            })
            .collect()
    }

    fn forget_jobs(&self) {
        self.agent.dispatcher().timeline().forget_all();
        self.agent.dispatcher().memory().forget_all();
    }

    fn offers(&self) -> Vec<String> {
        self.agent.dispatcher().memory().offers()
    }

    fn remember_command(&self, said: &str) {
        let mut done = agent_core::CommandResult::ok("", "", "", None);
        self.agent.dispatcher().remember_command(said, GoalSource::DeskVoice.as_str(), &mut done);
    }

    fn undo_last_file(&self) -> String {
        self.agent.dispatcher().undo_last_file()
    }

    fn permissions(&self) -> Vec<PermissionItem> {
        default_permissions()
            .into_iter()
            .map(|mut p| {
                p.enabled = self.permission_enabled(&p.id);
                p
            })
            .collect()
    }

    fn checklist(&self) -> Vec<ChecklistItem> {
        let power = crate::away::power();
        vec![
            ChecklistItem {
                id: "sign_in_options".into(),
                title: "Ask for the password after sleep".into(),
                detail: "So nobody else can open the PC while you are out.".into(),
                done: power.password_after_sleep == Some(true),
            },
            ChecklistItem {
                id: "screen_timeout".into(),
                title: "Let the screen go dark".into(),
                detail: "The PC keeps working with the screen off.".into(),
                done: power.screen_goes_off(),
            },
            ChecklistItem {
                id: "sleep_timeout".into(),
                title: "Never sleep while plugged in".into(),
                detail: match power.sleep_after {
                    Some(m) if m > 0 => format!("Now it sleeps after {m} minutes, and then your phone cannot reach it."),
                    _ => "A sleeping PC cannot be reached from outside.".into(),
                },
                done: power.never_sleeps(),
            },
        ]
    }

    fn settings(&self) -> SettingsSnapshot {
        let cfg = self.agent.config();
        let extra_bool = |key: &str, fallback: bool| {
            cfg.extra
                .get(key)
                .and_then(|v| v.as_bool())
                .unwrap_or(fallback)
        };
        let brain = agent_core::brain::BrainSettings::from_agent_config(&cfg);
        let mut monitors = vec![
            MonitorItem { value: "all".into(), label: "All screens".into() },
            MonitorItem { value: "primary".into(), label: "Main screen".into() },
        ];
        for m in agent_core::platform::default_monitors() {
            monitors.push(MonitorItem {
                value: m.index.to_string(),
                label: format!(
                    "Display {} ({}x{}{})",
                    m.index + 1,
                    m.rect.2,
                    m.rect.3,
                    if m.primary { ", main" } else { "" }
                ),
            });
        }
        SettingsSnapshot {
            start_with_windows: self.shared.lock().unwrap().autostart,
            hide_private_screen: cfg.mask_sensitive,
            wake_enabled: cfg.wake_poll_enabled,
            wake_sleep_again: cfg.wake_poll_resleep,
            close_to_tray: extra_bool("closeToTray", true),
            speak_replies: extra_bool("speakReplies", true),
            live_voice: cfg
                .extra
                .get("liveVoice")
                .and_then(|v| v.as_str())
                .unwrap_or(crate::live::DEFAULT_VOICE)
                .to_string(),
            live_sees_screen: extra_bool("liveSeesScreen", true),
            hotkey: cfg
                .extra
                .get("hotkey")
                .and_then(|v| v.as_str())
                .unwrap_or("Ctrl+Shift+Space")
                .to_string(),
            private_mode: cfg.private_mode,
            autonomy_level: cfg.autonomy_level.as_str().to_string(),
            custom_instructions: cfg.custom_instructions.clone(),
            work_speed: brain.work_speed.as_str().to_string(),
            monitor: brain.monitor.capture_param(),
            monitors,
            voice_reply: brain.voice_reply,
            pause_on_user_input: brain.pause_on_user_input,
            annotate_only: brain.annotate_only,
            dry_run: extra_bool("dryRun", false),
            cloud_screen_consent: extra_bool("cloudScreenConsent", false),
            exclude_capture_apps: cfg.exclude_capture_apps.join("\n"),
            clipboard_sync: extra_bool("clipboardSync", false),
            keep_timeline: extra_bool("keepTimeline", true),
        }
    }

    fn start(&self) -> Result<String, String> {
        self.refresh_providers();
        let addr = self.block_on_lifecycle(self.agent.start())?;
        let msg = format!("Started. Your phone can connect now ({addr}).");
        self.shared.lock().unwrap().log("Started", &msg, "done");
        Ok(msg)
    }

    fn stop(&self) -> Result<String, String> {
        let _ = self.stop_current_task();
        self.block_on_lifecycle(self.agent.stop());
        self.shared
            .lock()
            .unwrap()
            .log("Stopped", "Your phone cannot connect until you start again.", "done");
        Ok("Stopped.".into())
    }

    fn stop_current_task(&self) -> Result<String, String> {
        let stopped = self.agent.dispatcher().stop_current();
        self.agent.dispatcher().brain_control().resume();
        let mut inner = self.shared.lock().unwrap();
        // Unblock a brain loop waiting on the GUI so Stop is instant.
        if let Some((_, tx)) = inner.pending_confirm.take() {
            let _ = tx.send(false);
        }
        inner.pending_question.take();
        inner.confirm_prompt = None;
        inner.paused_reason.clear();
        if let Some(progress) = inner.loop_progress.as_mut() {
            if progress.state == "working" || progress.state == "waiting_for_answer" {
                progress.state = "failed".into();
                progress.step_text = "Stopped".into();
                progress.question = None;
            }
        }
        match stopped {
            Some(name) => {
                inner.log("Stop pressed", &format!("Stopped: {name}"), "done");
                Ok("Stopped the current task.".into())
            }
            None => Ok("Nothing was running.".into()),
        }
    }

    fn pairing_payload(&self) -> String {
        self.agent.pairing_payload().to_qr_json()
    }

    fn regenerate_pairing_code(&self) -> Result<String, String> {
        self.agent
            .regenerate_pairing_code()
            .map_err(|e| format!("Could not save the new code: {e}"))?;
        {
            let mut inner = self.shared.lock().unwrap();
            inner.phone_seen = false;
            inner.log(
                "New pairing code",
                "Scan the new QR code with your phone.",
                "done",
            );
        }
        self.restart_if_running()?;
        Ok("New code made. Scan the QR code again with your phone.".into())
    }

    fn phones(&self) -> Vec<agent_core::phones::Phone> {
        self.agent.dispatcher().phones().list()
    }

    fn remove_phone(&self, id: &str) -> Result<String, String> {
        let name = self
            .phones()
            .into_iter()
            .find(|phone| phone.id == id)
            .map(|phone| phone.name)
            .ok_or("That phone was not found.")?;
        self.block_on_lifecycle(self.agent.remove_phone(id))
            .map_err(|e| format!("Could not remove {name}: {e}"))?;
        self.shared.lock().unwrap().log("Phone removed", &name, "done");
        Ok(format!("{name} can no longer reach this PC."))
    }

    fn set_relay_url(&self, url: &str) -> Result<String, String> {
        let url = url.trim().to_string();
        if !url.is_empty() && !url.starts_with("https://") {
            return Err(
                "That relay address does not look right. It should start with https://".into(),
            );
        }
        self.agent
            .update_config(|cfg| cfg.relay_url = url.clone())
            .map_err(|e| format!("Could not save the relay address: {e}"))?;
        self.restart_if_running()?;
        Ok(if url.is_empty() {
            "Use away from home is off. Your phone must be on the same Wi-Fi.".into()
        } else {
            "Use away from home is on. Open the phone app once on this Wi-Fi, or scan the QR code again.".into()
        })
    }

    fn set_permission(&self, id: &str, enabled: bool) -> Result<(), String> {
        if !default_permissions().iter().any(|p| p.id == id) {
            return Err("That permission was not found.".into());
        }
        let id = id.to_string();
        self.agent
            .update_config(|cfg| {
                let entry = cfg
                    .extra
                    .entry("guiPermissions".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(obj) = entry.as_object_mut() {
                    obj.insert(id, serde_json::json!(enabled));
                }
            })
            .map_err(|e| format!("Could not save that permission: {e}"))
    }

    fn set_setting(&self, key: &str, value: bool) -> Result<(), String> {
        match key {
            "start_with_windows" => {
                #[cfg(windows)]
                {
                    let exe = std::env::current_exe()
                        .map(|p| p.to_string_lossy().to_string())
                        .map_err(|e| format!("Could not find this app: {e}"))?;
                    agent_core::platform_windows::set_autostart(value, &exe)?;
                    self.shared.lock().unwrap().autostart = value;
                    Ok(())
                }
                #[cfg(not(windows))]
                {
                    let _ = value;
                    Err("Start with Windows only works on Windows.".into())
                }
            }
            // MaskToggle re-reads config.json (2 s cache), so the
            // privacy toggle applies without a restart.
            "hide_private_screen" => self
                .agent
                .update_config(|cfg| cfg.mask_sensitive = value)
                .map_err(|e| e.to_string()),
            "wake_enabled" => self
                .agent
                .update_config(|cfg| cfg.wake_poll_enabled = value)
                .map_err(|e| e.to_string()),
            "wake_sleep_again" => self
                .agent
                .update_config(|cfg| cfg.wake_poll_resleep = value)
                .map_err(|e| e.to_string()),
            "private_mode" => self
                .agent
                .update_config(|cfg| cfg.private_mode = value)
                .map_err(|e| e.to_string()),
            "close_to_tray" | "speak_replies" | "live_sees_screen" | "voice_reply"
            | "pause_on_user_input" | "annotate_only" | "dry_run"
            | "cloud_screen_consent" | "clipboard_sync" | "keep_timeline" => {
                let extra_key = match key {
                    "close_to_tray" => "closeToTray",
                    "speak_replies" => "speakReplies",
                    "live_sees_screen" => "liveSeesScreen",
                    "voice_reply" => "voiceReply",
                    "pause_on_user_input" => "pauseOnUserInput",
                    "annotate_only" => "showOnly",
                    "dry_run" => "dryRun",
                    "clipboard_sync" => "clipboardSync",
                    "keep_timeline" => "keepTimeline",
                    _ => "cloudScreenConsent",
                };
                self.agent
                    .update_config(|cfg| {
                        cfg.extra
                            .insert(extra_key.to_string(), serde_json::json!(value));
                    })
                    .map_err(|e| e.to_string())
            }
            _ => Err("That setting was not found.".into()),
        }
    }

    fn set_setting_text(&self, key: &str, value: &str) -> Result<(), String> {
        let value = value.to_string();
        match key {
            "hotkey" | "work_speed" | "monitor" | "live_voice" => {
                let extra_key = match key {
                    "hotkey" => "hotkey",
                    "work_speed" => "workSpeed",
                    "live_voice" => "liveVoice",
                    _ => "monitor",
                };
                self.agent
                    .update_config(|cfg| {
                        cfg.extra
                            .insert(extra_key.to_string(), serde_json::json!(value));
                    })
                    .map_err(|e| e.to_string())
            }
            "autonomy_level" => {
                let level = agent_core::config::AutonomyLevel::from_str_loose(&value)
                    .ok_or("That choice was not understood.")?;
                self.agent
                    .update_config(|cfg| cfg.autonomy_level = level)
                    .map_err(|e| e.to_string())
            }
            "custom_instructions" => self
                .agent
                .update_config(|cfg| cfg.custom_instructions = value)
                .map_err(|e| e.to_string()),
            "exclude_capture_apps" => self
                .agent
                .update_config(|cfg| {
                    cfg.exclude_capture_apps =
                        agent_core::masking::parse_exclude_apps(Some(
                            &serde_json::Value::String(value),
                        ));
                })
                .map_err(|e| e.to_string()),
            _ => Err("That setting was not found.".into()),
        }
    }

    fn open_checklist_item(&self, id: &str) -> Result<String, String> {
        let uri = match id {
            "sign_in_options" => "ms-settings:signinoptions",
            "screen_timeout" | "sleep_timeout" => "ms-settings:powersleep",
            _ => return Err("That step was not found.".into()),
        };
        crate::providers::open_url(uri)?;
        Ok("Windows Settings opened. Change it there, then come back.".into())
    }

    fn dispatch_command(&self, req: CommandRequest) -> CommandOutcome {
        // Live voice: change the running job, or start it if none.
        if req.name == "redirect_task" {
            let goal = req.args["goal"].as_str().unwrap_or("").trim().to_string();
            if goal.is_empty() {
                return CommandOutcome::Failed {
                    message: "Please say the new job again.".into(),
                };
            }
            if self.brain_redirect(&goal) {
                return CommandOutcome::Done {
                    message: format!("OK, changing to: {goal}"),
                };
            }
            let source = if req.source == "phone-voice" {
                GoalSourceKind::Phone
            } else {
                GoalSourceKind::DeskVoice
            };
            return match self.execute_goal_from(&goal, source) {
                Ok(message) => CommandOutcome::Done { message },
                Err(message) => CommandOutcome::Failed { message },
            };
        }
        let name = normalize_command(&req.name).to_string();
        if catalog::entry(&name).is_none() {
            return CommandOutcome::Failed {
                message: unknown_command_message(&req.name),
            };
        }
        // Live-voice tool calls are model output: same allowlist /
        // parameter safety validation as planner and brain steps.
        // ("stop" and switching SayDesk off are not plannable and stay
        // always-available.)
        if !matches!(name.as_str(), "stop" | "saydesk_off") {
            let step = PlanStep {
                command: name.clone(),
                params: normalize_args(&name, &req.args),
            };
            if let Err(e) = validate_plan(std::slice::from_ref(&step)) {
                return CommandOutcome::Failed { message: e };
            }
        }
        if let Some(perm_id) = permission_id_for(&name) {
            if !self.permission_enabled(perm_id) {
                let title = default_permissions()
                    .into_iter()
                    .find(|p| p.id == perm_id)
                    .map(|p| p.title)
                    .unwrap_or_else(|| perm_id.to_string());
                return CommandOutcome::Failed {
                    message: format!(
                        "\"{title}\" is turned off. Turn it on in Permissions if you want it."
                    ),
                };
            }
        }
        let gated = catalog::is_gated(&name);
        // Dry run executes nothing, so there is nothing to confirm.
        if gated && req.source != "phone-voice" && !self.agent.dispatcher().dry_run() {
            // Desk/GUI: ask Yes/No in the GUI banner first. The core
            // gate would ask the phone instead, which is the wrong
            // surface when the user is sitting at the PC.
            let prompt = confirmation_prompt(&name)
                .map(|p| p.to_string())
                .unwrap_or_else(|| format!("Run \"{}\" now?", name.replace('_', " ")));
            let mut inner = self.shared.lock().unwrap();
            inner.counter += 1;
            let id = format!("confirm-{}", inner.counter);
            inner.pending_dispatch = Some((
                id.clone(),
                CommandRequest {
                    name,
                    args: req.args.clone(),
                    source: req.source.clone(),
                },
            ));
            return CommandOutcome::NeedsConfirmation { id, prompt };
        }
        // Phone voice: core gate broadcasts `confirm` to the phone.
        // Everything else runs straight through the dispatcher.
        let source = if req.source == "phone-voice" {
            "live-voice"
        } else {
            req.source.as_str()
        };
        self.run_structured(&req, source)
    }

    fn confirm_command(&self, id: &str, approved: bool) -> CommandOutcome {
        let pending = {
            let mut inner = self.shared.lock().unwrap();
            match inner.pending_dispatch.take() {
                Some((pid, req)) if pid == id => Some(req),
                other => {
                    inner.pending_dispatch = other;
                    None
                }
            }
        };
        match pending {
            Some(req) => {
                if !approved {
                    if req.name == "vision_click" {
                        // Tell core the click was declined so its
                        // pending vision target is cleared.
                        let _ = self.run_structured(
                            &CommandRequest {
                                name: "vision_click".into(),
                                args: serde_json::json!({ "confirm": false }),
                                source: req.source.clone(),
                            },
                            "gui",
                        );
                    }
                    return CommandOutcome::Done {
                        message: "OK, I did not do it.".into(),
                    };
                }
                // The user already said yes in the GUI, so the core
                // phone gate must not ask a second time.
                self.run_structured(&req, "brain-confirmed")
            }
            None => CommandOutcome::Failed {
                message: "That question already ended. Please ask again.".into(),
            },
        }
    }

    fn execute_goal_from(&self, text: &str, source: GoalSourceKind) -> Result<String, String> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err("Type a command first.".into());
        }
        // The job is waiting for an answer: this is the answer, not a
        // new command.
        if !matches!(source, GoalSourceKind::Phone) {
            let waiting = {
                let inner = self.shared.lock().unwrap();
                inner.pending_question.is_some()
                    || (inner.pending_confirm.is_some()
                        && matches!(text.to_lowercase().as_str(), "yes" | "y" | "no" | "n"))
            };
            if waiting {
                return self.answer_clarification(&text);
            }
        }
        // A new instruction while a task runs redirects it. A
        // built-in command ("stop", "volume up") just runs.
        if self.agent.dispatcher().redirect_if_running(&text) {
            let mut inner = self.shared.lock().unwrap();
            if let Some(progress) = inner.loop_progress.as_mut() {
                progress.goal = text.clone();
                progress.step_text = format!("Changing to: {text}");
            }
            inner.log("Goal changed", &text, "running");
            return Ok(format!("OK, changing to: {text}"));
        }
        // Keys/sign-ins may have changed since startup.
        self.refresh_providers();
        {
            let mut inner = self.shared.lock().unwrap();
            inner.loop_progress = Some(LoopProgress {
                goal: text.clone(),
                step_text: "Working on it".into(),
                step_index: 0,
                state: "working".into(),
                question: None,
            });
            inner.log("Goal", &text, "running");
        }
        let core_source = match source {
            GoalSourceKind::DeskType => GoalSource::DeskType,
            GoalSourceKind::DeskVoice => GoalSource::DeskVoice,
            GoalSourceKind::Phone => GoalSource::Phone,
        };
        let dispatcher = self.agent.dispatcher().clone();
        dispatcher.set_desk_asker(Some(self.desk_channel()));
        let goal = text.clone();
        // One path for everything said or typed at the PC: built-in
        // commands run at once, the rest goes to the AI, and any
        // question shows here.
        let result = self.block_on(async move {
            dispatcher
                .execute(agent_core::CommandRequest::new_text(&goal), core_source.as_str())
                .await
        });
        let asks = result.error.as_deref() == Some("need_answer");
        {
            let mut inner = self.shared.lock().unwrap();
            if let Some(progress) = inner.loop_progress.as_mut() {
                progress.state = if result.ok || asks { "done" } else { "failed" }.into();
                progress.step_text = result.message.clone();
                progress.question = None;
            }
            inner.confirm_prompt = None;
            inner.log(
                if result.ok { "Goal done" } else { "Goal failed" },
                &result.message,
                if result.ok { "done" } else { "failed" },
            );
        }
        self.agent.dispatcher().persist_usage();
        if result.ok || asks {
            Ok(result.message)
        } else {
            Err(result.message)
        }
    }

    fn answer_clarification(&self, answer: &str) -> Result<String, String> {
        let answer = answer.trim();
        if answer.is_empty() {
            return Err("Type an answer first.".into());
        }
        let mut inner = self.shared.lock().unwrap();
        if let Some((_, tx)) = inner.pending_question.take() {
            if let Some(progress) = inner.loop_progress.as_mut() {
                progress.question = None;
                progress.state = "working".into();
                progress.step_text = "Working on it".into();
            }
            let _ = tx.send(answer.to_string());
            return Ok("Thanks. Working on it.".into());
        }
        // A typed yes/no can also answer the confirm banner.
        let lowered = answer.to_lowercase();
        if matches!(lowered.as_str(), "yes" | "y" | "no" | "n") {
            if let Some((_, tx)) = inner.pending_confirm.take() {
                inner.confirm_prompt = None;
                let _ = tx.send(matches!(lowered.as_str(), "yes" | "y"));
                return Ok("Thanks. Working on it.".into());
            }
        }
        Err("No question is waiting for an answer.".into())
    }

    fn answer_confirmation(&self, approved: bool) -> bool {
        let mut inner = self.shared.lock().unwrap();
        match inner.pending_confirm.take() {
            Some((_, tx)) => {
                inner.confirm_prompt = None;
                tx.send(approved).is_ok()
            }
            None => false,
        }
    }

    fn get_ready(&self) {
        // Only Claude Code is a program that has to start first.
        if self.agent.dispatcher().private_mode()
            || !planner::claude_code_first(&self.secrets)
        {
            return;
        }
        if let Some(config) = self.agent.dispatcher().brain_config() {
            let instructions = agent_core::brain::standing_instructions(&config);
            std::thread::spawn(move || crate::providers::claude_code::warm_up(&instructions));
        }
    }

    fn refresh_providers(&self) {
        let router = planner::brain_router(&self.secrets);
        let primary = router
            .connected()
            .into_iter()
            .next()
            .map(|p| p as Arc<dyn agent_core::ProviderPlanner>);
        let dispatcher = self.agent.dispatcher();
        dispatcher.set_planner(primary);
        // Carry the BrainConfig over: the control handle (pause /
        // redirect / event sink) and pause timings survive, while
        // settings are re-read from the persisted config.
        let mut config = dispatcher.brain_config().unwrap_or_default();
        let mut settings =
            agent_core::brain::BrainSettings::from_agent_config(&self.agent.config());
        settings.pause_idle_resume = config.settings.pause_idle_resume;
        settings.pause_max = config.settings.pause_max;
        config.settings = settings;
        // Always install the runtime (even with an empty router) so
        // saved recipes can replay with no brain connected; the
        // dispatcher falls back to the planner on `no_brain`.
        dispatcher.set_brain(Some(BrainRuntime::with_file_recipes(router, config)));
        dispatcher.sync_settings_from_config(&self.agent.config());
    }

    fn brain_pause(&self) -> Result<String, String> {
        let control = self.agent.dispatcher().brain_control();
        if !control.is_running() {
            return Err("No task is running.".into());
        }
        control.pause();
        control.emit(agent_core::brain::BrainEvent::Paused {
            reason: "Paused by you.".into(),
        });
        Ok("Paused. Press Resume when you are ready.".into())
    }
    fn brain_resume(&self) -> Result<String, String> {
        let control = self.agent.dispatcher().brain_control();
        control.resume();
        control.emit(agent_core::brain::BrainEvent::Resumed);
        Ok("Continuing.".into())
    }
    fn brain_redirect(&self, goal: &str) -> bool {
        let control = self.agent.dispatcher().brain_control();
        control.is_running() && control.redirect(goal)
    }
    fn set_desk_notice_sink(&self, sink: Option<Arc<dyn Fn(String) + Send + Sync>>) {
        self.agent.dispatcher().set_notice_sink(sink);
    }
    fn set_brain_event_sink(&self, sink: Option<Arc<dyn Fn(BrainUiEvent) + Send + Sync>>) {
        self.shared.lock().unwrap().brain_event_sink = sink;
    }
    fn asleep(&self) -> bool {
        self.agent.dispatcher().asleep()
    }
    fn set_power(&self, on: bool) {
        self.agent.dispatcher().set_power(on);
    }
    fn set_power_sink(&self, sink: agent_core::dispatcher::PowerSink) {
        self.agent.dispatcher().set_power_sink(Some(sink));
    }
    fn begin_live_session(&self) -> Result<String, String> {
        let dispatcher = self.agent.dispatcher();
        if dispatcher.asleep() {
            // A phone then sends the words as text, and "SayDesk on"
            // still gets through.
            return Err(agent_core::dispatcher::Dispatcher::OFF_MESSAGE.to_string());
        }
        if dispatcher.private_mode() {
            return Err(agent_core::dispatcher::PRIVATE_MODE_MESSAGE.to_string());
        }
        let usage = dispatcher.record_live_session_started();
        dispatcher.persist_usage();
        Ok(format!(
            "Live voice starting (session {} today).",
            usage.live_sessions_today
        ))
    }
    fn live_picture(&self) -> Option<agent_core::platform::Capture> {
        let settings = self.settings();
        // Stays on this PC: it only makes a browser ready for a click.
        #[cfg(windows)]
        if !settings.private_mode {
            agent_core::win_elements::wake();
        }
        if !settings.live_sees_screen || !settings.cloud_screen_consent || settings.private_mode {
            return None;
        }
        let dispatcher = self.agent.dispatcher().clone();
        self.block_on(async move {
            agent_core::brain::DispatcherScreen(&dispatcher)
                .picture(&settings.monitor, 1280, 70)
                .await
        })
        .ok()
        .filter(|picture| !picture.masked)
    }
    fn draw(&self, marks: &serde_json::Value) -> Result<String, String> {
        let marks: Vec<agent_core::marks::Mark> =
            serde_json::from_value(marks.clone()).map_err(|e| format!("These marks are not right: {e}"))?;
        agent_core::marks::check(&marks)?;
        let monitor = self.settings().monitor;
        let dispatcher = self.agent.dispatcher();
        let platform = dispatcher.platform();
        let screen = platform.monitor_rect(&monitor).unwrap_or_else(|| platform.virtual_screen());
        let marks = agent_core::marks::place(&marks, screen);
        let many = marks.len();
        dispatcher.brain_control().emit(agent_core::brain::BrainEvent::Drawing { marks, screen });
        Ok(match many {
            0 => "The drawing is gone.".into(),
            _ => format!("{many} marks are on the user's screen now. You do not see them in the picture."),
        })
    }
    fn cancel_timer(&self, id: Option<u64>) -> Result<String, String> {
        let mut params = serde_json::Map::new();
        if let Some(id) = id {
            params.insert("id".into(), serde_json::json!(id));
        }
        let dispatcher = self.agent.dispatcher().clone();
        let result = self.block_on(async move {
            dispatcher.execute_structured("timer_cancel", params, "gui").await
        });
        if result.ok {
            Ok(result.message)
        } else {
            Err(result.message)
        }
    }
}

fn brain_note_for(brain_line: &str) -> String {
    // Honest strength note per connected brain (same wording family
    // as providers::planner strength notes).
    if brain_line.contains("ChatGPT") {
        "Strongest here. Best for hard, multi-step jobs. Uses your ChatGPT plan.".into()
    } else if brain_line.contains("Claude Code") {
        "Very strong. Uses your Claude plan through Claude Code on this PC.".into()
    } else if brain_line.contains("Claude API") {
        "Strong brain, pay-per-use API key.".into()
    } else if brain_line.contains("OpenAI API") {
        "Strong brain, pay-per-use API key.".into()
    } else if brain_line.contains("Gemini") {
        "Free and fast. Good for everyday commands; hard multi-step jobs may need ChatGPT or Claude.".into()
    } else if brain_line.contains("Local model") {
        "Runs on this PC, free and private. Weaker than cloud brains, and Bangla may be shaky.".into()
    } else if brain_line.contains("Antigravity") {
        "Text only, through the agy program on this PC.".into()
    } else {
        "No AI brain connected. Built-in commands work; connect Gemini or ChatGPT for new and multi-step jobs.".into()
    }
}

// ---------------------------------------------------------------------------
// Desk surface for the brain loop: progress -> GUI loop bar,
// confirm -> GUI banner, question -> clarification box.
// ---------------------------------------------------------------------------

struct DeskChannel {
    shared: Arc<Mutex<Inner>>,
}

/// Clears a pending confirm/question registration when the waiting
/// future finishes or is dropped (phone answered first, Stop, timeout).
struct PendingGuard {
    shared: Arc<Mutex<Inner>>,
    id: u64,
    confirm: bool,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        let mut inner = self.shared.lock().unwrap();
        if self.confirm {
            if inner.pending_confirm.as_ref().map(|(id, _)| *id) == Some(self.id) {
                inner.pending_confirm = None;
                inner.confirm_prompt = None;
            }
        } else if inner.pending_question.as_ref().map(|(id, _)| *id) == Some(self.id) {
            inner.pending_question = None;
            if let Some(progress) = inner.loop_progress.as_mut() {
                progress.question = None;
            }
        }
    }
}

impl PhoneChannel for DeskChannel {
    fn annotation(&self, annotation: &agent_core::brain::Annotation) {
        let mut inner = self.shared.lock().unwrap();
        if let Some(progress) = inner.loop_progress.as_mut() {
            progress.step_text =
                format!("Here it is: {} - marked on your screen.", annotation.label);
        }
    }
    fn progress(&self, message: &str) {
        let mut inner = self.shared.lock().unwrap();
        match inner.loop_progress.as_mut() {
            Some(progress) => {
                progress.step_index += 1;
                progress.step_text = message.to_string();
                if progress.state != "waiting_for_answer" {
                    progress.state = "working".into();
                }
            }
            None => {
                inner.loop_progress = Some(LoopProgress {
                    goal: String::new(),
                    step_text: message.to_string(),
                    step_index: 1,
                    state: "working".into(),
                    question: None,
                });
            }
        }
    }
    fn progress_step(
        &self,
        message: &str,
        step: usize,
        max_steps: usize,
        duration_ms: Option<u64>,
    ) {
        // Real step position (not a message count) plus how
        // long the step took, e.g. "Step 3 of 15 · Opening
        // Chrome · 1.2 s".
        let mut text = format!("Step {step} of {max_steps} · {message}");
        if let Some(ms) = duration_ms {
            text.push_str(&format!(" · {}", fmt_duration_ms(ms)));
        }
        let mut inner = self.shared.lock().unwrap();
        match inner.loop_progress.as_mut() {
            Some(progress) => {
                progress.step_index = step as u32;
                progress.step_text = text;
                if progress.state != "waiting_for_answer" {
                    progress.state = "working".into();
                }
            }
            None => {
                inner.loop_progress = Some(LoopProgress {
                    goal: String::new(),
                    step_text: text,
                    step_index: step as u32,
                    state: "working".into(),
                    question: None,
                });
            }
        }
    }

    fn confirm<'a>(&'a self, message: &'a str, timeout: Duration) -> BoxFuture<'a, AskResult> {
        // Register synchronously so the GUI banner is up before the
        // core races the phone surface against this one.
        let (tx, rx) = oneshot::channel::<bool>();
        let id = {
            let mut inner = self.shared.lock().unwrap();
            inner.counter += 1;
            let id = inner.counter;
            inner.pending_confirm = Some((id, tx));
            inner.confirm_prompt = Some(message.to_string());
            if let Some(progress) = inner.loop_progress.as_mut() {
                progress.state = "waiting_for_answer".into();
                progress.step_text = "Waiting for your Yes / No".into();
            }
            id
        };
        let shared = self.shared.clone();
        Box::pin(async move {
            let _guard = PendingGuard {
                shared,
                id,
                confirm: true,
            };
            match tokio::time::timeout(timeout, rx).await {
                Ok(Ok(true)) => AskResult::Approved,
                Ok(Ok(false)) => AskResult::Denied,
                Ok(Err(_)) => AskResult::Denied,
                Err(_) => AskResult::Timeout,
            }
        })
    }

    fn ask_question<'a>(
        &'a self,
        question: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, Option<String>> {
        let (tx, rx) = oneshot::channel::<String>();
        let id = {
            let mut inner = self.shared.lock().unwrap();
            inner.counter += 1;
            let id = inner.counter;
            inner.pending_question = Some((id, tx));
            if let Some(progress) = inner.loop_progress.as_mut() {
                progress.state = "waiting_for_answer".into();
                progress.question = Some(question.to_string());
                progress.step_text = "Waiting for your answer".into();
            }
            id
        };
        let shared = self.shared.clone();
        Box::pin(async move {
            let _guard = PendingGuard {
                shared,
                id,
                confirm: false,
            };
            match tokio::time::timeout(timeout, rx).await {
                Ok(Ok(answer)) if !answer.trim().is_empty() => Some(answer),
                _ => None,
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Phone voice: core LiveVoiceHandler -> PhoneVoiceBridge -> VoiceSink.
// ---------------------------------------------------------------------------

/// Adapter wrapper tagging phone-voice origin, so housekeeping asks
/// the phone (core gate) instead of the GUI banner, and spoken goals
/// are tagged Phone.
struct PhoneTaggedAdapter(Arc<RealCoreAdapter>);

impl CoreAdapter for PhoneTaggedAdapter {
    fn status(&self) -> StatusSnapshot {
        self.0.status()
    }
    fn activity(&self) -> Vec<ActivityItem> {
        self.0.activity()
    }
    fn history(&self) -> Vec<ActivityItem> {
        self.0.history()
    }
    fn permissions(&self) -> Vec<PermissionItem> {
        self.0.permissions()
    }
    fn checklist(&self) -> Vec<ChecklistItem> {
        self.0.checklist()
    }
    fn settings(&self) -> SettingsSnapshot {
        self.0.settings()
    }
    fn start(&self) -> Result<String, String> {
        self.0.start()
    }
    fn stop(&self) -> Result<String, String> {
        self.0.stop()
    }
    fn stop_current_task(&self) -> Result<String, String> {
        self.0.stop_current_task()
    }
    fn pairing_payload(&self) -> String {
        self.0.pairing_payload()
    }
    fn regenerate_pairing_code(&self) -> Result<String, String> {
        self.0.regenerate_pairing_code()
    }
    fn phones(&self) -> Vec<agent_core::phones::Phone> {
        self.0.phones()
    }
    fn remove_phone(&self, id: &str) -> Result<String, String> {
        self.0.remove_phone(id)
    }
    fn set_relay_url(&self, url: &str) -> Result<String, String> {
        self.0.set_relay_url(url)
    }
    fn set_permission(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.0.set_permission(id, enabled)
    }
    fn set_setting(&self, key: &str, value: bool) -> Result<(), String> {
        self.0.set_setting(key, value)
    }
    fn set_setting_text(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.set_setting_text(key, value)
    }
    fn open_checklist_item(&self, id: &str) -> Result<String, String> {
        self.0.open_checklist_item(id)
    }
    fn dispatch_command(&self, mut req: CommandRequest) -> CommandOutcome {
        req.source = "phone-voice".into();
        self.0.dispatch_command(req)
    }
    fn confirm_command(&self, id: &str, approved: bool) -> CommandOutcome {
        self.0.confirm_command(id, approved)
    }
    fn execute_goal_from(&self, text: &str, _source: GoalSourceKind) -> Result<String, String> {
        self.0.execute_goal_from(text, GoalSourceKind::Phone)
    }
    fn answer_clarification(&self, answer: &str) -> Result<String, String> {
        self.0.answer_clarification(answer)
    }
    fn answer_confirmation(&self, approved: bool) -> bool {
        self.0.answer_confirmation(approved)
    }
    fn refresh_providers(&self) {
        self.0.refresh_providers()
    }
    fn get_ready(&self) {
        self.0.get_ready()
    }
    fn brain_pause(&self) -> Result<String, String> {
        self.0.brain_pause()
    }
    fn brain_resume(&self) -> Result<String, String> {
        self.0.brain_resume()
    }
    fn brain_redirect(&self, goal: &str) -> bool {
        self.0.brain_redirect(goal)
    }
    fn set_desk_notice_sink(&self, sink: Option<Arc<dyn Fn(String) + Send + Sync>>) {
        self.0.set_desk_notice_sink(sink)
    }
    fn set_brain_event_sink(&self, sink: Option<Arc<dyn Fn(BrainUiEvent) + Send + Sync>>) {
        self.0.set_brain_event_sink(sink)
    }
    fn begin_live_session(&self) -> Result<String, String> {
        self.0.begin_live_session()
    }
    fn live_picture(&self) -> Option<agent_core::platform::Capture> {
        self.0.live_picture()
    }
    fn draw(&self, marks: &serde_json::Value) -> Result<String, String> {
        self.0.draw(marks)
    }
    fn offers(&self) -> Vec<String> {
        self.0.offers()
    }
    fn remember_command(&self, said: &str) {
        self.0.remember_command(said)
    }
    fn cancel_timer(&self, id: Option<u64>) -> Result<String, String> {
        self.0.cancel_timer(id)
    }
}

/// `VoiceDownlink` over the core session socket. The bridge emits
/// voice_* JSON + RPA1 reply frames; the core `VoiceSink` sends the
/// same contract over the direct/relay socket (relay forwards binary
/// verbatim). Live-screen fps capping is owned by the core server,
/// which caps at 2 fps while a voice session is open.
struct SinkDownlink {
    sink: VoiceSink,
}

impl VoiceDownlink for SinkDownlink {
    fn send_text(&self, json: String) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) else {
            return;
        };
        match v["type"].as_str() {
            Some("voice_ready") => self.sink.ready(),
            Some("voice_error") => {
                self.sink.error(v["message"].as_str().unwrap_or("Voice could not start."))
            }
            Some("voice_state") => self.sink.state(
                v["state"].as_str().unwrap_or("listening"),
                v["message"].as_str(),
            ),
            Some("voice_transcript") => self.sink.transcript(
                v["role"].as_str().unwrap_or("assistant"),
                v["text"].as_str().unwrap_or(""),
                v["final"].as_bool().unwrap_or(true),
            ),
            Some("voice_flush") => self.sink.flush(),
            _ => {}
        }
    }

    fn send_binary(&self, frame: Vec<u8>) {
        // Bridge reply frame: RPA1 kind=2, flags bit0 = end of turn.
        if let Some(decoded) = phone_voice::decode_frame(&frame) {
            if decoded.kind == phone_voice::KIND_REPLY {
                let mut pcm = Vec::with_capacity(decoded.pcm16.len() * 2);
                for sample in &decoded.pcm16 {
                    pcm.extend_from_slice(&sample.to_le_bytes());
                }
                self.sink
                    .send_reply_pcm(&pcm, decoded.flags & 1 != 0);
            }
        }
    }

    fn set_voice_active(&self, _active: bool) {
        // Core server owns the 2 fps cap (voice session open/close).
        // Known limit: if the Gemini session ends by itself, the cap
        // stays until the phone sends voice_stop or disconnects.
    }
}

struct PhoneVoiceHandler {
    adapter: Arc<dyn CoreAdapter>,
    secrets: Arc<dyn SecretStore>,
    bridges: Mutex<HashMap<u32, Arc<PhoneVoiceBridge>>>,
}

impl LiveVoiceHandler for PhoneVoiceHandler {
    fn start<'a>(
        &'a self,
        start: VoiceStart,
        sink: VoiceSink,
    ) -> BoxFuture<'a, Result<(), agent_core::ProviderError>> {
        let bridge = PhoneVoiceBridge::new(
            self.adapter.clone(),
            self.secrets.clone(),
            Arc::new(SinkDownlink { sink }),
        );
        if let Some(old) = self
            .bridges
            .lock()
            .unwrap()
            .insert(start.session_id, bridge.clone())
        {
            old.on_disconnect();
        }
        // The bridge validates format/key and sends voice_error
        // itself; Ok here avoids a duplicate core error frame.
        let msg = serde_json::json!({
            "type": "voice_start",
            "sessionId": start.session_id,
            "format": start.format,
            "sampleRate": start.sample_rate,
            "channels": start.channels,
            "chunkMs": start.chunk_ms,
            "quiet": start.quiet,
        });
        bridge.handle_text(&msg.to_string());
        Box::pin(async { Ok(()) })
    }

    fn audio<'a>(
        &'a self,
        session_id: u32,
        sequence: u32,
        end_of_turn: bool,
        pcm: Vec<u8>,
    ) -> BoxFuture<'a, ()> {
        let bridge = self.bridges.lock().unwrap().get(&session_id).cloned();
        if let Some(bridge) = bridge {
            let samples: Vec<i16> = pcm
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
            let frame = phone_voice::encode_frame(
                phone_voice::KIND_MIC,
                if end_of_turn { 1 } else { 0 },
                sequence,
                session_id,
                &samples,
            );
            bridge.handle_binary(&frame);
        }
        Box::pin(async {})
    }

    fn interrupt<'a>(&'a self, session_id: u32) -> BoxFuture<'a, ()> {
        let bridge = self.bridges.lock().unwrap().get(&session_id).cloned();
        if let Some(bridge) = bridge {
            // Core already sent one voice_flush; the bridge sends
            // another with the listening state. Dropping the phone
            // queue twice is harmless.
            bridge.handle_text(
                &serde_json::json!({"type": "voice_interrupt", "sessionId": session_id})
                    .to_string(),
            );
        }
        Box::pin(async {})
    }

    fn stop<'a>(&'a self, session_id: u32) -> BoxFuture<'a, ()> {
        let bridge = self.bridges.lock().unwrap().remove(&session_id);
        if let Some(bridge) = bridge {
            bridge.handle_text(
                &serde_json::json!({"type": "voice_stop", "sessionId": session_id}).to_string(),
            );
        }
        Box::pin(async {})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::secret_store::MemoryStore;

    #[test]
    fn a_line_of_the_log_reads_like_a_sentence() {
        let row = activity_row(&serde_json::json!({
            "time": "2026-12-29T14:05:09.120+06:00", "source": "websocket", "command": "volume",
            "text": "[24 chars]", "ok": true, "message": "Volume set to 40%.", "durationMs": 42,
        }));
        assert_eq!((row.time.as_str(), row.title.as_str(), row.detail.as_str()),
            ("14:05", "Volume set to 40%.", "From your phone"));
        let row = activity_row(&serde_json::json!({ "source": "desk-cli", "ok": false, "durationMs": 2400 }));
        assert_eq!((row.title.as_str(), row.detail.as_str(), row.state.as_str()),
            ("That did not work.", "On this PC  \u{b7}  2.4 s", "failed"));
    }

    /// Every tool Gemini is given, with every value it may send, must
    /// get past the safety check. A value added on the way ("join")
    /// once made all writing by voice fail.
    #[test]
    fn every_voice_tool_passes_the_safety_check() {
        let tools = crate::live::tools::function_declarations();
        let mut checked = 0;
        for tool in tools.as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            if matches!(name, "stop" | "saydesk_off" | "do_task" | "redirect_task" | "draw") {
                continue;
            }
            let none = serde_json::Map::new();
            let wanted = tool["parameters"]["properties"].as_object().unwrap_or(&none);
            let most = wanted
                .values()
                .filter_map(|p| p["enum"].as_array().map(Vec::len))
                .max()
                .unwrap_or(1);
            for pick in 0..most {
                let args: serde_json::Map<String, serde_json::Value> = wanted
                    .iter()
                    .map(|(key, p)| {
                        let value = match (p["type"].as_str().unwrap(), key.as_str()) {
                            ("INTEGER", _) => serde_json::json!(500),
                            ("BOOLEAN", _) => serde_json::json!(true),
                            _ if p["enum"].is_array() => {
                                let list = p["enum"].as_array().unwrap();
                                list[pick % list.len()].clone()
                            }
                            ("ARRAY", _) => serde_json::json!(["File", "Save as"]),
                            (_, "svg") => serde_json::json!("<path d='M10 10 L900 900' stroke='red'/>"),
                            (_, "url") => serde_json::json!("https://www.youtube.com/"),
                            (_, "key") => serde_json::json!("ctrl+shift+s"),
                            (_, "path") => serde_json::json!("Downloads"),
                            (_, "action") => serde_json::json!("50"),
                            _ => serde_json::json!("Paint"),
                        };
                        (key.clone(), value)
                    })
                    .collect();
                let (command, args) =
                    crate::live::tools::as_command(name, serde_json::Value::Object(args));
                let command = normalize_command(&command).to_string();
                assert!(catalog::entry(&command).is_some(), "{name}: no command {command}");
                let step = PlanStep { params: normalize_args(&command, &args), command };
                let shown = format!("{name} -> {} {:?}", step.command, step.params);
                assert_eq!(validate_plan(std::slice::from_ref(&step)), Ok(()), "{shown}");
                checked += 1;
            }
        }
        assert!(checked > 50, "only {checked} checked");
    }

    /// The two tools that no plan may hold still work by voice.
    #[test]
    fn saydesk_switches_itself_off_by_voice() {
        let (adapter, dir) = test_adapter("voice-off");
        let asked = |name: &str| adapter.dispatch_command(CommandRequest {
            name: name.into(), args: serde_json::json!({}), source: "live-voice".into(),
        });
        assert!(matches!(asked("stop"), CommandOutcome::Done { .. }));
        assert!(!adapter.asleep());
        assert!(matches!(asked("saydesk_off"), CommandOutcome::Done { .. }));
        assert!(adapter.asleep());
        assert!(matches!(asked("volume"), CommandOutcome::Failed { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_adapter(tag: &str) -> (Arc<RealCoreAdapter>, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "rpca-adapter-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let adapter = RealCoreAdapter::with_paths(
            dir.join("config.json"),
            dir.join("history.json"),
            dir.join("logs"),
            Arc::new(MemoryStore::default()),
        );
        (adapter, dir)
    }

    #[test]
    fn live_voice_sees_the_screen_only_when_allowed() {
        let (adapter, dir) = test_adapter("live-picture");
        assert!(adapter.live_picture().is_none(), "never before the user said yes");
        adapter.set_setting("cloud_screen_consent", true).unwrap();
        #[cfg(windows)]
        if let Some(picture) = adapter.live_picture() {
            assert!(!picture.masked && picture.width <= 1280 && !picture.bytes.is_empty());
        }
        for (key, value) in [("private_mode", true), ("live_sees_screen", false)] {
            adapter.set_setting(key, value).unwrap();
            assert!(adapter.live_picture().is_none(), "{key}");
            adapter.set_setting(key, !value).unwrap();
        }
        adapter.set_permission("screen_view", false).unwrap();
        assert!(adapter.live_picture().is_none(), "See the screen is off");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn status_pairing_and_settings_come_from_core_config() {
        let (adapter, dir) = test_adapter("status");
        let status = adapter.status();
        assert!(!status.running);
        assert_eq!(status.pairing_code.chars().count(), 20);
        let payload: serde_json::Value =
            serde_json::from_str(&adapter.pairing_payload()).unwrap();
        assert_eq!(payload["app"], "remote-pc-agent");
        assert_eq!(payload["code"], status.pairing_code);
        assert_eq!(payload["port"], 8765);
        assert!(payload.get("relayUrl").is_none());

        adapter
            .set_relay_url("https://relay.example.workers.dev")
            .unwrap();
        let payload: serde_json::Value =
            serde_json::from_str(&adapter.pairing_payload()).unwrap();
        assert_eq!(payload["mode"], "relay");
        assert_eq!(payload["relayUrl"], "https://relay.example.workers.dev");
        assert_eq!(adapter.checklist().len(), 3);
        assert!(adapter.set_relay_url("not a url").is_err());

        adapter.set_setting("hide_private_screen", false).unwrap();
        assert!(!adapter.settings().hide_private_screen);
        adapter.set_setting_text("hotkey", "Ctrl+Alt+Space").unwrap();
        assert_eq!(adapter.settings().hotkey, "Ctrl+Alt+Space");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dispatch_runs_core_and_gates_housekeeping() {
        let (adapter, dir) = test_adapter("dispatch");
        // Built-in command through the real dispatcher (pure-Rust on
        // Linux): disk_space is implemented by the stub platform.
        let outcome = adapter.dispatch_command(CommandRequest {
            name: "disk_space".into(),
            args: serde_json::json!({}),
            source: "gui".into(),
        });
        assert!(matches!(outcome, CommandOutcome::Done { .. }), "{outcome:?}");

        // Unknown command: plain-English connect-AI message.
        let outcome = adapter.dispatch_command(CommandRequest {
            name: "make_coffee".into(),
            args: serde_json::json!({}),
            source: "voice".into(),
        });
        match outcome {
            CommandOutcome::Failed { message } => {
                assert!(message.contains("Connect Gemini or ChatGPT"), "{message}")
            }
            other => panic!("expected Failed, got {other:?}"),
        }

        // Housekeeping from the desk asks first; No runs nothing.
        let outcome = adapter.dispatch_command(CommandRequest {
            name: "empty_recycle_bin".into(),
            args: serde_json::json!({}),
            source: "voice".into(),
        });
        let id = match outcome {
            CommandOutcome::NeedsConfirmation { id, prompt } => {
                assert!(prompt.contains("Recycle Bin"), "{prompt}");
                id
            }
            other => panic!("expected NeedsConfirmation, got {other:?}"),
        };
        let outcome = adapter.confirm_command(&id, false);
        assert_eq!(outcome.message(), "OK, I did not do it.");

        // Permission off blocks dispatch before the gate.
        adapter.set_permission("empty_recycle_bin", false).unwrap();
        let outcome = adapter.dispatch_command(CommandRequest {
            name: "empty_recycle_bin".into(),
            args: serde_json::json!({}),
            source: "voice".into(),
        });
        assert!(matches!(outcome, CommandOutcome::Failed { .. }), "{outcome:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_stop_and_history_from_action_log() {
        let (adapter, dir) = test_adapter("server");
        // Port 0 in config would be repaired to 8765; use a high port
        // via config edit before start to avoid clashing on the VM.
        adapter
            .agent
            .update_config(|cfg| cfg.port = 18765)
            .unwrap();
        let msg = adapter.start().unwrap();
        assert!(msg.contains("Started"), "{msg}");
        assert!(adapter.status().running);
        // A dispatched command lands in the core action log; history
        // reads the same file the dispatcher writes (default dir).
        let _ = adapter.dispatch_command(CommandRequest {
            name: "ping".into(),
            args: serde_json::json!({}),
            source: "gui".into(),
        });
        adapter.stop().unwrap();
        assert!(!adapter.status().running);

        // History parsing against an explicit log dir.
        let log = ActionLog::new(dir.join("logs"));
        let mut params = serde_json::Map::new();
        params.insert("name".into(), serde_json::json!("chrome"));
        log.log("1", "desk-type", Some("open_app"), None, &params, true, "Opened", 12);
        let history = adapter.history();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].title, "Opened");
        assert_eq!(history[0].state, "done");
        assert_eq!(history[0].detail, "On this PC");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn desk_channel_confirm_and_question_resolve_from_gui() {
        let (adapter, dir) = test_adapter("desk");
        let channel = DeskChannel {
            shared: adapter.shared.clone(),
        };
        // Confirm: banner prompt appears, GUI Yes resolves Approved.
        let confirm = channel.confirm("Empty the Recycle Bin?", Duration::from_secs(5));
        assert_eq!(
            adapter.status().confirm_prompt.as_deref(),
            Some("Empty the Recycle Bin?")
        );
        assert!(adapter.answer_confirmation(true));
        let result = adapter.block_on(confirm);
        assert_eq!(result, AskResult::Approved);
        assert!(adapter.status().confirm_prompt.is_none());

        // Question: clarification box text resolves ask_question.
        adapter.shared.lock().unwrap().loop_progress = Some(LoopProgress {
            goal: "open the report".into(),
            step_text: "Working".into(),
            step_index: 1,
            state: "working".into(),
            question: None,
        });
        let question = channel.ask_question("Which report?", Duration::from_secs(5));
        let progress = adapter.status().loop_progress.unwrap();
        assert_eq!(progress.question.as_deref(), Some("Which report?"));
        assert_eq!(progress.state, "waiting_for_answer");
        adapter.answer_clarification("the March one").unwrap();
        let answer = adapter.block_on(question);
        assert_eq!(answer.as_deref(), Some("the March one"));

        // Progress feeds the loop bar.
        channel.progress("Opening Downloads");
        let progress = adapter.status().loop_progress.unwrap();
        assert_eq!(progress.step_text, "Opening Downloads");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phone_voice_gated_command_asks_phone_via_core_gate() {
        let (adapter, dir) = test_adapter("phone-gate");
        // No phone session connected: the core gate denies instead of
        // returning a GUI NeedsConfirmation.
        let outcome = adapter.dispatch_command(CommandRequest {
            name: "restart_pc".into(),
            args: serde_json::json!({}),
            source: "phone-voice".into(),
        });
        assert!(
            matches!(outcome, CommandOutcome::Failed { .. }),
            "{outcome:?}"
        );
        assert!(adapter.status().confirm_prompt.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phone_voice_handler_sends_voice_error_over_core_sink() {
        let (adapter, dir) = test_adapter("phone-voice");
        // No Gemini key in the memory store: bridge must answer with
        // voice_error over the core VoiceSink (session socket).
        let handler = PhoneVoiceHandler {
            adapter: Arc::new(PhoneTaggedAdapter(adapter.clone())),
            secrets: Arc::new(MemoryStore::default()),
            bridges: Mutex::new(HashMap::new()),
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel::<agent_core::protocol::Frame>(16);
        let sink = VoiceSink::new(tx, 42);
        let start = VoiceStart {
            session_id: 42,
            format: "pcm_s16le".into(),
            sample_rate: 16_000,
            channels: 1,
            chunk_ms: 40,
            quiet: false,
        };
        adapter.block_on(handler.start(start, sink)).unwrap();
        let frame = rx.try_recv().expect("voice_error frame");
        match frame {
            agent_core::protocol::Frame::Text(text) => {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap();
                assert_eq!(v["type"], "voice_error");
                assert_eq!(v["sessionId"], 42);
                assert!(v["message"].as_str().unwrap().contains("Gemini key"));
            }
            other => panic!("expected text frame, got {other:?}"),
        }
        // Reply downlink: RPA1 reply frame -> binary frame on socket.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<agent_core::protocol::Frame>(16);
        let downlink = SinkDownlink {
            sink: VoiceSink::new(tx, 7),
        };
        downlink.send_text(
            serde_json::json!({"type":"voice_ready","sessionId":7}).to_string(),
        );
        downlink.send_binary(phone_voice::encode_frame(
            phone_voice::KIND_REPLY,
            1,
            0,
            7,
            &vec![100i16; phone_voice::REPLY_SAMPLES_40MS],
        ));
        match rx.try_recv().unwrap() {
            agent_core::protocol::Frame::Text(text) => {
                assert!(text.contains("voice_ready"), "{text}")
            }
            other => panic!("expected voice_ready, got {other:?}"),
        }
        match rx.try_recv().unwrap() {
            agent_core::protocol::Frame::Binary(bytes) => {
                assert_eq!(&bytes[0..4], b"RPA1");
                assert_eq!(bytes[4], 2, "kind=reply");
                assert_eq!(bytes.len(), 16 + 1920);
            }
            other => panic!("expected binary reply, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn brain_loop_progress_and_question_reach_gui_state() {
        use agent_core::brain::{
            BrainAction, BrainConfig, BrainIdentity, BrainRouter, ScriptedPlanner,
            StepDecision,
        };
        let (adapter, dir) = test_adapter("brain-loop");
        let planner = Arc::new(ScriptedPlanner::new(
            "Scripted",
            BrainIdentity::gemini_free(),
            vec![
                Ok(StepDecision::new(BrainAction::Ask {
                    question: "Which report?".into(),
                })),
                Ok(StepDecision::new(BrainAction::Catalog {
                    command: "disk_space".into(),
                    params: serde_json::Map::new(),
                })),
                Ok(StepDecision::new(BrainAction::Done {
                    message: "Checked the disk.".into(),
                })),
            ],
        ));
        adapter.agent.dispatcher().set_brain(Some(BrainRuntime::new(
            BrainRouter::new(vec![planner]),
            Arc::new(agent_core::brain::InMemoryRecipeStore::default()),
            BrainConfig {
                step_delay: Duration::from_millis(1),
                // The person at this PC may be typing right now.
                settings: agent_core::brain::BrainSettings {
                    pause_on_user_input: false,
                    ..Default::default()
                },
                ..BrainConfig::default()
            },
        )));
        // Answer the clarification from another thread, like the GUI.
        let answering = adapter.clone();
        let thread = std::thread::spawn(move || {
            // Long: all tests run at once on a busy PC.
            for _ in 0..3000 {
                let waiting = answering
                    .status()
                    .loop_progress
                    .and_then(|p| p.question)
                    .is_some();
                if waiting {
                    answering.answer_clarification("the March one").unwrap();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("clarification question never reached GUI state");
        });
        // Direct dispatcher call: execute_goal_from would refresh
        // providers from secrets and replace the scripted brain.
        adapter.shared.lock().unwrap().loop_progress = Some(LoopProgress {
            goal: "check the disk".into(),
            step_text: "Working on it".into(),
            step_index: 0,
            state: "working".into(),
            question: None,
        });
        let dispatcher = adapter.agent.dispatcher().clone();
        // Scripted cloud brain: consent already given, so the
        // one-time screen-share ask does not block the loop.
        dispatcher.grant_cloud_screen_consent();
        let desk = adapter.desk_channel();
        let result = adapter.block_on(async move {
            dispatcher
                .execute_brain_goal_from("check the disk", GoalSource::DeskType, Some(desk))
                .await
        });
        thread.join().unwrap();
        assert!(result.ok, "{result:?}");
        let progress = adapter.status().loop_progress.unwrap();
        assert!(
            progress.step_text.contains("Checked the disk"),
            "{progress:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn goal_without_brain_falls_back_and_reports_honestly() {
        let (adapter, dir) = test_adapter("goal");
        // No provider connected: unknown goal gets the plain-English
        // not-understood / connect-AI message, loop bar shows failed.
        let err = adapter
            .execute_goal_from("please water the plants", GoalSourceKind::DeskType)
            .unwrap_err();
        assert!(
            err.contains("Connect ChatGPT, Claude or Gemini")
                || err.contains("Connect Gemini or ChatGPT")
                || err.contains("not in the built-in list"),
            "{err}"
        );
        let progress = adapter.status().loop_progress.unwrap();
        assert_eq!(progress.state, "failed");
        assert_eq!(progress.goal, "please water the plants");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
