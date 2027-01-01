//! Gemini Live voice, hosted on the PC.
//!
//! - WebSocket `BidiGenerateContent` (v1beta), model `gemini-live-1`.
//!   Auth is the `?key=API_KEY` query parameter on the WebSocket URL
//!   (official Live API websocket docs). The `x-goog-api-key` header
//!   used by the REST API does NOT authenticate this socket; sending
//!   it (on a hand-built request that also lacked the WebSocket
//!   handshake headers) made every connect fail instantly. The
//!   request is therefore built by tungstenite's `IntoClientRequest`
//!   from the full URL, which adds the proper handshake headers.
//! - Real errors are surfaced: HTTP status + provider body on a
//!   rejected handshake, close code + reason when the server closes
//!   (including before `setupComplete`), a setup timeout, and the
//!   transport error kind/detail. The key is redacted everywhere.
//! - If Live cannot start at the desk, voice falls back to Windows
//!   speech dictation (System.Speech via PowerShell): mic -> text ->
//!   the same `execute_goal` path as typed commands. Phone sessions
//!   get the real error instead (no PC mic dictation for them).
//! - Audio in: 16 kHz mono PCM16 (PC mic via cpal on Windows, or phone
//!   audio frames pushed through [`LiveSessionHandle::push_phone_audio`]).
//! - Audio out: 24 kHz mono PCM16 to the PC speaker.
//! - Function calling maps to the adapter command dispatcher, with the
//!   same Yes/No confirmation for housekeeping commands.
//! - Explicit Start/Stop only. Nothing streams until the user presses
//!   Talk, and Stop ends mic, speaker, and the socket.
//! - Session timer: warn at 12 minutes and stop at 14:30.
//!   The provider enforces the project's quota.

mod ahead;
pub mod called;
mod ear;
mod early;
mod honest;
mod own_voice;
mod state;
pub mod audio;
pub mod phone_voice;
pub mod tools;

use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use agent_core::brain::ScreenPrint;
use agent_core::platform::masked_placeholder;
use base64::Engine;

use crate::adapter::{
    CommandOutcome, CommandRequest, CoreAdapter, GoalSourceKind, PhoneAudioFrame,
};

pub const LIVE_MODEL: &str = "gemini-live-1";
/// Tried once when the primary model is rejected during setup
/// (HTTP 404, or a setup-phase close that points at the model).
pub const LIVE_FALLBACK_MODEL: &str = "gemini-4-live";
pub const LIVE_WS_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
/// How long to wait for `setupComplete` after sending setup.
pub const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
/// With nobody talking the microphone does not stay open for ever.
pub const STOP_WHEN_QUIET: Duration = Duration::from_secs(10 * 60);
/// The last part of it is counted down on the screen.
const WARN_BEFORE: Duration = Duration::from_secs(60);
/// Google hangs up when it gets nothing for two minutes.
const SIGN_OF_LIFE: Duration = Duration::from_secs(90);
/// So much quiet ends a short command that is complete.
const SHORT_QUIET: Duration = Duration::from_millis(300);
/// SayDesk's own voice comes back to the microphone for so long after
/// its last word: the speaker and the room, or the phone and the way
/// there and back.
const LATE_HERE: Duration = Duration::from_millis(450);
const LATE_ON_PHONE: Duration = Duration::from_millis(1_400);
pub use crate::adapter::DEFAULT_VOICE;
/// After the main model turned a session away (its free limit is
/// used up), start with the backup one for this long.
const MAIN_MODEL_REST: u64 = 60 * 60;

/// Where the answers go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replies {
    /// Spoken by the PC speaker.
    pub on_pc: bool,
    /// Not spoken at all: only written on the screen.
    pub quiet: bool,
}

use ear::Ear;
use early::HeadStart;
use honest::Honest;
use own_voice::OwnVoice;
pub use ahead::Listener;
pub use state::LiveState;

/// Percent-encode a query value (RFC 3986 unreserved set passes
/// through; everything else becomes %XX). API keys are usually plain
/// alphanumeric, but a pasted key must never break the URL shape.
pub fn percent_encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The authenticated Live WebSocket URL: `LIVE_WS_URL?key=<key>`.
/// This URL contains the secret — never log or display it; run any
/// text that might contain it through [`redact_key`] first.
pub fn live_ws_url(api_key: &str) -> String {
    format!(
        "{LIVE_WS_URL}?key={}",
        percent_encode_query_value(api_key.trim())
    )
}

/// Hide the API key (raw and percent-encoded forms, plus any
/// `key=...` query value) in text meant for the UI or a log.
pub fn redact_key(text: &str, api_key: &str) -> String {
    let key = api_key.trim();
    let mut out = text.to_string();
    if key.len() >= 8 {
        let encoded = percent_encode_query_value(key);
        if encoded != key {
            out = out.replace(&encoded, "[key hidden]");
        }
    }
    crate::providers::sanitize_provider_text(&out, key)
}

/// True when a handshake HTTP status points at the model rather
/// than the key/account, so the backup model is worth one try.
pub fn http_status_suggests_fallback_model(code: u16) -> bool {
    code == 404
}

/// True when a setup-phase close code points at the request/model
/// (1007 invalid payload, 1008 policy, 1011 server error) rather
/// than auth, so the backup model is worth one try.
pub fn close_code_suggests_fallback_model(code: u16) -> bool {
    matches!(code, 1007 | 1008 | 1011)
}

/// Format a failed connect/handshake with the real cause. Only an
/// actual DNS/connect failure is described as a connection problem,
/// and even then the OS detail is included.
pub fn format_connect_error(err: &tungstenite::Error, api_key: &str) -> String {
    match err {
        tungstenite::Error::Http(resp) => {
            let code = resp.status().as_u16();
            let body =
                String::from_utf8_lossy(&resp.body().clone().unwrap_or_default()).into_owned();
            crate::providers::format_provider_error("Gemini Live", code, &body, api_key)
        }
        tungstenite::Error::Io(e) => format_transport_error(e, api_key),
        other => format!(
            "Gemini Live connection failed: {}. Press Talk to try again.",
            redact_key(&other.to_string(), api_key)
        ),
    }
}

/// Format a transport (socket/DNS/TLS-level) IO error with its kind
/// and the OS detail, key redacted.
pub fn format_transport_error(err: &std::io::Error, api_key: &str) -> String {
    let detail = redact_key(&err.to_string(), api_key);
    let lower = detail.to_ascii_lowercase();
    let dns = lower.contains("lookup")
        || lower.contains("name or service")
        || lower.contains("nodename")
        || lower.contains("temporary failure in name resolution")
        || lower.contains("no such host");
    if dns {
        format!(
            "Could not reach Gemini Live: the address generativelanguage.googleapis.com \
             could not be looked up ({detail}). Check your internet connection, then \
             press Talk to try again."
        )
    } else {
        format!(
            "Could not connect to Gemini Live ({:?}: {detail}). Check your internet \
             connection, then press Talk to try again.",
            err.kind()
        )
    }
}

/// Format a server close frame (or a bare close with no frame),
/// keeping the code and reason the server actually sent.
pub fn format_close_error(
    code: Option<u16>,
    reason: &str,
    before_ready: bool,
    api_key: &str,
) -> String {
    let reason = redact_key(reason.trim(), api_key);
    let detail = match (code, reason.is_empty()) {
        (Some(c), false) => format!("close code {c}: {reason}"),
        (Some(c), true) => format!("close code {c}, no reason given"),
        (None, false) => reason,
        (None, true) => "no close code or reason given".to_string(),
    };
    if before_ready {
        format!(
            "Gemini Live closed the connection before it was ready ({detail}). \
             Press Talk to try again."
        )
    } else {
        format!(
            "Gemini Live ended this session ({detail}). \
             Press Talk to begin again."
        )
    }
}

#[derive(Clone, Debug)]
pub enum LiveEvent {
    State(LiveState),
    /// What the user said (input transcription).
    UserText(String),
    /// What the assistant said (output transcription).
    AssistantText(String),
    /// Simple-English status line (started, warning, error, stopped).
    Status(String),
    /// A command needs Yes/No on screen before it runs.
    ConfirmationNeeded { prompt: String },
    ConfirmationDone,
    /// Mic level 0.0..=1.0 for the waveform.
    Level(f32),
    /// Seconds until a microphone nobody talks into is closed.
    TimeLeft(Option<u64>),
    /// Gemini session is open and can accept audio (voice_ready).
    Ready,
    /// Reply audio chunk, 24 kHz mono PCM16 (for phone playback).
    ReplyAudio(Vec<i16>),
    /// Drop queued reply audio now (barge-in / interrupt).
    Flush,
}

/// Yes/No gate shared between the live thread (waits) and the GUI
/// (answers). Times out to "no" after 60 seconds.
pub struct ConfirmationGate {
    inner: Mutex<Option<Option<bool>>>, // None = idle, Some(None) = waiting
    cvar: Condvar,
}

impl ConfirmationGate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(None),
            cvar: Condvar::new(),
        })
    }
    pub fn ask(&self, timeout: Duration) -> bool {
        let mut guard = self.inner.lock().unwrap();
        *guard = Some(None);
        let deadline = Instant::now() + timeout;
        loop {
            match *guard {
                Some(Some(answer)) => {
                    *guard = None;
                    return answer;
                }
                _ => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        *guard = None;
                        return false;
                    }
                    let (g, _) = self.cvar.wait_timeout(guard, left).unwrap();
                    guard = g;
                }
            }
        }
    }
    pub fn is_waiting(&self) -> bool {
        matches!(*self.inner.lock().unwrap(), Some(None))
    }
    pub fn answer(&self, yes: bool) {
        let mut guard = self.inner.lock().unwrap();
        if matches!(*guard, Some(None)) {
            *guard = Some(Some(yes));
            self.cvar.notify_all();
        }
    }
}

/// Say-Allow: a short spoken answer to a Yes/No confirmation.
/// Only a whole short utterance counts ("allow", "yes", "হ্যাঁ",
/// "না", "cancel"), never a word inside a longer sentence, so
/// normal speech cannot approve anything by accident. Returns
/// None when the words are not a clear answer.
pub fn voice_confirm_answer(text: &str) -> Option<bool> {
    let cleaned = text
        .trim()
        .trim_matches(|c: char| ".,!?।:;\"\'()".contains(c))
        .to_lowercase();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() || words.len() > 4 {
        return None;
    }
    let joined = words.join(" ");
    const YES: &[&str] = &[
        "allow", "yes", "yeah", "yep", "ok", "okay", "sure", "do it",
        "yes do it", "allow it", "go ahead", "হ্যাঁ", "হ্যা", "হুম",
        "ঠিক আছে", "করো", "হ্যাঁ করো", "অনুমতি দিলাম",
        // Gemini sometimes writes Bangla speech in Hindi letters.
        "हाँ", "हां", "हा", "ठीक है", "करो", "हाँ करो",
    ];
    const NO: &[&str] = &[
        "no", "nope", "cancel", "stop", "don't", "do not", "never mind",
        "না", "বাতিল", "থামো", "করো না", "দরকার নেই",
        "ना", "नहीं", "थामो", "करो ना",
    ];
    if YES.contains(&joined.as_str()) {
        Some(true)
    } else if NO.contains(&joined.as_str()) {
        Some(false)
    } else {
        None
    }
}

/// Hold-to-talk: the user let go of the key, and the session ends by
/// itself once the answer is out.
#[derive(Default)]
struct HoldToTalk {
    let_go: AtomicBool,
    /// Windows dictation has no end-of-speech signal; there the key
    /// only starts and stops.
    off: AtomicBool,
}

/// Longest speech kept while the connection to Gemini is being made.
const EARLY_SPEECH_SAMPLES: usize = 20 * 16_000;
/// After the key is let go: how long to wait for an answer.
const ANSWER_WAIT: Duration = Duration::from_secs(12);
/// The same when no word was heard at all.
const NO_WORDS_WAIT: Duration = Duration::from_secs(5);

/// Words said before Gemini is ready. The newest are kept.
fn keep_early(early: &mut Vec<i16>, pcm: &[i16]) {
    early.extend_from_slice(pcm);
    if early.len() > EARLY_SPEECH_SAMPLES {
        early.drain(..early.len() - EARLY_SPEECH_SAMPLES);
    }
}

/// The sound from "Hey SayDesk" until the next one listens. The
/// microphone that heard the name fills it until somebody takes it.
pub struct Overture {
    sound: Arc<Mutex<Vec<i16>>>,
    taken: Arc<AtomicBool>,
}

/// The other end of it.
pub struct Keeper {
    sound: Arc<Mutex<Vec<i16>>>,
    taken: Arc<AtomicBool>,
}

impl Overture {
    pub fn new(first: Vec<i16>) -> (Self, Keeper) {
        let (sound, taken) = (Arc::new(Mutex::new(first)), Arc::new(AtomicBool::new(false)));
        (Self { sound: sound.clone(), taken: taken.clone() }, Keeper { sound, taken })
    }
    /// All of it. Call this when the own microphone is open.
    pub fn take(self) -> Vec<i16> {
        std::mem::take(&mut self.sound.lock().unwrap())
    }
}

impl Drop for Overture {
    fn drop(&mut self) {
        self.taken.store(true, Ordering::Release);
    }
}

impl Keeper {
    /// Until it was taken, and never longer than somebody waits.
    pub fn keep(self, mic: &Receiver<audio::MicChunk>) {
        let until = Instant::now() + Duration::from_secs(12);
        while !self.taken.load(Ordering::Acquire) && Instant::now() < until {
            if let Ok(part) = mic.recv_timeout(Duration::from_millis(50)) {
                keep_early(&mut self.sound.lock().unwrap(), &part);
            }
        }
    }
}

/// Speech that has not reached Gemini yet.
#[derive(Default)]
struct Early {
    /// Google's name for this talk. With it the next connection goes on
    /// where the last one was cut.
    session: Option<String>,
    /// Who asked for what, also over a new connection.
    honest: Honest,
    /// The speech model on this PC, listening along.
    ahead: Option<ahead::Ahead>,
    words: Vec<i16>,
    /// How many more times a connection that hears nothing is replaced.
    again: u8,
}

/// Now and then Google opens a connection that never reacts to the
/// voice. This notices it: somebody spoke for a while, then it was
/// quiet, and not one message came back.
struct DeafCheck {
    sent: Vec<i16>,
    voice: usize,
    voice_at: Instant,
}

impl DeafCheck {
    const VOICE_LEVEL: f32 = 0.012;
    const ENOUGH_VOICE: usize = 8_000;
    /// The first word usually comes back within a second.
    const PATIENCE: Duration = Duration::from_millis(2_800);

    fn new() -> Self {
        Self { sent: Vec::new(), voice: 0, voice_at: Instant::now() }
    }
    fn sent(&mut self, pcm: &[i16]) {
        keep_early(&mut self.sent, pcm);
        if audio::level(pcm) > Self::VOICE_LEVEL {
            self.voice += pcm.len();
            self.voice_at = Instant::now();
        }
    }
    fn is_deaf(&self) -> bool {
        self.voice >= Self::ENOUGH_VOICE && self.voice_at.elapsed() > Self::PATIENCE
    }
}

pub struct LiveSessionHandle {
    stop: Arc<AtomicBool>,
    hold: Arc<HoldToTalk>,
    interrupt: Arc<AtomicBool>,
    phone_audio_tx: SyncSender<PhoneAudioFrame>,
    pub gate: Arc<ConfirmationGate>,
}

impl LiveSessionHandle {
    /// Barge-in: stop the current reply turn. Playback is flushed and
    /// the user's following audio interrupts Gemini via its own VAD.
    pub fn interrupt(&self) {
        self.interrupt.store(true, Ordering::SeqCst);
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // Unblock a pending confirmation as "no".
        self.gate.answer(false);
    }
    /// The talk key was let go after being held.
    pub fn done_talking(&self) {
        if !self.hold.off.load(Ordering::SeqCst) {
            self.hold.let_go.store(true, Ordering::SeqCst);
        }
    }
    /// Is the microphone closed, with only the answer still to come?
    pub fn talk_ended(&self) -> bool {
        self.hold.let_go.load(Ordering::SeqCst)
    }
    /// The key is down again: listen to the next words.
    pub fn talk_again(&self) {
        self.hold.let_go.store(false, Ordering::SeqCst);
    }
    /// Accept an audio frame from the phone (relay). Any sample rate;
    /// resampled to 16 kHz inside the session.
    pub fn push_phone_audio(&self, frame: PhoneAudioFrame) {
        let _ = self.phone_audio_tx.try_send(frame);
    }
}

pub type EventFn = Arc<dyn Fn(LiveEvent) + Send + Sync>;

/// Did the session end in a way the user has to know about?
pub fn ended_badly(status: &str) -> bool {
    !matches!(status, "" | "Done." | "Voice stopped." | "Live voice stopped.")
}

/// Keep a record of how each session went, in logs/voice.log: when it
/// was ready, what stopped it and how much was heard. Never the words.
fn logged(who: &'static str, on_event: EventFn) -> EventFn {
    #[derive(Default)]
    struct Seen {
        status: String,
        heard: usize,
        said: usize,
        commands: usize,
        talking: bool,
        loudest: f32,
    }
    let seen = Mutex::new(Seen::default());
    Arc::new(move |event| {
        {
            let mut seen = seen.lock().unwrap();
            match &event {
                LiveEvent::Status(s) => {
                    if s.contains("fallback") || s.contains("backup model") || s == SEES_SCREEN {
                        log_voice(who, s);
                    }
                    seen.status = s.clone();
                }
                LiveEvent::UserText(t) => seen.heard += t.chars().count(),
                LiveEvent::AssistantText(t) => seen.said += t.chars().count(),
                LiveEvent::Ready => log_voice(who, "ready"),
                // The microphone's level; a reply's level comes while
                // the state is Speaking.
                LiveEvent::Level(level) if !seen.talking => {
                    seen.loudest = seen.loudest.max(*level);
                }
                LiveEvent::State(LiveState::Stopped) => log_voice(
                    who,
                    &format!(
                        "ended: {} (microphone up to {:.0}%, heard {} letters, ran {} commands, said {} letters)",
                        seen.status, seen.loudest * 100.0, seen.heard, seen.commands, seen.said
                    ),
                ),
                _ => {}
            }
            if let LiveEvent::State(state) = &event {
                seen.talking = *state == LiveState::Speaking;
                seen.commands += (*state == LiveState::Working) as usize;
            }
        }
        on_event(event);
    })
}

fn log_voice(who: &str, text: &str) {
    if cfg!(test) {
        return;
    }
    let dir = app_data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    use std::io::Write;
    if let Ok(mut f) =
        std::fs::OpenOptions::new().create(true).append(true).open(dir.join("voice.log"))
    {
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "{now} [{who}] {text}");
    }
}

/// Start a live session on a worker thread. `api_key` is the user's own
/// Gemini key; without one the caller must not call this (the UI shows
/// the no-key message instead).
pub fn start_session(
    api_key: String,
    adapter: Arc<dyn CoreAdapter>,
    use_pc_mic: bool,
    quiet: bool,
    head: Option<Overture>,
    on_event: EventFn,
) -> Arc<LiveSessionHandle> {
    let on_event = logged(if use_pc_mic { "pc" } else { "phone" }, on_event);
    let stop = Arc::new(AtomicBool::new(false));
    let (phone_tx, phone_rx) = std::sync::mpsc::sync_channel::<PhoneAudioFrame>(128);
    let gate = ConfirmationGate::new();
    let interrupt = Arc::new(AtomicBool::new(false));
    let hold = Arc::new(HoldToTalk::default());
    let handle = Arc::new(LiveSessionHandle {
        stop: stop.clone(),
        hold: hold.clone(),
        interrupt: interrupt.clone(),
        phone_audio_tx: phone_tx,
        gate: gate.clone(),
    });
    std::thread::spawn(move || {
        run_session(api_key, adapter, use_pc_mic, Replies { on_pc: use_pc_mic && !quiet, quiet }, head, on_event, stop, hold, interrupt, phone_rx, gate);
    });
    handle
}

/// The names of the apps the user connected. Gemini hears a name it was
/// told far better than one it never met.
fn app_names() -> String {
    #[cfg(all(feature = "core", not(test)))]
    return agent_core::my_apps::names();
    #[cfg(any(not(feature = "core"), test))]
    std::env::var("SAYDESK_MY_APPS").unwrap_or_default()
}

fn setup_message(model: &str, voice: &str, quiet: bool, own_rules: &str, session: Option<&str>) -> String {
    let mut instruction = tools::SYSTEM_INSTRUCTION.to_string();
    let apps = app_names();
    if !apps.is_empty() {
        instruction.push_str("\n\nApps the user works with; a word that sounds like one of them means it: ");
        instruction.push_str(&apps);
        instruction.push('.');
    }
    if quiet {
        instruction.push_str(tools::QUIET_INSTRUCTION);
    }
    if !own_rules.trim().is_empty() {
        instruction.push_str("\n\nThe user's own standing instructions. Follow them unless they go against a safety rule above:\n");
        instruction.push_str(own_rules.trim());
    }
    serde_json::json!({
        "setup": {
            "model": format!("models/{model}"),
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": {
                    "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": voice } }
                },
                // Enough detail to read the text on the screen.
                "mediaResolution": "MEDIA_RESOLUTION_HIGH"
            },
            // Without this Google ends a session with pictures after
            // two minutes.
            "contextWindowCompression": { "slidingWindow": {} },
            // Google cuts every connection after a while. With this the
            // next one knows what was said.
            "sessionResumption": session.map_or(serde_json::json!({}), |s| serde_json::json!({ "handle": s })),
            "systemInstruction": {
                "parts": [{ "text": instruction }]
            },
            "tools": [{ "functionDeclarations": tools::function_declarations() }],
            "inputAudioTranscription": {},
            "outputAudioTranscription": {},
            "realtimeInputConfig": {
                // The end of a sentence is found here (see pause_for).
                // With a short limit Google cut a command of twelve
                // steps in six pieces and began on the first one.
                "automaticActivityDetection": {
                    "disabled": false,
                    "silenceDurationMs": GOOGLE_WAITS_MS
                }
            }
        }
    })
    .to_string()
}

/// How long a pause may get before Google ends the sentence by itself.
const GOOGLE_WAITS_MS: u64 = 5_000;

/// How long a pause may get before the sentence counts as over. Who
/// gives a short command wants it done at once; who explains a long job
/// stops to think between its parts.
fn pause_for(spoken: Duration, said: &str, key_down: bool) -> Duration {
    if key_down {
        return Duration::from_secs(120);
    }
    let pause = match spoken.as_millis() {
        0..2_000 => 800,
        2_000..5_000 => 1_200,
        5_000..10_000 => 1_700,
        _ => 2_200,
    };
    Duration::from_millis(if early::unfinished(said) { pause.max(1_500) } else { pause })
}

fn audio_message(pcm16k: &[i16]) -> String {
    let mut bytes = Vec::with_capacity(pcm16k.len() * 2);
    for s in pcm16k {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    serde_json::json!({
        "realtimeInput": {
            "audio": {
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
                "mimeType": "audio/pcm;rate=16000"
            }
        }
    })
    .to_string()
}

/// The name of a call SayDesk made by itself, before Google asked.
const EARLY_CALL: &str = "early";
/// A line cut sooner than this is not taken up again: something is
/// wrong, and it would go round in circles.
const TOO_SOON: Duration = Duration::from_secs(30);

/// Gemini takes one picture a second at most.
const PICTURE_EVERY: Duration = Duration::from_secs(1);
const SEES_SCREEN: &str =
    "Listening. I can see your screen. Press Stop listening when you are done.";

fn picture_message(jpeg: &[u8]) -> String {
    serde_json::json!({
        "realtimeInput": {
            "video": {
                "data": base64::engine::general_purpose::STANDARD.encode(jpeg),
                "mimeType": "image/jpeg"
            }
        }
    })
    .to_string()
}

/// The screen as Gemini gets it.
#[derive(Default)]
struct Watch {
    newest: Mutex<Option<Vec<u8>>>,
    /// Somebody talked or something was done just now.
    busy: AtomicBool,
}

impl Watch {
    /// How often to look while something goes on.
    const OFTEN: Duration = Duration::from_millis(350);

    fn take(&self) -> Option<Vec<u8>> {
        self.newest.lock().unwrap().take()
    }
}

/// Look at the screen while the session lasts. Only the newest picture
/// waits here, and only when something changed. When the screen turns
/// private or sharing is switched off, a dark picture takes the place
/// of the last one, so Gemini does not go on about the old one.
/// While nobody talks it does not look at all: the pictures would use
/// up the free limit for nothing.
fn watch_screen(adapter: &Arc<dyn CoreAdapter>) -> Arc<Watch> {
    let newest = Arc::new(Watch { busy: AtomicBool::new(true), ..Default::default() });
    let (adapter, session) = (adapter.clone(), Arc::downgrade(&newest));
    std::thread::spawn(move || {
        let mut last: Option<ScreenPrint> = None;
        while let Some(watch) = session.upgrade() {
            let busy = watch.busy.load(Ordering::SeqCst);
            drop(watch);
            if !busy {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            let began = Instant::now();
            let send = match adapter.live_picture() {
                Some(picture) => {
                    let print = ScreenPrint::new(&picture);
                    let changed = last.as_ref().is_none_or(|last| print.changed_since(last));
                    changed.then(|| {
                        last = Some(print);
                        picture.bytes
                    })
                }
                None => last
                    .take()
                    .and_then(|_| masked_placeholder(320, 180, "jpeg", 70).ok()),
            };
            if let (Some(picture), Some(watch)) = (send, session.upgrade()) {
                *watch.newest.lock().unwrap() = Some(picture);
            }
            // At most half of the time goes into looking.
            std::thread::sleep(Watch::OFTEN.saturating_sub(began.elapsed()).max(began.elapsed()));
        }
    });
    newest
}

/// The screen after a tool, as soon as it holds still. Waiting a fixed
/// time is too long for a menu and too short for a new window.
fn picture_after(adapter: &Arc<dyn CoreAdapter>, tool: &str) -> Option<Vec<u8>> {
    let (least, most) = if matches!(tool, "open_app" | "open_folder" | "open_url") {
        (Duration::from_millis(500), Duration::from_millis(2_500))
    } else {
        (Duration::from_millis(200), Duration::from_millis(1_200))
    };
    let began = Instant::now();
    std::thread::sleep(least);
    let mut picture = adapter.live_picture()?;
    let mut print = ScreenPrint::new(&picture);
    while began.elapsed() < most {
        std::thread::sleep(Duration::from_millis(120));
        let next = adapter.live_picture()?;
        let now = ScreenPrint::new(&next);
        let still = !now.changed_since(&print);
        (picture, print) = (next, now);
        if still {
            break;
        }
    }
    Some(picture.bytes)
}

/// The microphone was closed; Gemini answers what it has.
const AUDIO_STREAM_END: &str = r#"{"realtimeInput":{"audioStreamEnd":true}}"#;

/// "stop" said while a job runs. Only a whole short utterance counts,
/// so "stop the music" is still a request of its own.
pub fn spoken_stop(text: &str) -> bool {
    let cleaned = text
        .trim()
        .trim_matches(|c: char| ".,!?।:;\"'()".contains(c))
        .to_lowercase();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    matches!(
        words.join(" ").as_str(),
        "stop" | "stop it" | "stop that" | "stop now" | "stop please" | "please stop" | "cancel"
            | "cancel it" | "stop stop" | "থামো" | "থামুন" | "থামাও" | "থাক" | "বন্ধ করো"
            | "थामो" | "थामुन" | "बंद करो" | "स्टॉप"
            | "বাদ দাও" | "স্টপ" | "স্টপ করো" | "thamo" | "thamao" | "bondho koro" | "bad dao"
    )
}

/// Run a job on its own thread, so the voice loop keeps hearing.
fn stop_job(adapter: &Arc<dyn CoreAdapter>, on_event: &EventFn) {
    let (adapter, on_event) = (adapter.clone(), on_event.clone());
    std::thread::spawn(move || {
        let said = adapter.stop_current_task().unwrap_or_else(|e| e);
        on_event(LiveEvent::Status(said));
    });
}

fn tool_response_message(id: &str, name: &str, result: &str) -> String {
    let mut response = serde_json::json!({
        "id": id,
        "name": name,
        "response": { "result": result }
    });
    // A longer job runs while Gemini may talk; its result is said next.
    if name == "do_task" {
        response["scheduling"] = "WHEN_IDLE".into();
    }
    serde_json::json!({ "toolResponse": { "functionResponses": [response] } }).to_string()
}

/// Something only Gemini is told, in writing. It answers to it.
fn note_message(note: &str) -> String {
    serde_json::json!({
        "clientContent": { "turns": [{ "role": "user", "parts": [{ "text": note }] }], "turnComplete": true }
    })
    .to_string()
}

#[allow(clippy::too_many_arguments)]
fn run_session(
    api_key: String,
    adapter: Arc<dyn CoreAdapter>,
    use_pc_mic: bool,
    replies: Replies,
    head: Option<Overture>,
    on_event: EventFn,
    stop: Arc<AtomicBool>,
    hold: Arc<HoldToTalk>,
    interrupt: Arc<AtomicBool>,
    phone_rx: Receiver<PhoneAudioFrame>,
    gate: Arc<ConfirmationGate>,
) {
    let finish = |msg: &str| {
        on_event(LiveEvent::Status(msg.to_string()));
        on_event(LiveEvent::State(LiveState::Stopped));
    };

    // Immediate feedback: the click already showed Connecting in the
    // UI; repeat it here so phone sessions see it too.
    on_event(LiveEvent::State(LiveState::Connecting));
    on_event(LiveEvent::Status("Connecting to Gemini Live...".into()));

    // Audio devices first, so a missing mic fails before we count
    // the session against the daily free limit.
    let (mic_tx, mic_rx) = std::sync::mpsc::sync_channel::<audio::MicChunk>(512);
    let audio_io = if use_pc_mic {
        match audio::AudioIo::start(mic_tx) {
            Ok(io) => Some(io),
            Err(e) => {
                finish(&e);
                return;
            }
        }
    } else {
        None
    };

    bump_daily_session_count();

    // Primary model first; one retry on the backup model when the
    // failure points at the model (see the *_suggests_* helpers).
    let mut last_error = String::new();
    let mut early = Early {
        session: None,
        honest: Honest::default(),
        ahead: crate::speech::quick_listener().map(ahead::Ahead::new),
        words: head.map(Overture::take).unwrap_or_default(),
        again: 2,
    };
    let url = live_ws_url(&api_key);
    let models = if main_model_rests() {
        [LIVE_FALLBACK_MODEL, LIVE_MODEL]
    } else {
        [LIVE_MODEL, LIVE_FALLBACK_MODEL]
    };
    for (attempt, model) in models.iter().enumerate() {
        if stop.load(Ordering::SeqCst) {
            finish("Live voice stopped.");
            return;
        }
        let outcome = loop {
            let outcome = run_attempt(
                model, &url, &api_key, &adapter, replies, &on_event, &stop, &hold, &mut early,
                &interrupt, &mic_rx, &phone_rx, &gate, &audio_io,
            );
            match outcome {
                AttemptOutcome::Cut => continue,
                // Google no longer knows the old talk: begin a new one.
                AttemptOutcome::Failed { .. } if early.session.take().is_some() => continue,
                AttemptOutcome::Deaf => {}
                other => break other,
            }
            on_event(LiveEvent::Status("Google did not react. Sending your words again...".into()));
            on_event(LiveEvent::State(LiveState::Thinking));
        };
        match outcome {
            AttemptOutcome::Finished | AttemptOutcome::Deaf | AttemptOutcome::Cut => return,
            AttemptOutcome::Failed {
                message,
                retry_fallback,
            } => {
                last_error = message;
                if attempt == 0 && retry_fallback {
                    if *model == LIVE_MODEL {
                        rest_main_model();
                    }
                    on_event(LiveEvent::Status(format!(
                        "{last_error} Trying the backup model {}...",
                        models[1]
                    )));
                    on_event(LiveEvent::State(LiveState::Connecting));
                    continue;
                }
                break;
            }
        }
    }

    // Live could not start. At the desk, keep voice working with
    // Windows dictation (mic -> text -> execute_goal). Phone
    // sessions have no PC mic here, so they get the real error and
    // a one-tap retry (press Talk/Start again).
    if use_pc_mic {
        // Release the mic so Windows dictation can open it.
        drop(audio_io);
        hold.off.store(true, Ordering::SeqCst);
        hold.let_go.store(false, Ordering::SeqCst);
        on_event(LiveEvent::Status(format!(
            "{last_error} Starting the Windows dictation fallback..."
        )));
        match run_dictation_fallback(&adapter, &gate, &on_event, &stop) {
            Ok(()) => return,
            Err(dictation_error) => {
                finish(&format!(
                    "{last_error} The dictation fallback also could not run: \
                     {dictation_error} Press Talk to try Gemini Live again."
                ));
                return;
            }
        }
    }
    finish(&last_error);
}

/// How one Live attempt ended. `Failed` means the session never
/// became ready (connect/setup), so a backup model or the dictation
/// fallback may still save voice. `Finished` already emitted its
/// final status + Stopped state.
enum AttemptOutcome {
    Finished,
    /// Ready, but it never reacted to the voice. The words are kept in
    /// `early` for the next connection.
    Deaf,
    /// The line was cut and the talk goes on over a new one.
    Cut,
    Failed {
        message: String,
        retry_fallback: bool,
    },
}

#[allow(clippy::too_many_arguments)]
fn run_attempt(
    model: &str,
    url: &str,
    api_key: &str,
    adapter: &Arc<dyn CoreAdapter>,
    replies: Replies,
    on_event: &EventFn,
    stop: &Arc<AtomicBool>,
    hold: &HoldToTalk,
    early: &mut Early,
    interrupt: &Arc<AtomicBool>,
    mic_rx: &Receiver<audio::MicChunk>,
    phone_rx: &Receiver<PhoneAudioFrame>,
    gate: &Arc<ConfirmationGate>,
    audio_io: &Option<audio::AudioIo>,
) -> AttemptOutcome {
    let finish = |msg: &str| {
        on_event(LiveEvent::Status(msg.to_string()));
        on_event(LiveEvent::State(LiveState::Stopped));
    };

    // Going on after a cut is nothing the user has to know about.
    let goes_on = early.session.is_some();
    if !goes_on {
        on_event(LiveEvent::Status("Connecting to Gemini Live...".into()));
    }
    // Proper client request: IntoClientRequest adds the WebSocket
    // handshake headers (Upgrade, Sec-WebSocket-Key, ...). Auth is
    // the ?key= query parameter, per the official Live API docs.
    use tungstenite::client::IntoClientRequest;
    let request = match url.into_client_request() {
        Ok(r) => r,
        Err(e) => {
            return AttemptOutcome::Failed {
                message: format!(
                    "Could not build the Gemini Live connection: {}. \
                     Press Talk to try again.",
                    redact_key(&e.to_string(), api_key)
                ),
                retry_fallback: false,
            };
        }
    };
    let (mut socket, _resp) = match tungstenite::connect(request) {
        Ok(pair) => pair,
        Err(e) => {
            let retry_fallback = match &e {
                tungstenite::Error::Http(resp) => {
                    http_status_suggests_fallback_model(resp.status().as_u16())
                }
                _ => false,
            };
            return AttemptOutcome::Failed {
                message: format_connect_error(&e, api_key),
                retry_fallback,
            };
        }
    };
    // Short read timeout so we can send mic audio and watch Stop/timer.
    set_read_timeout(&mut socket, Duration::from_millis(30));

    if let Err(e) = socket.send(tungstenite::Message::Text(
        {
            let settings = adapter.settings();
            setup_message(
                model, &settings.live_voice, replies.quiet, &settings.custom_instructions,
                early.session.as_deref(),
            )
            .into()
        },
    )) {
        return AttemptOutcome::Failed {
            message: format!(
                "Gemini Live connected but the setup could not be sent: {}. \
                 Press Talk to try again.",
                redact_key(&e.to_string(), api_key)
            ),
            retry_fallback: false,
        };
    }
    if !goes_on {
        on_event(LiveEvent::Status(
            "Connected. Waiting for Gemini Live to be ready...".into(),
        ));
    }

    let started = Instant::now();
    // The last word or finished job, for closing a forgotten microphone.
    let mut last_talk = Instant::now();
    let mut left_shown = None;
    let mut last_sent = Instant::now();
    // Google said it will hang up: change over at a quiet moment.
    let mut leave_by: Option<Instant> = None;
    let mut ear = Ear::new();
    let mut head_start = HeadStart::default();
    // "Ask me before everything" also means: do not run ahead.
    let runs_ahead = adapter.settings().autonomy_level != "ask-every-action";
    // The answer is heard here or on the phone, and the microphone next
    // to it hears it too.
    let mut own = OwnVoice::new(if audio_io.is_some() { LATE_HERE } else { LATE_ON_PHONE });
    let spoken = !replies.quiet && (replies.on_pc || audio_io.is_none());
    let mut deaf = false;
    // Gemini has begun an answer that is not over.
    let mut answering = false;
    // The rest of this answer is not wanted any more.
    let mut hush = false;
    // This turn answers to SayDesk's own voice.
    let mut echo_turn = false;
    let mut guess: Option<(String, serde_json::Value)> = None;
    // Is there a voice in what waits for the connection?
    // "Hey SayDesk" and what came with it belong to the same sentence.
    let mut early_over = ear.hear(&early.words).ended;
    let mut early_voice = early.words.chunks(3_200).any(|part| audio::level(part) > DeafCheck::VOICE_LEVEL);
    let mut ready = false;
    let mut last_level_sent = Instant::now();
    // Tools run on their own thread, one at a time. The socket
    // loop must keep reading while a tool waits for a Yes/No
    // answer, or the user's spoken "allow" could never arrive
    // (Say-Allow). Extra tool calls queue in order.
    let (tool_tx, tool_rx) = channel::<(String, String, Ran)>();
    let mut typed = TypedOnce::default();
    // Answers of "stop" and "change the job", which run beside it.
    let (now_tx, now_rx) = channel::<(String, String, String)>();
    let mut tool_busy = false;
    let mut tool_queue: std::collections::VecDeque<(String, String, serde_json::Value)> =
        std::collections::VecDeque::new();
    let mut recent_calls = std::collections::VecDeque::<String>::new();
    let mut user_turn_text = String::new();
    // Long jobs in the user's own words, by the id of the call.
    let mut in_full = std::collections::HashMap::<String, String>::new();
    // Hold-to-talk: closed = the key is up, end_sent = Gemini knows.
    let mut closed = false;
    let mut end_sent = false;
    let mut last_news = Instant::now();
    let mut last_sound = Instant::now();
    let mut answered = false;
    let mut heard_words = false;
    // A longer job reports back in a second turn of its own.
    let mut long_job = false;
    let screen = watch_screen(adapter);
    let mut last_picture: Option<Instant> = None;
    let mut told_it_sees = false;
    // Until the first sign that Gemini hears this connection.
    let mut alive = early.again == 0;
    let mut deaf_check = DeafCheck::new();

    loop {
        if interrupt.swap(false, Ordering::SeqCst) {
            own.stops(Instant::now());
            hush = answering;
            if let Some(io) = &audio_io {
                io.clear_playback();
            }
            on_event(LiveEvent::Flush);
            if ready {
                on_event(LiveEvent::State(LiveState::Listening));
            }
        }
        if stop.load(Ordering::SeqCst) {
            gate.answer(false);
            let _ = socket.close(None);
            finish("Live voice stopped.");
            return AttemptOutcome::Finished;
        }
        let elapsed = started.elapsed();
        let talks = own.talks(Instant::now()) || audio_io.as_ref().is_some_and(|io| io.is_playing());
        if tool_busy || talks {
            last_talk = Instant::now();
        }
        let left = STOP_WHEN_QUIET.saturating_sub(last_talk.elapsed());
        if left.is_zero() {
            let _ = socket.close(None);
            finish("Nobody spoke for 10 minutes, so I stopped listening. Press Talk to begin again.");
            return AttemptOutcome::Finished;
        }
        let quiet_now = !tool_busy && tool_queue.is_empty() && !ear.open() && !talks;
        if leave_by.is_some_and(|by| quiet_now || Instant::now() > by) {
            let _ = socket.close(None);
            early.words = ear.rest();
            return AttemptOutcome::Cut;
        }
        screen.busy.store(
            tool_busy || ear.open() || last_talk.elapsed() < Duration::from_secs(20),
            Ordering::SeqCst,
        );
        if ready && last_sent.elapsed() > SIGN_OF_LIFE {
            last_sent = Instant::now();
            let _ = socket.send(tungstenite::Message::Text(audio_message(&[0; 1_600]).into()));
        }
        if !ready && elapsed >= SETUP_TIMEOUT {
            let _ = socket.close(None);
            return AttemptOutcome::Failed {
                message: format!(
                    "Gemini Live did not finish starting within {} seconds \
                     (no setupComplete from model {model}). \
                     Press Talk to try again.",
                    SETUP_TIMEOUT.as_secs()
                ),
                retry_fallback: true,
            };
        }
        let show = (left <= WARN_BEFORE).then(|| left.as_secs());
        if ready && show != left_shown {
            left_shown = show;
            on_event(LiveEvent::TimeLeft(show));
        }

        while let Ok((id, name, result)) = now_rx.try_recv() {
            let _ = socket.send(tungstenite::Message::Text(
                tool_response_message(&id, &name, &result).into(),
            ));
        }
        // Finished tool -> answer Gemini; start the next queued one.
        while let Ok((id, name, ran)) = tool_rx.try_recv() {
            tool_busy = false;
            last_talk = Instant::now();
            typed.after(&name, ran.ok);
            if id == EARLY_CALL {
                if ran.ok {
                    early.honest.helped();
                }
                // Google did not ask for this one yet.
                head_start.finished(ran.ok, &ran.said);
                if let Some(picture) = ran.picture {
                    *screen.newest.lock().unwrap() = Some(picture);
                }
                on_event(LiveEvent::State(if ear.open() { LiveState::Listening } else { LiveState::Thinking }));
                continue;
            }
            early.honest.ends(ran.ok);
            // What the screen looks like now goes before the result, so
            // the next step is chosen on the new picture.
            if let Some(picture) = ran.picture {
                screen.take();
                last_picture = Some(Instant::now());
                let _ = socket
                    .send(tungstenite::Message::Text(picture_message(&picture).into()));
            }
            let result = ran.said;
            let _ = socket.send(tungstenite::Message::Text(
                tool_response_message(&id, &name, &result).into(),
            ));
            // Gemini still has to say how it went.
            answered = false;
            last_news = Instant::now();
            on_event(LiveEvent::State(LiveState::Thinking));
        }
        if !tool_busy {
            let next = tool_queue.pop_front().and_then(|(id, name, args)| {
                let already = head_start
                    .answer(&name, &args)
                    .or_else(|| (!typed.allows(&name, &args)).then(|| ALREADY_TYPED.to_string()));
                let Some(already) = already else { return Some((id, name, args)) };
                let _ = socket.send(tungstenite::Message::Text(
                    tool_response_message(&id, &name, &already).into(),
                ));
                None
            });
            if let Some((id, name, mut args)) = next {
                tool_busy = true;
                if id != EARLY_CALL {
                    early.honest.begins(&name, &args);
                }
                if let Some(goal) = in_full.remove(&id) {
                    args["goal"] = goal.into();
                }
                on_event(LiveEvent::State(LiveState::Working));
                let adapter = adapter.clone();
                let gate = gate.clone();
                let on_event = on_event.clone();
                let tool_tx = tool_tx.clone();
                std::thread::spawn(move || {
                    #[cfg(test)]
                    let asked = args.to_string();
                    let (ok, said) = run_tool(&adapter, &gate, &on_event, &name, args);
                    #[cfg(test)]
                    println!("       {name} {asked} -> {said}");
                    let picture = (ok && changes_screen(&name))
                        .then(|| picture_after(&adapter, &name))
                        .flatten();
                    let _ = tool_tx.send((id, name, Ran { ok, said, picture }));
                });
            }
        }

        // The screen goes before the words about it. Not while SayDesk
        // talks: a picture is large, and the reply would wait behind it.
        if ready && (!talks || ear.open()) && last_picture.is_none_or(|at| at.elapsed() >= PICTURE_EVERY) {
            if let Some(picture) = screen.take() {
                if !told_it_sees && !closed && !goes_on {
                    on_event(LiveEvent::Status(SEES_SCREEN.into()));
                }
                told_it_sees = true;
                last_picture = Some(Instant::now());
                last_sent = Instant::now();
                let _ = socket.send(tungstenite::Message::Text(picture_message(&picture).into()));
            }
        }

        // Send mic + phone audio. What was said before the key came
        // up is still in the queue, so look at the key first.
        let let_go = hold.let_go.load(Ordering::SeqCst);
        if closed && !let_go {
            (closed, end_sent) = (false, false);
            // The next words count, not the rest of the answer.
            if let Some(io) = &audio_io {
                io.clear_playback();
            }
            own.stops(Instant::now());
            hush = answering;
            on_event(LiveEvent::State(if ready {
                LiveState::Listening
            } else {
                LiveState::Connecting
            }));
        }
        let mut outgoing = Vec::new();
        let (mut began, mut ended) = (false, false);
        let mut chunks: Vec<Vec<i16>> = mic_rx.try_iter().filter(|_| !closed).collect();
        chunks.extend(phone_rx.try_iter().map(|frame| audio::resample(&frame.pcm16, frame.sample_rate, 16_000)));
        for mut chunk in chunks {
            if last_level_sent.elapsed() > Duration::from_millis(80) {
                last_level_sent = Instant::now();
                on_event(LiveEvent::Level(audio::level(&chunk)));
            }
            // While SayDesk talks nothing goes to Gemini but the voice
            // of somebody who talks over it.
            let now = Instant::now();
            if own.talks(now) || audio_io.as_ref().is_some_and(|io| io.is_playing()) {
                match own.over(&chunk, now) {
                    Some(voice) => {
                        own.stops(now);
                        hush = answering;
                        deaf = false;
                        if let Some(io) = &audio_io {
                            io.clear_playback();
                        }
                        on_event(LiveEvent::Flush);
                        on_event(LiveEvent::State(LiveState::Listening));
                        chunk = voice;
                    }
                    None => {
                        deaf = true;
                        chunk.fill(0);
                    }
                }
            } else if std::mem::take(&mut deaf) {
                let mut voice = own.rest(now);
                voice.append(&mut chunk);
                chunk = voice;
            }
            let key_down = !closed && crate::hotkey::is_down();
            ear.wait_for(pause_for(ear.spoken(), &user_turn_text, key_down));
            let heard = ear.hear(&chunk);
            if ready {
                outgoing.extend(heard.send);
                (began, ended) = (began || heard.began, heard.ended);
            } else {
                early_voice |= heard.began;
                early_over = heard.ended || (early_over && !heard.began);
                keep_early(&mut early.words, &chunk);
            }
        }
        if let Some(ahead) = &mut early.ahead {
            if began {
                ahead.begin();
                guess = None;
            }
            if runs_ahead && ear.open() && !head_start.busy() {
                ahead.hear(&outgoing);
                let step = ahead
                    .words()
                    .filter(|_| !tool_busy && tool_queue.is_empty() && !gate.is_waiting())
                    .and_then(|said| early::first_step(&said, true));
                // A small model makes words of anything, but seldom the
                // same ones twice.
                if let Some(step) = step {
                    if guess.as_ref() == Some(&step) && head_start.begin(&step) {
                        tool_queue.push_back((EARLY_CALL.into(), step.0, step.1));
                    } else {
                        guess = Some(step);
                    }
                }
            }
        }
        if began {
            // "This" means what is on the screen now.
            last_picture = None;
            last_talk = Instant::now();
        }
        if let_go && !closed && ready {
            outgoing.extend(ear.rest());
        }
        if began || (let_go && !closed && !outgoing.is_empty() && !ear.open()) {
            early.honest.voice(answering);
        } else if !outgoing.is_empty() && ear.quiet_for() < SHORT_QUIET {
            early.honest.goes_on(answering);
        }
        if !alive && ready && deaf_check.is_deaf() {
            early.again -= 1;
            early.words = std::mem::take(&mut deaf_check.sent);
            keep_early(&mut early.words, &outgoing);
            let _ = socket.close(None);
            return AttemptOutcome::Deaf;
        }
        for part in outgoing.chunks(3_200) {
            if !alive {
                deaf_check.sent(part);
            }
            if let Err(e) =
                socket.send(tungstenite::Message::Text(audio_message(part).into()))
            {
                if early.session.is_some() && started.elapsed() > TOO_SOON {
                    early.words = part.to_vec();
                    return AttemptOutcome::Cut;
                }
                finish(&format!(
                    "Live voice connection ended while sending audio: {}. \
                     Press Talk to try again.",
                    redact_key(&e.to_string(), api_key)
                ));
                return AttemptOutcome::Finished;
            }
        }
        if !outgoing.is_empty() {
            last_sent = Instant::now();
        }
        // The words so far may already say what to open, or be a whole
        // command: then there is nothing to wait for.
        let short_quiet = ear.open() && ear.quiet_for() >= SHORT_QUIET;
        if ready && !user_turn_text.is_empty() && !gate.is_waiting() {
            if runs_ahead && !tool_busy && tool_queue.is_empty() {
                let step = early::first_step(&user_turn_text, !short_quiet && ear.open())
                    .filter(|step| head_start.begin(step));
                if let Some((name, args)) = step {
                    tool_queue.push_back((EARLY_CALL.into(), name, args));
                }
            }
            if short_quiet && !let_go && !crate::hotkey::is_down() && early::complete(&user_turn_text) {
                ear.close();
                ended = true;
                on_event(LiveEvent::State(LiveState::Thinking));
            }
        }
        if ended && !closed {
            let _ = socket.send(tungstenite::Message::Text(AUDIO_STREAM_END.into()));
        }
        if let_go && !closed {
            closed = true;
            ear.close();
            on_event(LiveEvent::Level(0.0));
            if ready {
                on_event(LiveEvent::State(LiveState::Thinking));
            }
        }
        if closed && ready && !end_sent {
            end_sent = true;
            answered = false;
            last_news = Instant::now();
            let _ = socket.send(tungstenite::Message::Text(AUDIO_STREAM_END.into()));
        }
        if end_sent {
            if audio_io.as_ref().is_some_and(|io| io.is_playing()) {
                last_sound = Instant::now();
            }
            let quiet = !tool_busy
                && tool_queue.is_empty()
                && last_sound.elapsed() > Duration::from_millis(400);
            let wait = match (answered, heard_words) {
                (true, _) if long_job => Duration::from_secs(3),
                (true, _) => Duration::from_millis(400),
                (false, true) => ANSWER_WAIT,
                (false, false) => NO_WORDS_WAIT,
            };
            if quiet && last_news.elapsed() > wait {
                let _ = socket.close(None);
                finish(match (answered, heard_words) {
                    (true, _) => "Done.",
                    (false, true) => "Gemini did not answer. Please say it again.",
                    (false, false) => "I did not hear any words. Hold the key while you speak.",
                });
                return AttemptOutcome::Finished;
            }
        }

        // Read one server message (30 ms timeout).
        match socket.read() {
            // Gemini sends its JSON in binary frames.
            Ok(
                message @ (tungstenite::Message::Text(_) | tungstenite::Message::Binary(_)),
            ) => {
                let Ok(msg) = serde_json::from_slice::<serde_json::Value>(&message.into_data())
                else {
                    continue;
                };
                if msg.get("setupComplete").is_some() {
                    ready = true;
                    if !goes_on {
                        on_event(LiveEvent::Ready);
                    }
                    if let Some(picture) = screen.take() {
                        told_it_sees = true;
                        last_picture = Some(Instant::now());
                        let _ = socket
                            .send(tungstenite::Message::Text(picture_message(&picture).into()));
                    }
                    // Then what the user already said. All of it was
                    // kept, so nothing from before is sent twice.
                    // With the key held it is meant for SayDesk, clear or not.
                    if early_voice || closed {
                        let _ = ear.rest();
                        early.honest.voice(false);
                    } else {
                        // Somebody may just be beginning: the ear still has
                        // that and sends it when it is sure.
                        early.words.clear();
                    }
                    for part in std::mem::take(&mut early.words).chunks(3_200) {
                        deaf_check.sent(part);
                        if socket
                            .send(tungstenite::Message::Text(audio_message(part).into()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    // A short command may be over before Gemini is there.
                    if early_over && !closed {
                        let _ = socket.send(tungstenite::Message::Text(AUDIO_STREAM_END.into()));
                    }
                    if closed {
                        on_event(LiveEvent::Status("One moment.".into()));
                        on_event(LiveEvent::State(LiveState::Thinking));
                    } else if !goes_on {
                        on_event(LiveEvent::Status(if last_picture.is_some() {
                            SEES_SCREEN.into()
                        } else {
                            "Listening. Speak now. Press Stop listening when you are done.".into()
                        }));
                        on_event(LiveEvent::State(LiveState::Listening));
                    }
                    continue;
                }
                if let Some(err) = msg.get("error") {
                    let detail = crate::providers::provider_message_from_body(
                        &err.to_string(),
                    );
                    let detail = if detail.trim().is_empty() {
                        redact_key(&err.to_string(), api_key)
                    } else {
                        redact_key(&detail, api_key)
                    };
                    let _ = socket.close(None);
                    if ready {
                        finish(&format!(
                            "Gemini Live error: {detail} \
                             Press Talk to begin again."
                        ));
                        return AttemptOutcome::Finished;
                    }
                    let lower = detail.to_ascii_lowercase();
                    return AttemptOutcome::Failed {
                        message: format!(
                            "Gemini Live error before it was ready: {detail} \
                             Press Talk to try again."
                        ),
                        retry_fallback: lower.contains("model")
                            || lower.contains("not found"),
                    };
                }
                if let Some(update) = msg.get("sessionResumptionUpdate") {
                    if let (Some(true), Some(handle)) =
                        (update["resumable"].as_bool(), update["newHandle"].as_str())
                    {
                        early.session = Some(handle.to_string());
                    }
                    continue;
                }
                if let Some(going) = msg.get("goAway") {
                    if ready && early.session.is_some() {
                        // "57s", or longer: a little before that.
                        let left = going["timeLeft"].as_str()
                            .and_then(|t| t.trim_end_matches('s').parse::<f64>().ok())
                            .unwrap_or(5.0);
                        leave_by = Some(Instant::now() + Duration::from_secs_f64((left - 4.0).clamp(0.0, 600.0)));
                        continue;
                    }
                    let _ = socket.close(None);
                    if ready {
                        finish(
                            "Gemini ended this session. Press Talk to begin again.",
                        );
                        return AttemptOutcome::Finished;
                    }
                    return AttemptOutcome::Failed {
                        message: "Gemini Live asked to disconnect before it was ready \
                                  (goAway). Press Talk to try again."
                            .into(),
                        retry_fallback: true,
                    };
                }
                last_news = Instant::now();
                if !alive {
                    alive = true;
                    deaf_check = DeafCheck::new();
                }
                // The user talked over it: what has not begun is not wanted.
                if let Some(ids) = msg["toolCallCancellation"]["ids"].as_array() {
                    tool_queue.retain(|(id, ..)| !ids.iter().any(|gone| gone == id.as_str()));
                    continue;
                }
                if let Some(calls) = msg["toolCall"]["functionCalls"].as_array() {
                    heard_words = true;
                    for call in calls {
                        let id = call["id"].as_str().unwrap_or("").to_string();
                        let name = call["name"].as_str().unwrap_or("").to_string();
                        let args = call["args"].clone();
                        if !accept_call(&mut recent_calls, &id) { continue; }
                        if matches!(name.as_str(), "stop" | "redirect_task") {
                            for (pending, tool, _) in tool_queue.drain(..) {
                                let _ = socket.send(tungstenite::Message::Text(
                                    tool_response_message(&pending, &tool, "Cancelled by the user's updated instruction.").into(),
                                ));
                            }
                        }
                        let waiting = tool_queue.iter().map(|(id, name, args)| (id != EARLY_CALL, name, args));
                        if let Some(no) = early.honest.refuses(&name, &args, waiting) {
                            let _ = socket.send(tungstenite::Message::Text(
                                tool_response_message(&id, &name, no).into(),
                            ));
                            continue;
                        }
                        if tool_queue.len() >= 32 {
                            let _ = socket.send(tungstenite::Message::Text(
                                tool_response_message(&id, &name, "Queue full. Ask the user to review one complete task.").into(),
                            ));
                            continue;
                        }
                        if tool_busy && matches!(name.as_str(), "stop" | "redirect_task") {
                            // These are about the job that runs now;
                            // waiting for its end would miss the point.
                            if name == "stop" {
                                tool_queue.clear();
                            }
                            let (adapter, gate) = (adapter.clone(), gate.clone());
                            let (on_event, now_tx) = (on_event.clone(), now_tx.clone());
                            std::thread::spawn(move || {
                                let (_, result) = run_tool(&adapter, &gate, &on_event, &name, args);
                                let _ = now_tx.send((id, name, result));
                            });
                            continue;
                        }
                        long_job |= name == "do_task";
                        if name == "do_task" {
                            let goal = args["goal"].as_str().unwrap_or_default();
                            in_full.insert(id.clone(), early::in_full(goal, &user_turn_text));
                        }
                        tool_queue.push_back((id, name, args));
                    }
                    continue;
                }
                let content = &msg["serverContent"];
                let mut note = None;
                if let Some(t) = content["inputTranscription"]["text"].as_str() {
                    if !t.trim().is_empty() {
                        heard_words = true;
                        answered = false;
                        last_talk = Instant::now();
                        typed.user_spoke();
                        user_turn_text.push_str(t);
                        early.honest.hears(t);
                        if !gate.is_waiting() && early.honest.hears_itself() {
                            early.honest.was_echo();
                            echo_turn = true;
                            user_turn_text.clear();
                            own.stops(Instant::now());
                            if let Some(io) = &audio_io {
                                io.clear_playback();
                            }
                            on_event(LiveEvent::Flush);
                            continue;
                        }
                        // Say-Allow: while a Yes/No question is
                        // waiting (live housekeeping gate, or the
                        // brain loop's desk/phone confirm), a short
                        // spoken answer counts, same as tapping
                        // Yes/No. Clicking still works; silence
                        // still times out to No.
                        let confirm_waiting = gate.is_waiting()
                            || adapter.status().confirm_prompt.is_some();
                        if confirm_waiting {
                            let answer = voice_confirm_answer(&user_turn_text)
                                .or_else(|| voice_confirm_answer(t));
                            if let Some(yes) = answer {
                                if gate.is_waiting() {
                                    gate.answer(yes);
                                } else {
                                    adapter.answer_confirmation(yes);
                                }
                                user_turn_text.clear();
                                on_event(LiveEvent::Status(if yes {
                                    "You said yes.".into()
                                } else {
                                    "You said no.".into()
                                }));
                            }
                        }
                        if tool_busy
                            && !confirm_waiting
                            && (spoken_stop(&user_turn_text) || spoken_stop(t))
                        {
                            tool_queue.clear();
                            user_turn_text.clear();
                            stop_job(adapter, on_event);
                        }
                        on_event(LiveEvent::UserText(t.to_string()));
                        if !tool_busy {
                            on_event(LiveEvent::State(LiveState::Thinking));
                        }
                    }
                }
                if let Some(t) = content["outputTranscription"]["text"].as_str() {
                    answering = true;
                    if !t.trim().is_empty() && !hush && !echo_turn {
                        on_event(LiveEvent::AssistantText(t.to_string()));
                        note = early.honest.says(t);
                    }
                }
                if content["interrupted"].as_bool() == Some(true) {
                    typed.turn_over();
                    hush = false;
                    own.stops(Instant::now());
                    if let Some(io) = &audio_io {
                        io.clear_playback();
                    }
                    on_event(LiveEvent::Flush);
                    on_event(LiveEvent::State(if closed {
                        LiveState::Thinking
                    } else {
                        LiveState::Listening
                    }));
                }
                if let Some(note) = note {
                    // Nobody has to hear what is not true.
                    hush = true;
                    own.stops(Instant::now());
                    if let Some(io) = &audio_io {
                        io.clear_playback();
                    }
                    on_event(LiveEvent::Flush);
                    let _ = socket.send(tungstenite::Message::Text(note_message(note).into()));
                }
                if let Some(parts) = content["modelTurn"]["parts"].as_array() {
                    answering = true;
                    for part in parts {
                        // Quiet: the same words are on the screen.
                        if replies.quiet || hush || echo_turn {
                            continue;
                        }
                        if let Some(data) = part["inlineData"]["data"].as_str() {
                            if let Ok(bytes) =
                                base64::engine::general_purpose::STANDARD.decode(data)
                            {
                                let pcm: Vec<i16> = bytes
                                    .chunks_exact(2)
                                    .map(|c| i16::from_le_bytes([c[0], c[1]]))
                                    .collect();
                                on_event(LiveEvent::State(LiveState::Speaking));
                                on_event(LiveEvent::Level(audio::level(&pcm)));
                                on_event(LiveEvent::ReplyAudio(pcm.clone()));
                                // Settings: "Speak replies on this PC".
                                // Phone sessions pass false: the reply
                                // plays on the phone, not both places.
                                if spoken {
                                    own.says(&pcm, Instant::now());
                                }
                                if replies.on_pc {
                                    if let Some(io) = &audio_io {
                                        io.play(&pcm);
                                    }
                                }
                            }
                        }
                    }
                }
                if content["generationComplete"].as_bool() == Some(true) {
                    hush = false;
                    if let Some(io) = &audio_io {
                        io.whole_reply();
                    }
                }
                if content["turnComplete"].as_bool() == Some(true) {
                    (answering, hush, echo_turn) = (false, false, false);
                    if let Some(io) = &audio_io {
                        io.whole_reply();
                    }
                    // It only takes a breath and works on.
                    let works = content["interactionStatus"].as_str().is_some_and(|s| s.contains("IN_PROGRESS"));
                    if let Some(note) = early.honest.turn_over(works) {
                        last_news = Instant::now();
                        let _ = socket.send(tungstenite::Message::Text(note_message(note).into()));
                        continue;
                    }
                    typed.turn_over();
                    user_turn_text.clear();
                    head_start.next_sentence();
                    answered = true;
                    if !tool_busy && !closed {
                        on_event(LiveEvent::State(LiveState::Listening));
                    }
                }
            }
            Ok(tungstenite::Message::Ping(data)) => {
                let _ = socket.send(tungstenite::Message::Pong(data));
            }
            Ok(tungstenite::Message::Close(frame)) => {
                let (code, reason) = match &frame {
                    Some(f) => (Some(u16::from(f.code)), f.reason.to_string()),
                    None => (None, String::new()),
                };
                if ready && early.session.is_some() && started.elapsed() > TOO_SOON {
                    return AttemptOutcome::Cut;
                }
                if ready {
                    finish(&format_close_error(code, &reason, false, api_key));
                    return AttemptOutcome::Finished;
                }
                return AttemptOutcome::Failed {
                    message: format_close_error(code, &reason, true, api_key),
                    retry_fallback: code
                        .map(close_code_suggests_fallback_model)
                        .unwrap_or(false),
                };
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => {
                if stop.load(Ordering::SeqCst) {
                    finish("Live voice stopped.");
                    return AttemptOutcome::Finished;
                }
                if !ready {
                    return AttemptOutcome::Failed {
                        message: format_connect_error(&e, api_key),
                        retry_fallback: false,
                    };
                }
                if early.session.is_some() && started.elapsed() > TOO_SOON {
                    return AttemptOutcome::Cut;
                }
                finish(&format!(
                    "Live voice connection ended: {}. \
                     Press Talk to try again.",
                    redact_key(&e.to_string(), api_key)
                ));
                return AttemptOutcome::Finished;
            }
        }
    }
}

/// Parse one line from the dictation helper:
/// `TEXT<TAB>0.87<TAB>open chrome` -> (confidence, text).
/// Anything else (including the READY line) returns None.
pub fn parse_dictation_line(line: &str) -> Option<(f32, String)> {
    let mut parts = line.trim_end_matches(['\r', '\n']).splitn(3, '\t');
    if parts.next()? != "TEXT" {
        return None;
    }
    let confidence: f32 = parts.next()?.trim().parse().ok()?;
    let text = parts.next()?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some((confidence, text))
}

/// PowerShell helper: Windows System.Speech dictation on the
/// default mic, one `TEXT` line per utterance on stdout. Ships
/// with Windows (.NET Framework + Windows PowerShell 5.1); needs a
/// speech recognition language installed (en-US on most PCs).
#[cfg(windows)]
fn dictation_script() -> &'static str {
    r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
[Console]::Out.AutoFlush = $true
Add-Type -AssemblyName System.Speech
$engine = New-Object System.Speech.Recognition.SpeechRecognitionEngine
$engine.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
$engine.SetInputToDefaultAudioDevice()
$engine.InitialSilenceTimeout = [TimeSpan]::FromSeconds(10)
$engine.BabbleTimeout = [TimeSpan]::FromSeconds(2)
$engine.EndSilenceTimeout = [TimeSpan]::FromMilliseconds(800)
[Console]::WriteLine('READY')
while ($true) {
  $r = $engine.Recognize()
  if ($null -ne $r -and $r.Text) {
    $conf = $r.Confidence.ToString('0.00', [System.Globalization.CultureInfo]::InvariantCulture)
    [Console]::WriteLine("TEXT`t$conf`t$($r.Text)")
  }
}"#
}

/// Desk fallback when Gemini Live cannot start: continuous
/// Windows dictation, each utterance run through the same goal
/// path as a typed command. Runs until Stop (or the spoken words
/// "stop listening"). Err only when dictation itself cannot run;
/// the caller then shows both real errors.
fn run_dictation_fallback(
    adapter: &Arc<dyn CoreAdapter>,
    gate: &Arc<ConfirmationGate>,
    on_event: &EventFn,
    stop: &Arc<AtomicBool>,
) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (adapter, gate, on_event, stop);
        Err("Windows dictation works in the Windows app only.".into())
    }
    #[cfg(windows)]
    {
        use std::io::{BufRead, BufReader, Read};
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                dictation_script(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("could not start Windows dictation ({e})"))?;

        let (line_tx, line_rx) = channel::<String>();
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    match line {
                        Ok(l) => {
                            if line_tx.send(l).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
        }
        let stderr_text = Arc::new(Mutex::new(String::new()));
        if let Some(mut stderr) = child.stderr.take() {
            let sink = stderr_text.clone();
            std::thread::spawn(move || {
                let mut buf = String::new();
                let _ = stderr.read_to_string(&mut buf);
                let mut guard = sink.lock().unwrap();
                *guard = buf.chars().take(400).collect();
            });
        }

        let finish = |msg: &str| {
            on_event(LiveEvent::Status(msg.to_string()));
            on_event(LiveEvent::State(LiveState::Stopped));
        };
        let ready_deadline = Instant::now() + Duration::from_secs(20);
        let mut ready = false;
        // The job runs beside this loop, so "stop" and "yes" are heard
        // while it works.
        let (done_tx, done_rx) = channel::<String>();
        let mut busy = false;
        loop {
            while let Ok(result) = done_rx.try_recv() {
                busy = false;
                on_event(LiveEvent::AssistantText(result));
                on_event(LiveEvent::Status(
                    "Listening (dictation fallback). Speak a command, or \
                     press Stop listening."
                        .into(),
                ));
                on_event(LiveEvent::State(LiveState::Listening));
            }
            if stop.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                finish("Voice stopped.");
                return Ok(());
            }
            match line_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(line) if line.trim() == "READY" => {
                    ready = true;
                    on_event(LiveEvent::Status(
                        "Voice fallback is on: Windows dictation is listening. \
                         Speak a command, say \"stop listening\", or press \
                         Stop listening."
                            .into(),
                    ));
                    on_event(LiveEvent::State(LiveState::Listening));
                }
                Ok(line) => {
                    let Some((confidence, text)) = parse_dictation_line(&line) else {
                        continue;
                    };
                    if confidence < 0.35 {
                        on_event(LiveEvent::Status(
                            "I did not catch that clearly. Please say it again.".into(),
                        ));
                        continue;
                    }
                    if text.trim().eq_ignore_ascii_case("stop listening") {
                        let _ = child.kill();
                        let _ = child.wait();
                        finish("Voice stopped.");
                        return Ok(());
                    }
                    on_event(LiveEvent::UserText(text.clone()));
                    // Say-Allow works in fallback mode too.
                    let confirm_waiting =
                        gate.is_waiting() || adapter.status().confirm_prompt.is_some();
                    if confirm_waiting {
                        if let Some(yes) = voice_confirm_answer(&text) {
                            if gate.is_waiting() {
                                gate.answer(yes);
                            } else {
                                adapter.answer_confirmation(yes);
                            }
                            on_event(LiveEvent::Status(if yes {
                                "You said yes.".into()
                            } else {
                                "You said no.".into()
                            }));
                            continue;
                        }
                    }
                    if busy {
                        if spoken_stop(&text) {
                            stop_job(adapter, on_event);
                        } else if adapter.brain_redirect(&text) {
                            on_event(LiveEvent::Status(format!("OK, changing to: {text}")));
                        } else {
                            on_event(LiveEvent::Status(
                                "Still busy with the last command. Say \"stop\" to end it."
                                    .into(),
                            ));
                        }
                        continue;
                    }
                    busy = true;
                    on_event(LiveEvent::State(LiveState::Working));
                    let (adapter, done_tx) = (adapter.clone(), done_tx.clone());
                    std::thread::spawn(move || {
                        let result = adapter
                            .execute_goal_from(&text, GoalSourceKind::DeskVoice)
                            .unwrap_or_else(|e| e);
                        let _ = done_tx.send(result);
                    });
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !ready && Instant::now() >= ready_deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(
                            "Windows dictation did not start within 20 seconds. \
                             Check that a speech recognition language is installed \
                             (Windows Settings > Time & language > Speech)."
                                .into(),
                        );
                    }
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            // Give the stderr reader a moment to land.
                            std::thread::sleep(Duration::from_millis(150));
                            let detail = stderr_text.lock().unwrap().trim().to_string();
                            return Err(if detail.is_empty() {
                                format!(
                                    "Windows dictation stopped ({status}). Check that \
                                     a speech recognition language is installed \
                                     (Windows Settings > Time & language > Speech)."
                                )
                            } else {
                                format!("Windows dictation stopped ({status}): {detail}")
                            });
                        }
                        Ok(None) => {}
                        Err(e) => return Err(format!("Windows dictation failed ({e})")),
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let detail = stderr_text.lock().unwrap().trim().to_string();
                    return Err(if detail.is_empty() {
                        "Windows dictation stopped without a message.".into()
                    } else {
                        format!("Windows dictation stopped: {detail}")
                    });
                }
            }
        }
    }
}

fn accept_call(ids: &mut std::collections::VecDeque<String>, id: &str) -> bool {
    if id.is_empty() { return true; }
    if ids.iter().any(|previous| previous == id) { return false; }
    if ids.len() >= 256 { ids.pop_front(); }
    ids.push_back(id.to_owned());
    true
}

#[test]
fn repeated_live_call_does_not_repeat_side_effects() {
    let mut ids = std::collections::VecDeque::new();
    assert!(accept_call(&mut ids, "first"));
    assert!(accept_call(&mut ids, "second"));
    assert!(!accept_call(&mut ids, "first"));
    for i in 0..300 { assert!(accept_call(&mut ids, &format!("step-{i}"))); }
    assert_eq!(ids.len(), 256);
}

fn run_tool(
    adapter: &Arc<dyn CoreAdapter>,
    gate: &Arc<ConfirmationGate>,
    on_event: &EventFn,
    name: &str,
    args: serde_json::Value,
) -> (bool, String) {
    if name == "draw" {
        return match adapter.draw(&args["marks"]) {
            Ok(said) => (true, said),
            Err(said) => (false, said),
        };
    }
    if name == "do_task" {
        // Multi-step job: same brain loop as typed desk goals and
        // phone commands. The phone-tagged adapter rewrites the
        // source to Phone; at the desk this is DeskVoice.
        let goal = args["goal"].as_str().unwrap_or("").trim().to_string();
        if goal.is_empty() {
            return (false, "Please say the whole job again.".into());
        }
        return match adapter.execute_goal_from(&goal, GoalSourceKind::DeskVoice) {
            Ok(said) => (true, with_offer(adapter, said)),
            Err(said) => (false, said),
        };
    }
    let (name, args) = tools::as_command(name, args);
    let said = in_words(&name, &args);
    let outcome = adapter.dispatch_command(CommandRequest {
        name,
        args,
        source: "voice".into(),
    });
    let outcome = match outcome {
        CommandOutcome::NeedsConfirmation { id, prompt } => {
            on_event(LiveEvent::ConfirmationNeeded { prompt });
            let approved = gate.ask(Duration::from_secs(60));
            on_event(LiveEvent::ConfirmationDone);
            adapter.confirm_command(&id, approved)
        }
        other => other,
    };
    let ok = matches!(outcome, CommandOutcome::Done { .. });
    match said.filter(|_| ok) {
        Some(said) => {
            adapter.remember_command(&said);
            (ok, with_offer(adapter, outcome.message().to_string()))
        }
        None => (ok, outcome.message().to_string()),
    }
}

/// The tools that are a job of their own, as the user would say them.
fn in_words(name: &str, args: &serde_json::Value) -> Option<String> {
    let of = |key: &str| args[key].as_str().map(str::trim).filter(|v| !v.is_empty());
    match name {
        "open_app" => of("name").map(|v| format!("open {v}")),
        "open_url" => of("url").map(|v| format!("open {v}")),
        "web_search" | "google_search" | "youtube_search" => of("query").map(|v| format!("search {v}")),
        "draw_picture" => of("what").map(|v| format!("draw {v}")),
        _ => None,
    }
}

fn with_offer(adapter: &Arc<dyn CoreAdapter>, said: String) -> String {
    match adapter.offers().first() {
        Some(next) => format!(
            "{said}\n(After this the user often wants: \"{next}\". If their request is finished, ask in a few words \
             whether you should do that. Do it only after they say yes.)"
        ),
        None => said,
    }
}

/// How a command went, and the screen after it.
struct Ran {
    ok: bool,
    said: String,
    picture: Option<Vec<u8>>,
}

fn changes_screen(tool: &str) -> bool {
    !matches!(
        tool,
        "volume" | "system_info" | "stop" | "redirect_task" | "lock" | "sleep" | "draw" | "send_file" | "list_screen" | "saydesk_off"
    )
}

const ALREADY_TYPED: &str = "Not typed: the text the user asked for is already there. \
    Do not type anything more until the user says new words. Tell them it is done.";

/// Text is written once for what the user said. Left alone, the AI
/// sometimes types a second text of its own right after the first.
#[derive(Default)]
struct TypedOnce {
    done: bool,
    turn_over: bool,
}

impl TypedOnce {
    fn allows(&self, tool: &str, args: &serde_json::Value) -> bool {
        // Another box is another text, as in a form.
        tool != "type_text" || !self.done || args["into"].as_str().is_some_and(|b| !b.trim().is_empty())
    }
    fn after(&mut self, tool: &str, ok: bool) {
        if tool == "type_text" {
            (self.done, self.turn_over) = (self.done || ok, false);
        } else if ok {
            // The cursor may be somewhere else now.
            self.done = false;
        }
    }
    fn turn_over(&mut self) {
        self.turn_over = true;
    }
    /// The written form of the user's words can come late, after the
    /// typing they asked for. Only words of the next turn count.
    fn user_spoke(&mut self) {
        if self.turn_over {
            (self.done, self.turn_over) = (false, false);
        }
    }
}

fn set_read_timeout(
    socket: &mut tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>,
    timeout: Duration,
) {
    match socket.get_mut() {
        tungstenite::stream::MaybeTlsStream::Plain(stream) => {
            let _ = stream.set_read_timeout(Some(timeout));
        }
        tungstenite::stream::MaybeTlsStream::Rustls(stream) => {
            let _ = stream.sock.set_read_timeout(Some(timeout));
        }
        _ => {}
    }
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn main_model_file() -> std::path::PathBuf {
    app_data_dir().join("live-main-model-rests.txt")
}

fn main_model_rests() -> bool {
    std::fs::read_to_string(main_model_file())
        .ok()
        .and_then(|t| t.trim().parse::<u64>().ok())
        .is_some_and(|until| {
            let now = now_seconds();
            // A clock that was set back must not make it rest for long.
            now < until && until - now <= MAIN_MODEL_REST
        })
}

fn rest_main_model() {
    let _ = std::fs::create_dir_all(app_data_dir());
    let _ = std::fs::write(main_model_file(), (now_seconds() + MAIN_MODEL_REST).to_string());
}

/// Count live sessions per day in a small non-secret file.
/// Returns today's count including this session.
fn bump_daily_session_count() -> u32 {
    let dir = app_data_dir();
    let path = dir.join("live-usage.json");
    let today = now_seconds() / 86_400;
    let mut count = 1u32;
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if v["day"].as_u64() == Some(today) {
                count = v["sessions"].as_u64().unwrap_or(0) as u32 + 1;
            }
        }
    }
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        &path,
        serde_json::json!({ "day": today, "sessions": count }).to_string(),
    );
    count
}

pub fn app_data_dir() -> std::path::PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return std::path::PathBuf::from(appdata).join("RemotePcAgent");
    }
    if let Ok(home) = std::env::var("HOME") {
        return std::path::PathBuf::from(home).join(".config").join("remote-pc-agent");
    }
    std::path::PathBuf::from(".")
}

#[cfg(test)]
mod tests {
    use super::{
        close_code_suggests_fallback_model, format_close_error, format_connect_error,
        format_transport_error, http_status_suggests_fallback_model, live_ws_url,
        parse_dictation_line, percent_encode_query_value, redact_key, setup_message,
        voice_confirm_answer, LIVE_FALLBACK_MODEL, LIVE_MODEL, LIVE_WS_URL,
    };

    const KEY: &str = "AIzaSyDUMMYKEY1234567890";

    #[test]
    fn live_url_carries_key_as_query_param() {
        assert_eq!(live_ws_url(KEY), format!("{LIVE_WS_URL}?key={KEY}"));
        // Surrounding paste whitespace never reaches the URL.
        assert_eq!(live_ws_url(&format!("  {KEY}\n")), format!("{LIVE_WS_URL}?key={KEY}"));
        // The request tungstenite builds from it has handshake headers.
        use tungstenite::client::IntoClientRequest;
        let req = live_ws_url(KEY).into_client_request().unwrap();
        assert_eq!(req.uri().query(), Some(format!("key={KEY}").as_str()));
        for header in ["host", "connection", "upgrade", "sec-websocket-key", "sec-websocket-version"] {
            assert!(req.headers().contains_key(header), "missing {header}");
        }
        assert!(!req.headers().contains_key("x-goog-api-key"));
    }

    #[test]
    fn percent_encoding_keeps_url_shape() {
        assert_eq!(percent_encode_query_value("abcXYZ09-._~"), "abcXYZ09-._~");
        assert_eq!(percent_encode_query_value("a+b/c=d&e f"), "a%2Bb%2Fc%3Dd%26e%20f");
        assert_eq!(percent_encode_query_value("é"), "%C3%A9");
    }

    #[test]
    fn redaction_hides_raw_encoded_and_query_key() {
        let text = format!("failed {LIVE_WS_URL}?key={KEY} with {KEY}");
        let out = redact_key(&text, KEY);
        assert!(!out.contains(KEY), "{out}");
        assert!(out.contains("[key hidden]"), "{out}");
        let odd_key = "key+with/special=chars123";
        let out = redact_key(&format!("url?key={}", percent_encode_query_value(odd_key)), odd_key);
        assert!(!out.contains("key%2Bwith"), "{out}");
        assert!(!out.contains(odd_key), "{out}");
    }

    #[test]
    fn http_handshake_error_shows_status_body_and_hides_key() {
        let resp = tungstenite::http::Response::builder()
            .status(403)
            .body(Some(
                format!(r#"{{"error":{{"message":"API key {KEY} not allowed"}}}}"#)
                    .into_bytes(),
            ))
            .unwrap();
        let msg = format_connect_error(&tungstenite::Error::Http(resp), KEY);
        assert!(msg.contains("403"), "{msg}");
        assert!(msg.contains("not allowed"), "{msg}");
        assert!(!msg.contains(KEY), "{msg}");
        assert!(http_status_suggests_fallback_model(404));
        assert!(!http_status_suggests_fallback_model(403));
        assert!(!http_status_suggests_fallback_model(400));
    }

    #[test]
    fn transport_error_shows_kind_and_detail() {
        let e = std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "Connection refused (os error 111)",
        );
        let msg = format_transport_error(&e, KEY);
        assert!(msg.contains("ConnectionRefused"), "{msg}");
        assert!(msg.contains("os error 111"), "{msg}");
        // DNS failure is named as a lookup problem, with detail.
        let e = std::io::Error::other(
            "failed to lookup address information: Name or service not known",
        );
        let msg = format_transport_error(&e, KEY);
        assert!(msg.contains("could not be looked up"), "{msg}");
        assert!(msg.contains("Name or service not known"), "{msg}");
        // Non-IO errors keep their real text too.
        let msg = format_connect_error(&tungstenite::Error::ConnectionClosed, KEY);
        assert!(msg.contains("Connection closed normally"), "{msg}");
    }

    #[test]
    fn close_error_keeps_code_and_reason() {
        let msg = format_close_error(Some(1007), "Invalid argument: model not found", true, KEY);
        assert!(msg.contains("1007"), "{msg}");
        assert!(msg.contains("model not found"), "{msg}");
        assert!(msg.contains("before it was ready"), "{msg}");
        let msg = format_close_error(None, "", false, KEY);
        assert!(msg.contains("no close code"), "{msg}");
        // A reason echoing the key is redacted.
        let msg = format_close_error(Some(1008), &format!("bad key {KEY}"), true, KEY);
        assert!(!msg.contains(KEY), "{msg}");
        assert!(close_code_suggests_fallback_model(1007));
        assert!(close_code_suggests_fallback_model(1008));
        assert!(!close_code_suggests_fallback_model(1000));
        assert!(!close_code_suggests_fallback_model(1006));
    }

    #[test]
    fn setup_message_uses_given_model() {
        let v: serde_json::Value = serde_json::from_str(&setup_message(LIVE_MODEL, "Kore", false, "", None)).unwrap();
        assert_eq!(v["setup"]["model"], format!("models/{LIVE_MODEL}"));
        // Or Google ends a session with pictures after two minutes.
        assert!(v["setup"]["contextWindowCompression"]["slidingWindow"].is_object());
        let v: serde_json::Value =
            serde_json::from_str(&setup_message(LIVE_FALLBACK_MODEL, "Puck", true, " Call me Bhai. ", Some("talk-1"))).unwrap();
        let config = &v["setup"]["generationConfig"];
        assert_eq!(
            config["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"],
            "Puck"
        );
        let told = v["setup"]["systemInstruction"]["parts"][0]["text"].as_str().unwrap();
        assert!(told.contains("QUIET MODE"));
        assert!(told.ends_with("Call me Bhai."));
        assert_eq!(v["setup"]["model"], format!("models/{LIVE_FALLBACK_MODEL}"));
    }

    #[test]
    fn stop_is_heard_only_as_a_whole_utterance() {
        for text in ["Stop.", "stop it", "থামো", "Cancel", "bondho koro"] {
            assert!(super::spoken_stop(text), "{text}");
        }
        for text in ["stop the music", "don't stop", "chrome bondho koro", ""] {
            assert!(!super::spoken_stop(text), "{text}");
        }
    }

    #[test]
    fn long_jobs_let_the_user_keep_talking() {
        let tools = super::tools::function_declarations();
        let find = |name: &str| {
            tools.as_array().unwrap().iter().find(|t| t["name"] == name).unwrap().clone()
        };
        assert_eq!(find("do_task")["behavior"], "NON_BLOCKING");
        assert_eq!(find("open_app")["behavior"], "BLOCKING");
    }

    #[test]
    fn a_text_is_typed_once_for_what_was_said() {
        use serde_json::json;
        let plain = json!({"text": "hello"});
        let mut typed = super::TypedOnce::default();
        assert!(typed.allows("type_text", &plain));
        typed.after("type_text", true);
        // The transcript of the same words may come late.
        typed.user_spoke();
        assert!(!typed.allows("type_text", &plain), "a second text of its own");
        assert!(typed.allows("type_text", &json!({"text": "x", "into": "Email"})), "a form");
        assert!(typed.allows("key_press", &json!({"key": "enter"})));
        typed.turn_over();
        assert!(!typed.allows("type_text", &plain), "nothing new was said");
        typed.user_spoke();
        assert!(typed.allows("type_text", &plain), "the user asked for more");
        typed.after("type_text", true);
        typed.after("vision_click", true);
        assert!(typed.allows("type_text", &plain), "a new place");
    }

    #[test]
    fn a_long_job_gets_longer_pauses_than_a_short_command() {
        use super::*;
        let pause = |ms, said| pause_for(Duration::from_millis(ms), said, false).as_millis();
        assert!(pause(900, "volume up") <= 800);
        assert!(pause(900, "নোটপ্যাড খোলো আর") >= 1_500);
        assert!(pause(3_000, "") >= 1_000);
        assert!(pause(15_000, "") >= 2_000);
        assert!(pause(15_000, "") + 1_000 < GOOGLE_WAITS_MS as u128);
        assert!(pause_for(Duration::from_secs(1), "", true) > Duration::from_secs(60));
    }

    #[test]
    fn voice_tools_become_commands() {
        use serde_json::json;
        let run = |name: &str, args| super::tools::as_command(name, args);
        assert_eq!(run("shortcut", json!({"action": "browser_back"})), ("browser_back".into(), json!({})));
        assert_eq!(run("shortcut", json!({"action": "Undo"})), ("key_press".into(), json!({"key": "ctrl+z"})));
        assert_eq!(
            run("shortcut", json!({"action": "next_song"})),
            ("media_control".into(), json!({"action": "next"}))
        );
        let (name, args) = run("drag", json!({"target": "clip", "x": 1, "y": 2, "to_x": 3, "to_y": 4}));
        assert_eq!((name.as_str(), &args["to_x"]), ("vision_click", &json!(3)));
        // The yes to a risky click comes from the user alone.
        let (_, args) = run("click_path", json!({"path": ["File", "Delete"], "sure": true, "confirm": true}));
        assert_eq!(args, json!({"path": ["File", "Delete"]}));
        // Every tool the AI is offered ends in something that exists.
        for tool in super::tools::function_declarations().as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let own = matches!(name, "do_task" | "draw" | "shortcut" | "redirect_task");
            assert!(own || agent_core::catalog::entry(&run(name, json!({})).0).is_some(), "{name}");
        }
        // Every shortcut the AI is offered is a command that exists.
        for action in super::tools::SHORTCUTS {
            let (name, _) = run("shortcut", json!({"action": action}));
            assert!(agent_core::catalog::entry(&name).is_some(), "{action} -> {name}");
        }
    }

    /// A stand-in for Gemini on this PC: takes a while to be ready,
    /// then answers once the microphone is closed. It uses binary
    /// frames, like the real one.
    fn slow_gemini(answer: bool) -> (String, std::thread::JoinHandle<(usize, bool)>) {
        use tungstenite::Message;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let _setup = ws.read().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(600));
            ws.send(Message::Binary(r#"{"setupComplete":{}}"#.into())).unwrap();
            let (mut samples, mut ended) = (0, false);
            while let Ok(message) = ws.read() {
                let Message::Text(text) = message else { continue };
                let msg: serde_json::Value = serde_json::from_str(&text).unwrap();
                let input = &msg["realtimeInput"];
                if let Some(data) = input["audio"]["data"].as_str() {
                    assert!(!ended, "sound after the key was let go");
                    use base64::Engine;
                    samples += base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .unwrap()
                        .len()
                        / 2;
                }
                if input["audioStreamEnd"] == true {
                    ended = true;
                    if answer {
                        for part in [
                            r#"{"serverContent":{"inputTranscription":{"text":"open notepad"}}}"#,
                            r#"{"serverContent":{"outputTranscription":{"text":"Notepad is open."}}}"#,
                            r#"{"serverContent":{"turnComplete":true}}"#,
                        ] {
                            ws.send(Message::Binary(part.into())).unwrap();
                        }
                    }
                }
            }
            (samples, ended)
        });
        (url, server)
    }

    /// Hold the key, speak at once, let go before Gemini is ready.
    fn held_talk(answer: bool) -> ((usize, bool), Vec<String>) {
        use super::*;
        let (url, server) = slow_gemini(answer);
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let on_event: EventFn = Arc::new(move |event| match event {
            LiveEvent::State(s) => seen.lock().unwrap().push(s.label().to_string()),
            LiveEvent::Status(s) | LiveEvent::UserText(s) | LiveEvent::AssistantText(s) => {
                seen.lock().unwrap().push(s)
            }
            _ => {}
        });
        let adapter: Arc<dyn CoreAdapter> = Arc::new(crate::adapter::MockAdapter::new());
        let (mic, mic_rx) = channel();
        let (_phone, phone_rx) = channel();
        let hold = Arc::new(HoldToTalk::default());
        for part in super::ear::voice_like(1_000).chunks(1_600) {
            mic.send(part.to_vec()).unwrap();
        }
        let key = hold.clone();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            key.let_go.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(250));
            // The room after the key came up.
            let _ = mic.send(super::ear::voice_like(100));
            std::thread::sleep(Duration::from_millis(800));
        });
        let outcome = run_attempt(
            LIVE_MODEL,
            &url,
            "",
            &adapter,
            Replies { on_pc: false, quiet: false },
            &on_event,
            &Arc::new(AtomicBool::new(false)),
            &hold,
            &mut Early::default(),
            &Arc::new(AtomicBool::new(false)),
            &mic_rx,
            &phone_rx,
            &ConfirmationGate::new(),
            &None,
        );
        assert!(matches!(outcome, AttemptOutcome::Finished));
        later.join().unwrap();
        let got = server.join().unwrap();
        let events = events.lock().unwrap().clone();
        (got, events)
    }

    /// A stand-in for Gemini that is ready at once and then does what
    /// the test says.
    fn quick_gemini<T: Send + 'static>(
        act: impl FnOnce(&mut tungstenite::WebSocket<std::net::TcpStream>, serde_json::Value) -> T + Send + 'static,
    ) -> (String, std::thread::JoinHandle<T>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let setup = serde_json::from_slice(&ws.read().unwrap().into_data()).unwrap();
            ws.send(tungstenite::Message::Text(r#"{"setupComplete":{}}"#.into())).unwrap();
            act(&mut ws, setup)
        });
        (url, server)
    }

    /// Talk to it: so many tenths of a second of voice, then quiet.
    fn talk(url: &str, voice: usize, tenths: usize, early: &mut super::Early) -> (super::AttemptOutcome, Vec<String>) {
        use super::*;
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let on_event: EventFn = Arc::new(move |event| match event {
            LiveEvent::State(s) => seen.lock().unwrap().push(s.label().to_string()),
            LiveEvent::Status(s) => seen.lock().unwrap().push(s),
            _ => {}
        });
        let adapter: Arc<dyn CoreAdapter> = Arc::new(crate::adapter::MockAdapter::new());
        let (mic, mic_rx) = channel();
        let (_phone, phone_rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopper = stop.clone();
        std::thread::spawn(move || {
            let mut sound = super::ear::voice_like(voice * 100);
            sound.resize(tenths * 1_600, 0);
            for part in sound.chunks(1_600) {
                if mic.send(part.to_vec()).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            stopper.store(true, Ordering::SeqCst);
        });
        let outcome = run_attempt(
            LIVE_MODEL, url, "", &adapter, Replies { on_pc: false, quiet: true }, &on_event, &stop,
            &HoldToTalk::default(), early, &Arc::new(AtomicBool::new(false)), &mic_rx, &phone_rx,
            &ConfirmationGate::new(), &None,
        );
        let events = events.lock().unwrap().clone();
        (outcome, events)
    }

    /// "Open Notepad and" is enough to open it. When Gemini asks for
    /// the same after the sentence, it is not opened a second time.
    #[test]
    fn work_begins_before_the_sentence_is_over() {
        use tungstenite::Message;
        let (url, server) = quick_gemini(|ws, _| {
            let mut sound = 0;
            loop {
                let Ok(message) = ws.read() else { return String::new() };
                let msg: serde_json::Value = serde_json::from_slice(&message.into_data()).unwrap_or_default();
                if msg["realtimeInput"]["audio"].is_object() {
                    sound += 1;
                    if sound == 4 {
                        let words = r#"{"serverContent":{"inputTranscription":{"text":"Open Notepad and write"}}}"#;
                        ws.send(Message::Text(words.into())).unwrap();
                    }
                }
                if msg["realtimeInput"]["audioStreamEnd"] == true {
                    let call = r#"{"toolCall":{"functionCalls":[{"id":"1","name":"open_app","args":{"name":"Notepad"}}]}}"#;
                    ws.send(Message::Text(call.into())).unwrap();
                }
                if msg["toolResponse"].is_object() {
                    return msg["toolResponse"]["functionResponses"][0]["response"]["result"]
                        .as_str().unwrap().to_string();
                }
            }
        });
        let (_, events) = talk(&url, 20, 45, &mut super::Early::default());
        let said = server.join().unwrap();
        assert!(said.ends_with("It was opened while the user was still talking."), "{said} {events:?}");
        let working = events.iter().filter(|e| *e == "Working").count();
        assert_eq!(working, 1, "opened once: {events:?}");
    }

    /// Google writes nothing until the end; the PC's own model hears the
    /// first words, and Notepad opens while the user still talks.
    #[test]
    fn the_pc_hears_the_first_words_itself() {
        let (url, server) = quick_gemini(|ws, _| while ws.read().is_ok() {});
        let mut early = super::Early {
            ahead: Some(super::ahead::Ahead::new(std::sync::Arc::new(|_| Some("Open Notepad and".into())))),
            ..Default::default()
        };
        let (_, events) = talk(&url, 35, 34, &mut early);
        server.join().unwrap();
        let at = events.iter().position(|e| e == "Working").expect("nothing was opened");
        assert_eq!(events[at + 1], "Listening", "and it still listens: {events:?}");
        assert_eq!(events.iter().filter(|e| *e == "Working").count(), 1);
    }

    /// Quiet costs nothing, and the end of a whole command is noticed
    /// here, long before the 1.2 seconds an open sentence gets.
    #[test]
    fn only_words_are_sent_and_a_short_command_ends_soon() {
        use tungstenite::Message;
        let (url, server) = quick_gemini(|ws, _| {
            let (mut samples, mut after_end, mut ended) = (0, 0, false);
            while let Ok(message) = ws.read() {
                let msg: serde_json::Value = serde_json::from_slice(&message.into_data()).unwrap_or_default();
                if let Some(data) = msg["realtimeInput"]["audio"]["data"].as_str() {
                    let new = data.len() * 3 / 8;
                    if samples == 0 {
                        ws.send(Message::Text(r#"{"serverContent":{"inputTranscription":{"text":"Volume up."}}}"#.into())).unwrap();
                    }
                    samples += new;
                    after_end += if ended { new } else { 0 };
                }
                ended |= msg["realtimeInput"]["audioStreamEnd"] == true;
            }
            (samples, after_end, ended)
        });
        talk(&url, 8, 30, &mut super::Early::default());
        let (samples, after_end, ended) = server.join().unwrap();
        assert!(ended);
        assert_eq!(after_end, 0, "nothing after the end");
        assert!((12_000..20_000).contains(&samples), "0.8 s of voice and a little quiet, not {samples}");
    }

    /// Google hangs up now and then. The next connection names the old
    /// talk, and the user sees nothing of it.
    #[test]
    fn a_cut_line_is_taken_up_again() {
        use tungstenite::Message;
        let (url, first) = quick_gemini(|ws, setup| {
            for part in [
                r#"{"sessionResumptionUpdate":{"newHandle":"talk-7","resumable":true}}"#,
                r#"{"goAway":{"timeLeft":"50s"}}"#,
            ] {
                ws.send(Message::Text(part.into())).unwrap();
            }
            while ws.read().is_ok() {}
            setup["setup"]["sessionResumption"].clone()
        });
        let mut early = super::Early::default();
        let (outcome, _) = talk(&url, 0, 40, &mut early);
        assert!(matches!(outcome, super::AttemptOutcome::Cut), "it changes over by itself");
        assert_eq!(first.join().unwrap(), serde_json::json!({}));
        let (url, second) = quick_gemini(|ws, setup| {
            while ws.read().is_ok() {}
            setup["setup"]["sessionResumption"]["handle"].clone()
        });
        let (_, events) = talk(&url, 0, 5, &mut early);
        assert_eq!(second.join().unwrap(), "talk-7");
        assert!(events.iter().all(|e| e == "Listening" || e.contains("stopped") || e == "Stopped"), "{events:?}");
    }

    #[test]
    fn words_before_gemini_is_ready_are_not_lost() {
        let ((samples, ended), events) = held_talk(true);
        assert_eq!(samples, 16_000, "every early word, and nothing after the key came up");
        assert!(ended);
        assert!(events.contains(&"Notepad is open.".to_string()), "{events:?}");
        assert_eq!(events[events.len() - 2..], ["Done.", "Stopped"]);
        assert!(!events.contains(&"Listening".to_string()), "{events:?}");
    }

    #[test]
    fn holding_the_key_without_a_word_ends_by_itself() {
        let ((_, ended), events) = held_talk(false);
        assert!(ended);
        assert_eq!(events.last().unwrap(), "Stopped");
        assert!(events[events.len() - 2].starts_with("I did not hear any words"), "{events:?}");
    }

    /// What Gemini got of the voice of the user and of its own voice, as
    /// a room or a phone gives it back.
    struct Room {
        /// How loud and how late the reply comes back.
        echo: Option<(f32, usize)>,
        /// When the user begins to talk, in tenths of a second.
        user: Option<usize>,
        noise: i16,
    }

    /// Gemini says a sentence of some seconds at once. Returns how much
    /// sound came back to it and when, in tenths of a second, and what
    /// the app was told.
    fn conversation(room: Room, quiet: bool) -> (Vec<usize>, Vec<String>) {
        use super::*;
        use tungstenite::Message;
        let (reply, user) = super::ear::spoken().expect("Windows has no voice");
        let to_say = audio::resample(&reply, 16_000, 24_000);
        let (said, begins) = channel();
        let (url, server) = quick_gemini(move |ws, _| {
            let bytes: Vec<u8> = to_say.iter().flat_map(|s| s.to_le_bytes()).collect();
            let voice = base64::engine::general_purpose::STANDARD.encode(bytes);
            let part = serde_json::json!({ "serverContent": { "modelTurn": { "parts": [{ "inlineData": { "data": voice } }] } } });
            ws.send(Message::Text(part.to_string().into())).unwrap();
            said.send(()).unwrap();
            ws.send(Message::Text(r#"{"serverContent":{"turnComplete":true}}"#.into())).unwrap();
            let began = Instant::now();
            let mut got = Vec::new();
            while let Ok(message) = ws.read() {
                let msg: serde_json::Value = serde_json::from_slice(&message.into_data()).unwrap_or_default();
                let Some(data) = msg["realtimeInput"]["audio"]["data"].as_str() else { continue };
                let sound = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
                if sound.iter().any(|b| *b != 0) {
                    got.push(began.elapsed().as_millis() as usize / 100);
                }
            }
            got
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let on_event: EventFn = Arc::new(move |event| match event {
            LiveEvent::Flush => seen.lock().unwrap().push("flush".to_string()),
            LiveEvent::State(s) => seen.lock().unwrap().push(s.label().to_string()),
            _ => {}
        });
        let (mic, mic_rx) = channel();
        let (_phone, phone_rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_later = stop.clone();
        std::thread::spawn(move || {
            begins.recv().unwrap();
            let mut seed = 5u32;
            let sound: Vec<i16> = (0..16_000usize * 9)
                .map(|i| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let mut x = (seed >> 16) as f32 / 32_768.0 * room.noise as f32;
                    if let Some((loud, late)) = room.echo {
                        let of = |late: usize| i.checked_sub(late).and_then(|i| reply.get(i)).map_or(0.0, |s| *s as f32);
                        x += loud * (of(late) + 0.4 * of(late + 370) - 0.3 * of(late + 911) + 0.2 * of(late + 1_760));
                    }
                    if let Some(at) = room.user {
                        x += i.checked_sub(at * 1_600).and_then(|i| user.get(i)).map_or(0.0, |s| *s as f32);
                    }
                    x.clamp(-32_768.0, 32_767.0) as i16
                })
                .collect();
            // By the clock: on a busy PC every sleep is a little too long.
            let began = Instant::now();
            for (i, part) in sound.chunks(640).enumerate() {
                let _ = mic.send(part.to_vec());
                let next = began + Duration::from_millis(40 * (i as u64 + 1));
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            stop_later.store(true, Ordering::SeqCst);
        });
        let adapter: Arc<dyn CoreAdapter> = Arc::new(crate::adapter::MockAdapter::new());
        run_attempt(
            LIVE_MODEL, &url, "", &adapter, Replies { on_pc: false, quiet }, &on_event, &stop,
            &HoldToTalk::default(), &mut Early::default(), &Arc::new(AtomicBool::new(false)),
            &mic_rx, &phone_rx, &ConfirmationGate::new(), &None,
        );
        let events = events.lock().unwrap().clone();
        (server.join().unwrap(), events)
    }

    /// The fault the user met: it answered its own voice. Loud, soft and
    /// late echoes, with and without a noisy room: nothing may get through.
    #[test]
    fn it_does_not_listen_to_itself() {
        let rooms = [(1.5, 1_000, 0), (0.1, 1_000, 200), (0.3, 11_000, 0), (0.05, 6_000, 60)];
        let runs: Vec<_> = rooms
            .into_iter()
            .map(|(loud, late, noise)| {
                std::thread::spawn(move || conversation(Room { echo: Some((loud, late)), user: None, noise }, false))
            })
            .collect();
        for (run, room) in runs.into_iter().zip(rooms) {
            let (got, events) = run.join().unwrap();
            assert!(got.is_empty(), "echo {room:?} came through at {got:?}");
            assert!(!events.contains(&"flush".to_string()), "it cut itself off: {room:?}");
        }
    }

    /// But a person is heard, over the reply and right after it, and
    /// then SayDesk stops talking at once.
    #[test]
    fn a_person_can_talk_over_it() {
        let over = std::thread::spawn(|| conversation(Room { echo: Some((0.02, 1_000)), user: Some(10), noise: 30 }, false));
        let length = super::ear::spoken().unwrap().0.len() / 1_600;
        let after = std::thread::spawn(move || conversation(Room { echo: None, user: Some(length + 1), noise: 30 }, false));
        let (got, events) = over.join().unwrap();
        assert!(events.contains(&"flush".to_string()), "{events:?}");
        assert!(got.first().is_some_and(|at| (13..=19).contains(at)), "{got:?}");
        let (got, _) = after.join().unwrap();
        assert!(got.first().is_some_and(|at| (length..=length + 9).contains(at)), "{got:?} after {length}");
    }

    /// Gemini does something with a fan, and says "done" without having
    /// done it. Both are stopped here.
    #[test]
    fn what_gemini_makes_up_is_stopped() {
        use tungstenite::Message;
        // Nobody spoke, and it asks for something.
        let (url, server) = quick_gemini(|ws, _| {
            let call = r#"{"toolCall":{"functionCalls":[{"id":"1","name":"open_app","args":{"name":"Notepad"}}]}}"#;
            ws.send(Message::Text(call.into())).unwrap();
            loop {
                let Ok(message) = ws.read() else { return String::new() };
                let msg: serde_json::Value = serde_json::from_slice(&message.into_data()).unwrap_or_default();
                if msg["toolResponse"].is_object() {
                    return msg["toolResponse"]["functionResponses"][0]["response"]["result"].as_str().unwrap().into();
                }
            }
        });
        let (_, events) = talk(&url, 0, 10, &mut super::Early::default());
        assert!(server.join().unwrap().starts_with("Not done: the user has not said anything"));
        assert!(!events.contains(&"Working".to_string()), "{events:?}");

        // It says that it did it. Then it is told, and does it.
        let (url, server) = quick_gemini(|ws, _| {
            let (mut told, mut lied) = (String::new(), false);
            while let Ok(message) = ws.read() {
                let msg: serde_json::Value = serde_json::from_slice(&message.into_data()).unwrap_or_default();
                if msg["realtimeInput"]["audioStreamEnd"] == true && !lied {
                    lied = true;
                    for part in [
                        r#"{"serverContent":{"inputTranscription":{"text":"please send salam to my brother Rahim"}}}"#,
                        r#"{"serverContent":{"outputTranscription":{"text":"Okay, I've sent it to Rahim."}}}"#,
                        r#"{"serverContent":{"interrupted":true}}"#,
                        r#"{"serverContent":{"turnComplete":true}}"#,
                    ] {
                        ws.send(Message::Text(part.into())).unwrap();
                    }
                }
                if let Some(note) = msg["clientContent"]["turns"][0]["parts"][0]["text"].as_str() {
                    told += note;
                    let call = r#"{"toolCall":{"functionCalls":[{"id":"1","name":"do_task","args":{"goal":"send salam to Rahim"}}]}}"#;
                    ws.send(Message::Text(call.into())).unwrap();
                }
            }
            told
        });
        let (_, events) = talk(&url, 12, 45, &mut super::Early::default());
        assert_eq!(server.join().unwrap().matches("no tool ran").count(), 1, "told once");
        assert!(events.contains(&"Working".to_string()), "and then it is done: {events:?}");
    }

    /// A connection that never reacts is given up, and every word is
    /// kept for the next one. A quiet room alone is no reason.
    #[test]
    fn a_deaf_connection_is_replaced() {
        use super::*;
        use tungstenite::Message;
        for (loudness, deaf) in [(true, true), (false, false)] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("ws://{}", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let mut ws = tungstenite::accept(stream).unwrap();
                let _setup = ws.read().unwrap();
                ws.send(Message::Binary(r#"{"setupComplete":{}}"#.into())).unwrap();
                while ws.read().is_ok() {}
            });
            let adapter: Arc<dyn CoreAdapter> = Arc::new(crate::adapter::MockAdapter::new());
            let (mic, mic_rx) = channel();
            let (_phone, phone_rx) = channel();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_later = stop.clone();
            std::thread::spawn(move || {
                let mut sound = if loudness { super::ear::voice_like(1_000) } else { vec![40; 16_000] };
                sound.resize(80_000, 0);
                for part in sound.chunks(1_600) {
                    let _ = mic.send(part.to_vec());
                    std::thread::sleep(Duration::from_millis(100));
                }
                stop_later.store(true, Ordering::SeqCst);
            });
            let on_event: EventFn = Arc::new(|_| {});
            let mut early = Early { again: 1, ..Default::default() };
            let outcome = run_attempt(
                LIVE_MODEL, &url, "", &adapter, Replies { on_pc: true, quiet: false }, &on_event,
                &stop, &HoldToTalk::default(), &mut early, &Arc::new(AtomicBool::new(false)),
                &mic_rx, &phone_rx, &ConfirmationGate::new(), &None,
            );
            assert_eq!(matches!(outcome, AttemptOutcome::Deaf), deaf);
            if deaf {
                let voice = super::ear::voice_like(1_000);
                assert!(early.words.windows(1_600).any(|w| w == &voice[1_000..2_600]), "its beginning");
                assert!(early.words.windows(1_600).any(|w| w == &voice[14_000..15_600]), "and its end");
                assert_eq!(early.again, 0, "the next one is the last");
            }
        }
    }

    fn picture(shade: u8) -> agent_core::platform::Capture {
        let mut bytes = Vec::new();
        image::RgbImage::from_pixel(640, 360, image::Rgb([shade; 3]))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .unwrap();
        agent_core::platform::Capture {
            bytes,
            format: "jpeg".into(),
            width: 640,
            height: 360,
            masked: false,
            mask_reason: None,
        }
    }

    /// The screen goes first, then the words. An unchanged screen is
    /// not sent again, and a private one is replaced by a dark picture.
    #[test]
    fn gemini_sees_the_screen_but_not_a_private_one() {
        use super::*;
        use tungstenite::Message;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let _setup = ws.read().unwrap();
            std::thread::sleep(Duration::from_millis(500));
            ws.send(Message::Binary(r#"{"setupComplete":{}}"#.into())).unwrap();
            let mut got = Vec::new();
            while let Ok(message) = ws.read() {
                let Ok(msg) = serde_json::from_slice::<serde_json::Value>(&message.into_data()) else {
                    continue;
                };
                let input = &msg["realtimeInput"];
                if let Some(data) = input["video"]["data"].as_str() {
                    assert_eq!(input["video"]["mimeType"], "image/jpeg");
                    let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
                    let shade = image::load_from_memory(&bytes).unwrap().to_luma8()[(5, 5)][0];
                    got.push(if shade > 100 { "screen" } else { "dark" });
                } else if input["audio"].is_object() && got.last() != Some(&"words") {
                    got.push("words");
                }
            }
            got
        });
        let mock = Arc::new(crate::adapter::MockAdapter::new());
        *mock.picture.lock().unwrap() = Some(picture(200));
        let adapter: Arc<dyn CoreAdapter> = mock.clone();
        let (mic, mic_rx) = channel();
        let (_phone, phone_rx) = channel();
        mic.send(super::ear::voice_like(1_000)).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_later = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2_500));
            *mock.picture.lock().unwrap() = None;
            std::thread::sleep(Duration::from_millis(1_500));
            stop_later.store(true, Ordering::SeqCst);
        });
        run_attempt(
            LIVE_MODEL,
            &url,
            "",
            &adapter,
            Replies { on_pc: false, quiet: false },
            &(Arc::new(|_| {}) as EventFn),
            &stop,
            &HoldToTalk::default(),
            &mut Early::default(),
            &Arc::new(AtomicBool::new(false)),
            &mic_rx,
            &phone_rx,
            &ConfirmationGate::new(),
            &None,
        );
        assert_eq!(server.join().unwrap(), ["screen", "words", "dark"]);
    }

    /// Speech for the test below, made by Gemini: Windows has no
    /// Bangla voice. SAYDESK_SPEECH_TEXT is said into SAYDESK_SPEECH_WAV.
    #[test]
    #[ignore = "talks to the real Gemini with the saved key"]
    fn make_speech() {
        let key = crate::providers::secret_store::default_store()
            .get(crate::providers::secret_store::KEY_GEMINI)
            .expect("no Gemini key is saved on this PC");
        let body = serde_json::json!({
            "contents": [{ "parts": [{ "text": std::env::var("SAYDESK_SPEECH_TEXT").unwrap() }] }],
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": { "voiceConfig": { "prebuiltVoiceConfig": {
                    "voiceName": std::env::var("SAYDESK_SPEECH_VOICE").unwrap_or("Kore".into())
                } } }
            }
        });
        let answer: serde_json::Value = crate::providers::call_with_retry("Gemini", &key, &|_| {}, || {
            ureq::post("https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash-tts:generateContent")
                .set("x-goog-api-key", &key)
                .send_json(body.clone())
        })
        .unwrap()
        .into_json()
        .unwrap();
        let data = answer["candidates"][0]["content"]["parts"][0]["inlineData"]["data"].as_str().unwrap();
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
        let pcm: Vec<i16> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let mut wav = vec![0u8; 44];
        for s in super::audio::resample(&pcm, 24_000, 16_000) {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(std::env::var("SAYDESK_SPEECH_WAV").unwrap(), wav).unwrap();
    }

    /// The real Gemini, the user's saved key and a recorded sentence
    /// (16 kHz mono PCM16 WAV in SAYDESK_SPEECH_WAV). The commands go
    /// to a stand-in PC, so nothing happens on this one.
    #[test]
    #[ignore = "talks to the real Gemini with the saved key"]
    fn real_gemini_hears_a_command() {
        use super::*;
        let wav = std::fs::read(std::env::var("SAYDESK_SPEECH_WAV").unwrap()).unwrap();
        let speech: Vec<i16> = wav[44..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let hold_key = std::env::var("SAYDESK_HOLD").is_ok();
        let key = crate::providers::secret_store::default_store()
            .get(crate::providers::secret_store::KEY_GEMINI)
            .expect("no Gemini key is saved on this PC");
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        // What a microphone next to the speaker picks up of the reply.
        let echo = std::env::var("SAYDESK_ECHO").is_ok();
        let speaker = Arc::new(Mutex::new(std::collections::VecDeque::<i16>::new()));
        let room = speaker.clone();
        let began = Instant::now();
        let on_event: EventFn = Arc::new(move |event| {
            let line = match event {
                LiveEvent::State(s) => format!("state {}", s.label()),
                LiveEvent::Status(s) => format!("status {s}"),
                LiveEvent::UserText(s) => format!("heard {s}"),
                LiveEvent::AssistantText(s) => format!("said {s}"),
                LiveEvent::Ready => "ready".into(),
                LiveEvent::Flush => "interrupted".into(),
                LiveEvent::ReplyAudio(pcm) => {
                    if echo {
                        let quiet = pcm.iter().map(|s| s / 3).collect::<Vec<_>>();
                        speaker.lock().unwrap().extend(audio::resample(&quiet, 24_000, 16_000));
                    }
                    return;
                }
                _ => return,
            };
            let mut seen = seen.lock().unwrap();
            if seen.last() != Some(&line) {
                println!("{:5.1}s {line}", began.elapsed().as_secs_f32());
                seen.push(line);
            }
        });
        // SAYDESK_REAL_PC: the command really runs on this PC, with
        // settings of its own in a temporary folder.
        let adapter: Arc<dyn CoreAdapter> = if std::env::var("SAYDESK_REAL_PC").is_ok() {
            let dir = std::env::temp_dir().join(format!("saydesk-voice-{}", std::process::id()));
            let real = crate::core_adapter::RealCoreAdapter::with_paths(
                dir.join("config.json"),
                dir.join("history.json"),
                dir.join("logs"),
                crate::providers::secret_store::default_store(),
            );
            // Only for a screen that shows nothing but a test page.
            if std::env::var("SAYDESK_SHOW_SCREEN").is_ok() {
                real.set_setting("cloud_screen_consent", true).unwrap();
            }
            real
        } else {
            // SAYDESK_PICTURE: a JPEG that stands in for the screen.
            let mock = crate::adapter::MockAdapter::new();
            if let Ok(voice) = std::env::var("SAYDESK_VOICE") {
                mock.set_setting_text("live_voice", &voice).unwrap();
            }
            if let Ok(path) = std::env::var("SAYDESK_PICTURE") {
                let mut screen = picture(0);
                screen.bytes = std::fs::read(path).unwrap();
                *mock.picture.lock().unwrap() = Some(screen);
            }
            Arc::new(mock)
        };
        // SAYDESK_HEAD: so many tenths of a second were caught together
        // with "Hey SayDesk", before this talk began.
        let head: usize = std::env::var("SAYDESK_HEAD").map_or(0, |s| s.parse().unwrap());
        let (first, speech) = speech.split_at((head * 1_600).min(speech.len()));
        let (first, speech) = (first.to_vec(), speech.to_vec());
        let (mic, mic_rx) = channel();
        let (_phone, phone_rx) = channel();
        let hold = Arc::new(HoldToTalk::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (key_up, stop_later) = (hold.clone(), stop.clone());
        std::thread::spawn(move || {
            // SAYDESK_EARLY: so many tenths of a second were said
            // before Gemini was ready.
            let early: usize = std::env::var("SAYDESK_EARLY").map_or(0, |s| s.parse().unwrap());
            for (i, part) in speech.chunks(1_600).enumerate() {
                let _ = mic.send(part.to_vec());
                if i >= early {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            if hold_key {
                key_up.let_go.store(true, Ordering::SeqCst);
            }
            // The microphone stays open, as after a click on Talk.
            let seconds: usize =
                std::env::var("SAYDESK_SECONDS").map_or(15, |s| s.parse().unwrap());
            for _ in 0..seconds * 10 {
                let mut heard: Vec<i16> = {
                    let mut room = room.lock().unwrap();
                    let n = room.len().min(1_600);
                    room.drain(..n).collect()
                };
                heard.resize(1_600, 0);
                if mic.send(heard).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            stop_later.store(true, Ordering::SeqCst);
        });
        let outcome = run_attempt(
            if std::env::var("SAYDESK_BACKUP_MODEL").is_ok() { LIVE_FALLBACK_MODEL } else { LIVE_MODEL },
            &live_ws_url(&key),
            &key,
            &adapter,
            Replies { on_pc: true, quiet: std::env::var("SAYDESK_QUIET").is_ok() },
            &on_event,
            &stop,
            &hold,
            &mut Early { words: first, ..Default::default() },
            &Arc::new(AtomicBool::new(false)),
            &mic_rx,
            &phone_rx,
            &ConfirmationGate::new(),
            &None,
        );
        if let AttemptOutcome::Failed { message, .. } = outcome {
            panic!("{message}");
        }
        let events = events.lock().unwrap();
        assert!(events.iter().any(|e| e.starts_with("heard ")), "no words were heard");
        if std::env::var("SAYDESK_PICTURE").is_err() {
            assert!(events.iter().any(|e| e == "state Working"), "no command was run");
        }
        assert!(events.iter().any(|e| e.starts_with("said ")), "no answer");
        assert!(!events.iter().any(|e| e == "interrupted"), "it heard itself");
    }

    #[test]
    fn dictation_lines_parse() {
        assert_eq!(
            parse_dictation_line("TEXT\t0.87\topen chrome"),
            Some((0.87, "open chrome".to_string()))
        );
        assert_eq!(
            parse_dictation_line("TEXT\t0.50\topen\tthe file\r\n"),
            Some((0.50, "open\tthe file".to_string()))
        );
        assert_eq!(parse_dictation_line("READY"), None);
        assert_eq!(parse_dictation_line("TEXT\tnope\thello"), None);
        assert_eq!(parse_dictation_line("TEXT\t0.90\t  "), None);
        assert_eq!(parse_dictation_line(""), None);
    }

    #[test]
    fn say_allow_short_answers_only() {
        for yes in ["allow", "Yes.", "হ্যাঁ", "ঠিক আছে", "do it", "ok"] {
            assert_eq!(voice_confirm_answer(yes), Some(true), "{yes}");
        }
        for no in ["no", "না", "cancel", "করো না", "stop"] {
            assert_eq!(voice_confirm_answer(no), Some(false), "{no}");
        }
        // Words inside longer speech never answer.
        assert_eq!(voice_confirm_answer("yes please open chrome now"), None);
        assert_eq!(voice_confirm_answer("open chrome"), None);
        assert_eq!(voice_confirm_answer(""), None);
    }
}
