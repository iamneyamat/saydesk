//! Thin adapter between the GUI / providers / live voice and the core
//! crate (`crates/agent-core`).
//!
//! The GUI depends only on [`CoreAdapter`]. The default implementation
//! is the real core (`crate::core_adapter::RealCoreAdapter`, feature
//! `core`, on by default); `MockAdapter` is the standalone demo behind
//! the `--mock` flag only (see `core_adapter.rs` for what each call does).

use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
pub struct StatusSnapshot {
    pub running: bool,
    pub phone_paired: bool,
    pub phone_connected: bool,
    pub relay_connected: bool,
    /// Why the relay is down, in plain words (empty = no problem).
    pub relay_problem: String,
    pub relay_url: String,
    pub pc_name: String,
    pub local_address: String,
    pub pairing_code: String,
    pub current_task: Option<String>,
    /// Brain line from the same routing the core uses; empty = the GUI
    /// falls back to its own provider pick (mock mode).
    pub brain_line: String,
    pub brain_note: String,
    /// Core PC lock state: "awake" | "locked" | "sleeping" | "" (unknown).
    pub pc_state: String,
    /// Yes/No prompt waiting for the user (brain loop confirmation),
    /// shown in the GUI confirm banner.
    pub confirm_prompt: Option<String>,
    /// Agent-loop progress (goal -> vision -> one action -> verify).
    pub loop_progress: Option<LoopProgress>,
    /// Commands / live sessions counted today.
    pub usage_commands: u64,
    pub usage_live_sessions: u64,
    /// Running timers/reminders, soonest first.
    pub timers: Vec<TimerItem>,
    /// Brain task running / paused right now.
    pub brain_running: bool,
    pub brain_paused: bool,
    pub paused_reason: String,
    /// Virtual screen rect (left, top, width, height) for the overlay.
    pub screen_rect: (i64, i64, i64, i64),
}

#[derive(Clone, Debug, Default)]
pub struct TimerItem {
    pub id: u64,
    pub label: String,
    pub remaining_seconds: u64,
}

#[derive(Clone, Debug, Default)]
pub struct AnnotationItem {
    pub x: f64,
    pub y: f64,
    pub px: Option<i64>,
    pub py: Option<i64>,
    pub label: String,
    /// About to click here, not only pointing.
    pub acting: bool,
}

/// Live brain events for the desk overlay / floating bar.
#[derive(Clone, Debug)]
pub enum BrainUiEvent {
    Annotation(AnnotationItem),
    Drawing { marks: Vec<agent_core::marks::Placed>, screen: (i64, i64, i64, i64) },
    Started,
    Finished,
    Paused { reason: String },
    Resumed,
    Redirected { goal: String },
}

#[derive(Clone, Debug)]
pub struct MonitorItem {
    /// "all" | "primary" | display index as text.
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct LoopProgress {
    pub goal: String,
    /// Plain-English current step, e.g. "Step 3: opening Downloads".
    pub step_text: String,
    pub step_index: u32,
    /// "working" | "waiting_for_answer" | "done" | "failed"
    pub state: String,
    /// Clarification question waiting for the user's answer, if any.
    pub question: Option<String>,
}

/// One job of the AI, looked back at.
#[derive(Clone, Debug, Default)]
pub struct JobRecord {
    pub id: String,
    pub goal: String,
    /// "2026-12-29 14:05"
    pub started: String,
    pub seconds: u64,
    pub ok: bool,
    pub message: String,
    pub steps: Vec<StepRecord>,
    pub last_picture: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct StepRecord {
    pub what: String,
    pub note: String,
    pub ok: bool,
    pub picture: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug)]
pub struct ActivityItem {
    pub time: String,
    pub title: String,
    pub detail: String,
    /// "done" | "running" | "failed" | "waiting"
    pub state: String,
}

#[derive(Clone, Debug)]
pub struct PermissionItem {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub enabled: bool,
    /// True when every use must ask the user first (Yes / No).
    pub asks_first: bool,
}

#[derive(Clone, Debug)]
pub struct ChecklistItem {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub done: bool,
}

/// The voice that speaks until the user picks another.
pub const DEFAULT_VOICE: &str = "Kore";

#[derive(Clone, Debug)]
pub struct SettingsSnapshot {
    pub start_with_windows: bool,
    pub hide_private_screen: bool,
    pub wake_enabled: bool,
    pub wake_sleep_again: bool,
    pub close_to_tray: bool,
    /// Desk mode: speak live-voice replies out loud on the PC.
    pub speak_replies: bool,
    /// Which voice speaks them.
    pub live_voice: String,
    /// Live voice gets pictures of the screen while it is on.
    pub live_sees_screen: bool,
    /// Desk mode push-to-talk hotkey, e.g. "Ctrl+Shift+Space".
    pub hotkey: String,
    /// Private mode: cloud AI blocked, built-in commands still work.
    pub private_mode: bool,
    /// "ask-risky-only" | "ask-every-action" | "ask-never-except-destructive"
    pub autonomy_level: String,
    pub custom_instructions: String,
    /// "careful" | "normal" | "fast"
    pub work_speed: String,
    /// "all" | "primary" | display index as text.
    pub monitor: String,
    pub monitors: Vec<MonitorItem>,
    /// Speak task results aloud on the PC.
    pub voice_reply: bool,
    pub pause_on_user_input: bool,
    /// Show-me mode: mark targets instead of clicking.
    pub annotate_only: bool,
    /// Dry run: plan and show steps, execute nothing.
    pub dry_run: bool,
    /// One-time consent to share screen/voice with a cloud AI.
    pub cloud_screen_consent: bool,
    /// Apps/windows never captured, one per line (Settings).
    pub exclude_capture_apps: String,
    /// Copied text goes to the phone and back.
    pub clipboard_sync: bool,
    /// Keep the pictures of each job for History.
    pub keep_timeline: bool,
}

impl Default for SettingsSnapshot {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            hide_private_screen: true,
            wake_enabled: false,
            wake_sleep_again: true,
            close_to_tray: true,
            speak_replies: true,
            live_voice: DEFAULT_VOICE.into(),
            live_sees_screen: true,
            hotkey: "Ctrl+Shift+Space".into(),
            private_mode: false,
            autonomy_level: "ask-risky-only".into(),
            custom_instructions: String::new(),
            work_speed: "normal".into(),
            monitor: "all".into(),
            monitors: vec![
                MonitorItem { value: "all".into(), label: "All screens".into() },
                MonitorItem { value: "primary".into(), label: "Main screen".into() },
            ],
            voice_reply: false,
            pause_on_user_input: true,
            annotate_only: false,
            dry_run: false,
            cloud_screen_consent: false,
            exclude_capture_apps: String::new(),
            clipboard_sync: false,
            keep_timeline: true,
        }
    }
}

/// One command request coming from live voice, a provider plan, or the GUI.
#[derive(Clone, Debug)]
pub struct CommandRequest {
    pub name: String,
    pub args: serde_json::Value,
    /// "voice" | "phone" | "gui" | "provider"
    pub source: String,
}

#[derive(Clone, Debug)]
pub enum CommandOutcome {
    Done { message: String },
    /// The command is allowed but must be confirmed by the user first.
    /// The GUI shows `prompt` with Yes / No; the answer goes back through
    /// [`CoreAdapter::confirm_command`].
    NeedsConfirmation { id: String, prompt: String },
    Failed { message: String },
}

impl CommandOutcome {
    pub fn message(&self) -> &str {
        match self {
            CommandOutcome::Done { message }
            | CommandOutcome::Failed { message } => message,
            CommandOutcome::NeedsConfirmation { prompt, .. } => prompt,
        }
    }
}

/// Where a free-text goal came from. Desk type / desk voice / phone
/// all run the same core brain pipeline; only progress, confirmation
/// and clarification routing differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalSourceKind {
    DeskType,
    DeskVoice,
    Phone,
}

/// Audio frame arriving from the phone (relay). 16-bit PCM, mono.
/// The live-voice session accepts these through
/// `live::LiveSessionHandle::push_phone_audio`.
#[derive(Clone, Debug)]
pub struct PhoneAudioFrame {
    pub pcm16: Vec<i16>,
    pub sample_rate: u32,
}

/// Commands that always ask the user first, in the GUI and in live voice.
/// Housekeeping commands (added in core) are confirmation-gated.
/// Map voice/GUI alias names to the core catalog name.
pub fn normalize_command(name: &str) -> &str {
    match name {
        "clean_temp_files" => "empty_temp_files",
        "lock_pc" => "lock",
        "sleep_pc" => "sleep",
        other => other,
    }
}

pub fn confirmation_prompt(command: &str) -> Option<&'static str> {
    Some(match command {
        "empty_recycle_bin" => {
            "Empty the Recycle Bin? Files in it will be deleted for good."
        }
        "restart_pc" => "Restart this PC now? Open work may be lost.",
        "shutdown_pc" => "Shut down this PC now? Open work may be lost.",
        "empty_temp_files" | "clean_temp_files" => {
            "Delete temporary files? This frees space. Apps may need to sign in again."
        }
        "lock" | "lock_pc" => "Lock this PC now?",
        "sleep" | "sleep_pc" => "Put this PC to sleep now?",
        _ => return None,
    })
}

/// The few things the notch shows, read several times a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotchFacts {
    /// A yes/no question about a risky action.
    pub confirm: Option<String>,
    /// An open question about the job.
    pub question: Option<String>,
    /// Something is being done, by the AI or a built-in command.
    pub running: bool,
    /// The AI is looking or deciding, not acting.
    pub thinking: bool,
    /// The current step in plain words.
    pub step: String,
    pub paused: bool,
    pub paused_reason: String,
}

impl NotchFacts {
    pub fn of(
        confirm: Option<String>,
        progress: Option<&LoopProgress>,
        brain_running: bool,
        paused: bool,
        paused_reason: String,
    ) -> Self {
        let active = progress.filter(|p| p.state == "working" || p.state == "waiting_for_answer");
        let step = active.map(|p| p.step_text.clone()).unwrap_or_default();
        Self {
            confirm,
            question: active.and_then(|p| p.question.clone()).filter(|q| !q.is_empty()),
            running: brain_running || active.is_some(),
            thinking: brain_running
                && (step.contains("Looking at the screen")
                    || active.is_none_or(|p| p.step_index == 0)),
            step,
            paused,
            paused_reason,
        }
    }
}

pub trait CoreAdapter: Send + Sync {
    fn status(&self) -> StatusSnapshot;
    fn notch_facts(&self) -> NotchFacts {
        let s = self.status();
        NotchFacts::of(
            s.confirm_prompt,
            s.loop_progress.as_ref(),
            s.brain_running,
            s.brain_paused,
            s.paused_reason,
        )
    }
    fn activity(&self) -> Vec<ActivityItem>;
    fn history(&self) -> Vec<ActivityItem>;
    /// What the AI did, newest first, with pictures.
    fn jobs(&self) -> Vec<JobRecord> {
        Vec::new()
    }
    fn forget_jobs(&self) {}
    /// What the user may want after the last job.
    fn offers(&self) -> Vec<String> {
        Vec::new()
    }
    /// A voice tool did something; keep it in the user's memory.
    fn remember_command(&self, _said: &str) {}
    /// Take back the last file action; the answer in words.
    fn undo_last_file(&self) -> String {
        "There is no file change to undo.".into()
    }
    fn permissions(&self) -> Vec<PermissionItem>;
    fn checklist(&self) -> Vec<ChecklistItem>;
    fn settings(&self) -> SettingsSnapshot;

    fn start(&self) -> Result<String, String>;
    fn stop(&self) -> Result<String, String>;
    /// Big red Stop: stop the task that is running right now.
    fn stop_current_task(&self) -> Result<String, String>;

    /// Exact v1 pairing payload JSON (see v1 inventory section 3).
    fn pairing_payload(&self) -> String;
    fn regenerate_pairing_code(&self) -> Result<String, String>;
    /// Phones that use this PC, newest first.
    fn phones(&self) -> Vec<agent_core::phones::Phone> {
        Vec::new()
    }
    /// What went to and from the phone.
    #[cfg(feature = "core")]
    fn files(&self) -> Option<&agent_core::files::FileDesk> {
        None
    }
    /// Send a file to the phone, now or as soon as it is there.
    fn send_to_phone(&self, _file: &std::path::Path) -> Result<String, String> {
        Err("Files go only from the real app.".into())
    }
    /// Shut one phone out; the pairing code changes.
    fn remove_phone(&self, _id: &str) -> Result<String, String> {
        Err("That phone was not found.".into())
    }
    fn set_relay_url(&self, url: &str) -> Result<String, String>;

    fn set_permission(&self, id: &str, enabled: bool) -> Result<(), String>;
    fn set_setting(&self, key: &str, value: bool) -> Result<(), String>;
    /// Open the matching Windows Settings page; never changes a setting.
    fn open_checklist_item(&self, id: &str) -> Result<String, String>;

    fn dispatch_command(&self, req: CommandRequest) -> CommandOutcome;
    fn confirm_command(&self, id: &str, approved: bool) -> CommandOutcome;

    /// Desk mode / brain: run one free-text goal now (same brain,
    /// catalog, recipes and gates as phone commands).
    fn execute_goal(&self, text: &str) -> Result<String, String> {
        self.execute_goal_from(text, GoalSourceKind::DeskType)
    }
    /// Same goal pipeline, tagged with where the goal came from
    /// (typed at the desk, spoken at the desk, or from the phone).
    fn execute_goal_from(&self, text: &str, _source: GoalSourceKind) -> Result<String, String>;
    /// Answer a clarification question from the agent loop.
    fn answer_clarification(&self, answer: &str) -> Result<String, String>;
    /// Answer a Yes/No confirmation the adapter itself is waiting on
    /// (brain-loop destructive step). Returns true when an answer was
    /// delivered; the live-voice gate is answered separately by the GUI.
    fn answer_confirmation(&self, _approved: bool) -> bool {
        false
    }
    /// Re-read connected providers (keys / sign-ins changed) and
    /// rewire the planner + brain router. No-op for the mock.
    fn refresh_providers(&self) {}
    /// Persist a text setting (e.g. the push-to-talk hotkey).
    fn set_setting_text(&self, _key: &str, _value: &str) -> Result<(), String> {
        Err("That setting was not found.".into())
    }
    /// The user began to talk: a job may follow in a moment.
    fn get_ready(&self) {}
    /// Switched off by "SayDesk stop".
    fn asleep(&self) -> bool {
        false
    }
    /// Off stops everything and closes the windows; on brings them back.
    fn set_power(&self, _on: bool) {}
    fn set_power_sink(&self, _sink: agent_core::dispatcher::PowerSink) {}
    /// Pause / resume the running brain task.
    fn brain_pause(&self) -> Result<String, String> {
        Err("No task is running.".into())
    }
    fn brain_resume(&self) -> Result<String, String> {
        Err("No task is running.".into())
    }
    /// Change the running task's goal. False when nothing runs.
    fn brain_redirect(&self, _goal: &str) -> bool {
        false
    }
    /// Desk toast/notice sink (timer finished, ...).
    fn set_desk_notice_sink(&self, _sink: Option<Arc<dyn Fn(String) + Send + Sync>>) {}
    /// Brain event sink for the annotation overlay / paused banner.
    fn set_brain_event_sink(&self, _sink: Option<Arc<dyn Fn(BrainUiEvent) + Send + Sync>>) {}
    /// Gate + count one desk live-voice session starting now.
    /// Private mode blocks it; consent is asked by the GUI first.
    fn begin_live_session(&self) -> Result<String, String> {
        Ok("Live voice starting.".into())
    }
    /// The screen as live voice may see it now. None when that is
    /// switched off, not allowed, or something private is showing.
    fn live_picture(&self) -> Option<agent_core::platform::Capture> {
        None
    }
    /// Draw boxes, arrows and words over the screen, to explain.
    fn draw(&self, _marks: &serde_json::Value) -> Result<String, String> {
        Err("Drawing works only in the real app.".into())
    }
    /// Cancel one timer by id, or all when `id` is None.
    fn cancel_timer(&self, _id: Option<u64>) -> Result<String, String> {
        Err("No timer is running.".into())
    }
}

/// Plain-English reply for a command we do not know. Built-in commands
/// work without AI; new commands need Gemini or ChatGPT connected.
pub fn unknown_command_message(command: &str) -> String {
    format!(
        "I do not know the command \"{command}\" yet. Built-in commands work without AI. \
         Connect Gemini or ChatGPT under AI for new commands."
    )
}

// ---------------------------------------------------------------------------
// Mock adapter: standalone demo state until agent-core is wired in.
// ---------------------------------------------------------------------------

struct MockState {
    status: StatusSnapshot,
    activity: Vec<ActivityItem>,
    permissions: Vec<PermissionItem>,
    settings: SettingsSnapshot,
    pending: Option<(String, CommandRequest)>,
    counter: u64,
    notice_sink: Option<Arc<dyn Fn(String) + Send + Sync>>,
    brain_event_sink: Option<Arc<dyn Fn(BrainUiEvent) + Send + Sync>>,
}

pub struct MockAdapter {
    state: Mutex<MockState>,
    /// What live voice gets to see.
    #[cfg(test)]
    pub picture: Mutex<Option<agent_core::platform::Capture>>,
}

impl MockAdapter {
    pub fn new() -> Self {
        let permissions = default_permissions();
        Self {
            #[cfg(test)]
            picture: Mutex::new(None),
            state: Mutex::new(MockState {
                status: StatusSnapshot {
                    running: true,
                    phone_paired: false,
                    phone_connected: false,
                    relay_connected: false,
                    relay_problem: String::new(),
                    relay_url: String::new(),
                    pc_name: pc_name(),
                    local_address: "192.168.1.10:8765".into(),
                    pairing_code: "K7PX4M9Q2W8R5T3N6V1Z".into(),
                    current_task: None,
                    brain_line: String::new(),
                    brain_note: String::new(),
                    pc_state: "awake".into(),
                    confirm_prompt: None,
                    loop_progress: None,
                    usage_commands: 0,
                    usage_live_sessions: 0,
                    timers: Vec::new(),
                    brain_running: false,
                    brain_paused: false,
                    paused_reason: String::new(),
                    screen_rect: (0, 0, 1920, 1080),
                },
                activity: vec![ActivityItem {
                    time: "Now".into(),
                    title: "App is ready".into(),
                    detail: "Pair your phone to start. Built-in commands work without AI.".into(),
                    state: "done".into(),
                }],
                permissions,
                settings: SettingsSnapshot::default(),
                pending: None,
                counter: 0,
                notice_sink: None,
                brain_event_sink: None,
            }),
        }
    }

    fn log(&self, st: &mut MockState, title: &str, detail: &str, state: &str) {
        st.activity.insert(
            0,
            ActivityItem {
                time: "Now".into(),
                title: title.into(),
                detail: detail.into(),
                state: state.into(),
            },
        );
        st.activity.truncate(50);
    }
}

/// Permission rows shown on the Permissions screen. The housekeeping
/// rows match core's confirmation-gated catalog commands.
pub fn default_permissions() -> Vec<PermissionItem> {
    vec![
        perm("open_apps", "Open apps and folders", "Open apps, folders and websites, search files, make folders.", true, false),
        perm("files", "Files to and from the phone", "Send files between this PC and your phone. Files of Windows and of apps never leave.", true, false),
        perm("scripts", "Big jobs with files", "Edit videos and sound, convert and sort files with scripts made by the AI. Asked once for each job, and again before something is deleted or installed.", true, true),
        perm("type_and_click", "Type and click", "Type text, press keys, click and scroll for you.", true, false),
        perm("screen_view", "See the screen", "Screenshots and live screen for your phone. Private screens stay hidden.", true, false),
        perm("empty_recycle_bin", "Empty the Recycle Bin", "Deletes files in the Recycle Bin for good.", true, true),
        perm("empty_temp_files", "Clean temporary files", "Deletes temporary files to free space.", true, true),
        perm("restart_pc", "Restart the PC", "Restart this PC from your phone or by voice.", true, true),
        perm("shutdown_pc", "Shut down the PC", "Shut down this PC from your phone or by voice.", true, true),
        perm("lock", "Lock or sleep", "Lock the PC or put it to sleep.", true, true),
    ]
}

fn perm(id: &str, title: &str, detail: &str, enabled: bool, asks_first: bool) -> PermissionItem {
    PermissionItem {
        id: id.into(),
        title: title.into(),
        detail: detail.into(),
        enabled,
        asks_first,
    }
}

pub fn pc_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "This PC".into())
}

impl CoreAdapter for MockAdapter {
    #[cfg(test)]
    fn live_picture(&self) -> Option<agent_core::platform::Capture> {
        self.picture.lock().unwrap().clone()
    }
    fn status(&self) -> StatusSnapshot {
        self.state.lock().unwrap().status.clone()
    }
    fn activity(&self) -> Vec<ActivityItem> {
        self.state.lock().unwrap().activity.clone()
    }
    fn history(&self) -> Vec<ActivityItem> {
        self.activity()
    }
    fn permissions(&self) -> Vec<PermissionItem> {
        self.state.lock().unwrap().permissions.clone()
    }
    fn checklist(&self) -> Vec<ChecklistItem> {
        vec![
            ChecklistItem {
                id: "sign_in_options".into(),
                title: "Ask for password after sleep".into(),
                detail: "So only you can open the PC when it wakes up.".into(),
                done: false,
            },
            ChecklistItem {
                id: "screen_timeout".into(),
                title: "Screen turns off, PC stays awake".into(),
                detail: "Set the screen to turn off, but keep the PC awake while you are away.".into(),
                done: false,
            },
            ChecklistItem {
                id: "sleep_timeout".into(),
                title: "PC does not sleep too soon".into(),
                detail: "If the PC sleeps, your phone cannot reach it until it wakes.".into(),
                done: false,
            },
            ChecklistItem {
                id: "relay".into(),
                title: "Use away from home is on".into(),
                detail: "Switch it on in Pair phone to use the app outside your home Wi-Fi.".into(),
                done: !self.status().relay_url.is_empty(),
            },
        ]
    }
    fn settings(&self) -> SettingsSnapshot {
        self.state.lock().unwrap().settings.clone()
    }

    fn start(&self) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        st.status.running = true;
        self.log(&mut st, "Started", "Your phone can connect now.", "done");
        Ok("Started. Your phone can connect now.".into())
    }
    fn stop(&self) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        st.status.running = false;
        st.status.current_task = None;
        self.log(&mut st, "Stopped", "Your phone cannot connect until you start again.", "done");
        Ok("Stopped.".into())
    }
    fn stop_current_task(&self) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        let had = st.status.current_task.take();
        st.status.loop_progress = None;
        self.log(&mut st, "Stop pressed", "The current task was stopped.", "done");
        Ok(if had.is_some() {
            "Stopped the current task.".into()
        } else {
            "Nothing was running.".into()
        })
    }

    fn pairing_payload(&self) -> String {
        let st = self.state.lock().unwrap();
        let (host, port) = match st.status.local_address.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(8765)),
            None => (st.status.local_address.clone(), 8765),
        };
        let mut payload = serde_json::json!({
            "app": "remote-pc-agent",
            "host": host,
            "port": port,
            "code": st.status.pairing_code,
            "pcName": st.status.pc_name,
        });
        if !st.status.relay_url.is_empty() {
            payload["mode"] = serde_json::json!("relay");
            payload["relayUrl"] = serde_json::json!(st.status.relay_url);
        }
        payload.to_string()
    }

    fn regenerate_pairing_code(&self) -> Result<String, String> {
        const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
        let mut bytes = [0u8; 20];
        getrandom::fill(&mut bytes).map_err(|e| format!("Could not make a new code: {e}"))?;
        let code: String = bytes
            .iter()
            .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
            .collect();
        let mut st = self.state.lock().unwrap();
        st.status.pairing_code = code;
        st.status.phone_paired = false;
        st.status.phone_connected = false;
        self.log(&mut st, "New pairing code", "Scan the new QR code with your phone.", "done");
        Ok("New code made. Scan the QR code again with your phone.".into())
    }

    fn set_relay_url(&self, url: &str) -> Result<String, String> {
        let url = url.trim().to_string();
        let mut st = self.state.lock().unwrap();
        st.status.relay_connected = !url.is_empty();
        st.status.relay_url = url;
        Ok(if st.status.relay_url.is_empty() {
            "Use away from home is off. Your phone must be on the same Wi-Fi.".into()
        } else {
            "Use away from home is on. Open the phone app once on this Wi-Fi, or scan the QR code again.".into()
        })
    }

    fn set_permission(&self, id: &str, enabled: bool) -> Result<(), String> {
        let mut st = self.state.lock().unwrap();
        match st.permissions.iter_mut().find(|p| p.id == id) {
            Some(p) => {
                p.enabled = enabled;
                Ok(())
            }
            None => Err("That permission was not found.".into()),
        }
    }

    fn set_setting(&self, key: &str, value: bool) -> Result<(), String> {
        let mut st = self.state.lock().unwrap();
        match key {
            "start_with_windows" => st.settings.start_with_windows = value,
            "hide_private_screen" => st.settings.hide_private_screen = value,
            "wake_enabled" => st.settings.wake_enabled = value,
            "wake_sleep_again" => st.settings.wake_sleep_again = value,
            "close_to_tray" => st.settings.close_to_tray = value,
            "speak_replies" => st.settings.speak_replies = value,
            "live_sees_screen" => st.settings.live_sees_screen = value,
            "private_mode" => st.settings.private_mode = value,
            "voice_reply" => st.settings.voice_reply = value,
            "pause_on_user_input" => st.settings.pause_on_user_input = value,
            "annotate_only" => st.settings.annotate_only = value,
            "dry_run" => st.settings.dry_run = value,
            "cloud_screen_consent" => st.settings.cloud_screen_consent = value,
            _ => return Err("That setting was not found.".into()),
        }
        Ok(())
    }

    fn open_checklist_item(&self, id: &str) -> Result<String, String> {
        let uri = match id {
            "sign_in_options" => "ms-settings:signinoptions",
            "screen_timeout" | "sleep_timeout" => "ms-settings:powersleep",
            "relay" => return Ok("Open the Pair phone screen and switch on Use away from home.".into()),
            _ => return Err("That step was not found.".into()),
        };
        crate::providers::open_url(uri)?;
        Ok("Windows Settings opened. Change it there, then come back.".into())
    }

    fn dispatch_command(&self, req: CommandRequest) -> CommandOutcome {
        // Permission toggles govern the mock the same way the core
        // dispatcher governs the real app (same command mapping).
        let perm_id = match req.name.as_str() {
            "open_app" | "open_folder" | "open_url" | "search_file"
            | "open_task_manager" | "open_settings" | "create_folder" | "create_file"
            | "zip_path" | "rename_path" | "show_desktop" => Some("open_apps"),
            "send_file" => Some("files"),
            "type_text" | "key_press" | "mouse_move" | "mouse_click"
            | "mouse_scroll" | "vision_click" | "clipboard_set"
            | "clipboard_get" | "close_app" => Some("type_and_click"),
            "screenshot" => Some("screen_view"),
            "lock" | "sleep" => Some("lock"),
            other => Some(other),
        };
        let mut st = self.state.lock().unwrap();
        if let Some(p) = perm_id.and_then(|id| st.permissions.iter().find(|p| p.id == id)) {
            if !p.enabled {
                return CommandOutcome::Failed {
                    message: format!(
                        "\"{}\" is turned off. Turn it on in Permissions if you want it.",
                        p.title
                    ),
                };
            }
        }
        if let Some(prompt) = confirmation_prompt(&req.name) {
            st.counter += 1;
            let id = format!("confirm-{}", st.counter);
            st.pending = Some((id.clone(), req));
            return CommandOutcome::NeedsConfirmation {
                id,
                prompt: prompt.into(),
            };
        }
        match req.name.as_str() {
            "demo" => {
                let msg = "Demo (no AI, nothing changes on this PC). Sample plan:\n\
                           1. Open Chrome (not done)\n2. Search (not done)\n\
                           3. Scroll down (not done)".to_string();
                self.log(&mut st, "Demo", "Sample plan shown; nothing was done.", "done");
                CommandOutcome::Done { message: msg }
            }
            "screen_record" => CommandOutcome::Failed {
                message: "Screen recording needs the real SayDesk app on Windows with ffmpeg installed.".into(),
            },
            "timer_set" => {
                st.counter += 1;
                let id = st.counter;
                let seconds = req.args["seconds"].as_u64().unwrap_or(60);
                let label = req.args["text"].as_str().unwrap_or("").to_string();
                st.status.timers.push(TimerItem {
                    id,
                    label: label.clone(),
                    remaining_seconds: seconds,
                });
                st.status.usage_commands += 1;
                let msg = if label.is_empty() {
                    format!("Timer set for {seconds} seconds.")
                } else {
                    format!("Reminder set: {label}")
                };
                self.log(&mut st, &msg, "Built-in command.", "done");
                CommandOutcome::Done { message: msg }
            }
            "open_app" | "open_folder" | "open_url" | "type_text" | "key_press"
            | "mouse_scroll" | "mouse_click" | "vision_click" | "volume"
            | "system_info" | "stop" | "search_file" | "screenshot"
            | "screenshot_to_clipboard" | "timer_list" | "usage_status"
            | "clipboard_set" | "clipboard_get" | "disk_space"
            | "battery_status" | "show_desktop" | "open_task_manager"
            | "open_settings" | "brightness" | "media_control"
            | "create_folder" | "create_file" | "wifi_status" | "dark_mode" => {
                let msg = format!("Done: {}.", req.name.replace('_', " "));
                self.log(&mut st, &msg, "Built-in command.", "done");
                CommandOutcome::Done { message: msg }
            }
            other => CommandOutcome::Failed {
                message: unknown_command_message(other),
            },
        }
    }

    fn confirm_command(&self, id: &str, approved: bool) -> CommandOutcome {
        let mut st = self.state.lock().unwrap();
        let pending = st.pending.take();
        match pending {
            Some((pid, req)) if pid == id => {
                if approved {
                    let msg = match req.name.as_str() {
                        "empty_recycle_bin" => "Recycle Bin emptied.",
                        "empty_temp_files" | "clean_temp_files" => "Temporary files cleaned.",
                        "restart_pc" => "Restarting the PC.",
                        "shutdown_pc" => "Shutting down the PC.",
                        "lock" | "lock_pc" => "PC locked.",
                        "sleep" | "sleep_pc" => "PC is going to sleep.",
                        _ => "Done.",
                    };
                    self.log(&mut st, msg, "You said yes.", "done");
                    CommandOutcome::Done {
                        message: msg.into(),
                    }
                } else {
                    self.log(&mut st, "Cancelled", "You said no, so nothing was done.", "done");
                    CommandOutcome::Done {
                        message: "OK, I did not do it.".into(),
                    }
                }
            }
            _ => CommandOutcome::Failed {
                message: "That question already ended. Please ask again.".into(),
            },
        }
    }

    fn execute_goal_from(&self, text: &str, _source: GoalSourceKind) -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Type a command first.".into());
        }
        if self.brain_redirect(text) {
            return Ok(format!("OK, changing to: {text}"));
        }
        let mut st = self.state.lock().unwrap();
        st.status.brain_running = true;
        st.status.usage_commands += 1;
        st.status.loop_progress = Some(LoopProgress {
            goal: text.to_string(),
            step_text: "Working on it".into(),
            step_index: 1,
            state: "working".into(),
            question: None,
        });
        st.status.current_task = Some(text.to_string());
        self.log(&mut st, "Desk command", text, "running");
        Ok(format!("Working on: {text}"))
    }

    fn answer_clarification(&self, answer: &str) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        if let Some(progress) = st.status.loop_progress.as_mut() {
            progress.question = None;
            progress.state = "working".into();
            progress.step_text = "Working on it".into();
        }
        self.log(&mut st, "You answered", answer, "done");
        Ok("Thanks. Working on it.".into())
    }

    fn set_setting_text(&self, key: &str, value: &str) -> Result<(), String> {
        let mut st = self.state.lock().unwrap();
        match key {
            "hotkey" => st.settings.hotkey = value.to_string(),
            "live_voice" => st.settings.live_voice = value.to_string(),
            "autonomy_level" => st.settings.autonomy_level = value.to_string(),
            "custom_instructions" => {
                st.settings.custom_instructions = value.chars().take(4000).collect()
            }
            "exclude_capture_apps" => {
                st.settings.exclude_capture_apps = value.to_string()
            }
            "work_speed" => st.settings.work_speed = value.to_string(),
            "monitor" => st.settings.monitor = value.to_string(),
            _ => return Err("That setting was not found.".into()),
        }
        Ok(())
    }

    fn brain_pause(&self) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        if st.status.loop_progress.is_none() {
            return Err("No task is running.".into());
        }
        st.status.brain_paused = true;
        st.status.paused_reason = "Paused by you.".into();
        if let Some(sink) = st.brain_event_sink.clone() {
            sink(BrainUiEvent::Paused { reason: "Paused by you.".into() });
        }
        Ok("Paused. Press Resume when you are ready.".into())
    }
    fn brain_resume(&self) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        st.status.brain_paused = false;
        st.status.paused_reason.clear();
        if let Some(sink) = st.brain_event_sink.clone() {
            sink(BrainUiEvent::Resumed);
        }
        Ok("Continuing.".into())
    }
    fn brain_redirect(&self, goal: &str) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.status.loop_progress.is_none() || goal.trim().is_empty() {
            return false;
        }
        if let Some(progress) = st.status.loop_progress.as_mut() {
            progress.goal = goal.trim().to_string();
            progress.step_text = format!("Changing to: {}", goal.trim());
        }
        st.status.current_task = Some(goal.trim().to_string());
        true
    }
    fn set_desk_notice_sink(&self, sink: Option<Arc<dyn Fn(String) + Send + Sync>>) {
        self.state.lock().unwrap().notice_sink = sink;
    }
    fn set_brain_event_sink(&self, sink: Option<Arc<dyn Fn(BrainUiEvent) + Send + Sync>>) {
        self.state.lock().unwrap().brain_event_sink = sink;
    }
    fn begin_live_session(&self) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        if st.settings.private_mode {
            return Err("Private mode is on, so live voice (a cloud AI) is blocked. Built-in commands still work. Turn private mode off in Settings to talk.".into());
        }
        st.status.usage_live_sessions += 1;
        Ok("Live voice starting.".into())
    }
    fn cancel_timer(&self, id: Option<u64>) -> Result<String, String> {
        let mut st = self.state.lock().unwrap();
        let before = st.status.timers.len();
        match id {
            Some(id) => st.status.timers.retain(|t| t.id != id),
            None => st.status.timers.clear(),
        }
        if st.status.timers.len() == before {
            Err("That timer is not running.".into())
        } else {
            Ok("Timer cancelled.".into())
        }
    }

}

/// Group a pairing code in fours for reading aloud, three groups on
/// a line, so no group is ever cut in half: ABCD-EFGH-JKLM-
pub fn grouped_code(code: &str) -> String {
    let groups: Vec<_> = code
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect();
    groups
        .chunks(3)
        .map(|line| line.join("-"))
        .collect::<Vec<_>>()
        .join("-\n")
}
