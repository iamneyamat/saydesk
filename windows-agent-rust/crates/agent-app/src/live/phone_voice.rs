//! Phone voice bridge: implements phone-app/OVERLAY-VOICE.md exactly.
//!
//! Phone -> PC JSON: voice_start / voice_interrupt / voice_stop.
//! PC -> phone JSON: voice_ready / voice_error / voice_state /
//! voice_transcript / voice_flush.
//! Binary both ways: 16-byte RPA1 header + PCM16LE payload, 40 ms
//! chunks (mic 640 samples @16 kHz kind=1, reply 960 @24 kHz kind=2).
//!
//! Core wiring: the server/relay client forwards every incoming text
//! and binary frame to `handle_text` / `handle_binary` first; if they
//! return true the frame was voice and is consumed. `VoiceDownlink`
//! is implemented by core over the same socket (relay forwards binary
//! verbatim). While voice is active core MUST drop live-screen fps
//! (cap 2 fps): reply audio alone is 1500 msgs/min and the relay cap
//! is 1800/min/socket, so 2 fps screen (120/min) stays under it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::adapter::{CoreAdapter, PhoneAudioFrame};
use crate::providers::secret_store::KEY_GEMINI;
use crate::providers::SecretStore;

use super::{LiveEvent, LiveSessionHandle, LiveState};

pub const MAGIC: &[u8; 4] = b"RPA1";
pub const KIND_MIC: u8 = 1;
pub const KIND_REPLY: u8 = 2;
pub const HEADER_LEN: usize = 16;
#[cfg(test)]
pub const MIC_SAMPLES_40MS: usize = 640; // 16 kHz
pub const REPLY_SAMPLES_40MS: usize = 960; // 24 kHz

#[derive(Clone, Debug, PartialEq)]
pub struct VoiceFrame {
    pub kind: u8,
    pub flags: u8,
    pub seq: u32,
    pub session_id: u32,
    pub pcm16: Vec<i16>,
}

pub fn encode_frame(kind: u8, flags: u8, seq: u32, session_id: u32, pcm16: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + pcm16.len() * 2);
    out.extend_from_slice(MAGIC);
    out.push(kind);
    out.push(flags);
    out.extend_from_slice(&(HEADER_LEN as u16).to_le_bytes());
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&session_id.to_le_bytes());
    for s in pcm16 {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub fn decode_frame(bytes: &[u8]) -> Option<VoiceFrame> {
    if bytes.len() < HEADER_LEN || &bytes[0..4] != MAGIC {
        return None;
    }
    let kind = bytes[4];
    let flags = bytes[5];
    let header_len = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    if header_len < HEADER_LEN || bytes.len() < header_len {
        return None;
    }
    let seq = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let session_id = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
    let pcm16 = bytes[header_len..]
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(VoiceFrame {
        kind,
        flags,
        seq,
        session_id,
        pcm16,
    })
}

/// Implemented by core over the phone socket (direct or relay).
pub trait VoiceDownlink: Send + Sync {
    fn send_text(&self, json: String);
    fn send_binary(&self, frame: Vec<u8>);
    /// True while voice runs: core caps live-screen at 2 fps.
    fn set_voice_active(&self, active: bool);
}

/// So much of the reply is on the phone before it is heard.
const AHEAD: Duration = Duration::from_millis(700);

enum Item {
    Text(serde_json::Value),
    Sound(Vec<i16>, bool),
}

/// The way to the phone. Gemini sends a reply much faster than it is
/// spoken. Sent on at once it did not fit in the queue, and pieces were
/// lost; over the internet it was more than the relay allows in a minute.
/// So the sound goes at the speed of speech, a little ahead, and what
/// belongs after it waits for it.
struct Line {
    downlink: Arc<dyn VoiceDownlink>,
    session_id: u32,
    queue: Mutex<VecDeque<Item>>,
    bell: Condvar,
    over: AtomicBool,
    state: Mutex<Option<serde_json::Value>>,
}

impl Line {
    fn open(downlink: Arc<dyn VoiceDownlink>, session_id: u32) -> Arc<Self> {
        let line = Arc::new(Self {
            downlink,
            session_id,
            queue: Mutex::default(),
            bell: Condvar::new(),
            over: AtomicBool::new(false),
            state: Mutex::default(),
        });
        let sends = line.clone();
        std::thread::spawn(move || sends.run());
        line
    }

    fn run(&self) {
        let mut number = 0;
        // Everything up to here has been heard by then.
        let mut heard_by = Instant::now();
        let mut queue = self.queue.lock().unwrap();
        loop {
            let early = match queue.front() {
                None if self.over.load(Ordering::SeqCst) => return,
                None => Duration::from_secs(1),
                Some(Item::Text(_)) => Duration::ZERO,
                Some(Item::Sound(..)) => heard_by.saturating_duration_since(Instant::now() + AHEAD),
            };
            if !early.is_zero() {
                queue = self.bell.wait_timeout(queue, early).unwrap().0;
                continue;
            }
            let item = queue.pop_front();
            drop(queue);
            match item {
                Some(Item::Text(text)) => self.downlink.send_text(text.to_string()),
                Some(Item::Sound(pcm, last)) => {
                    let flags = last as u8;
                    self.downlink.send_binary(encode_frame(KIND_REPLY, flags, number, self.session_id, &pcm));
                    number += 1;
                    heard_by = heard_by.max(Instant::now()) + Duration::from_millis(40);
                }
                None => {}
            }
            queue = self.queue.lock().unwrap();
        }
    }

    fn put(&self, item: Item) {
        self.queue.lock().unwrap().push_back(item);
        self.bell.notify_all();
    }

    /// A state is told once, not again with every piece of sound.
    fn state(&self, state: &str, message: Option<&str>) {
        let mut v = serde_json::json!({ "type": "voice_state", "sessionId": self.session_id, "state": state });
        if let Some(m) = message {
            v["message"] = serde_json::json!(m);
        }
        let mut last = self.state.lock().unwrap();
        if last.as_ref() != Some(&v) {
            *last = Some(v.clone());
            self.put(Item::Text(v));
        }
    }

    /// Nobody wants to hear the rest.
    fn hush(&self) {
        self.queue.lock().unwrap().retain(|item| matches!(item, Item::Text(_)));
        self.bell.notify_all();
    }

    fn close(&self) {
        self.over.store(true, Ordering::SeqCst);
        self.bell.notify_all();
    }
}

struct BridgeSession {
    id: u32,
    handle: Arc<LiveSessionHandle>,
    line: Arc<Line>,
}

pub struct PhoneVoiceBridge {
    adapter: Arc<dyn CoreAdapter>,
    secrets: Arc<dyn SecretStore>,
    downlink: Arc<dyn VoiceDownlink>,
    session: Mutex<Option<BridgeSession>>,
}

impl PhoneVoiceBridge {
    pub fn new(
        adapter: Arc<dyn CoreAdapter>,
        secrets: Arc<dyn SecretStore>,
        downlink: Arc<dyn VoiceDownlink>,
    ) -> Arc<Self> {
        Arc::new(Self {
            adapter,
            secrets,
            downlink,
            session: Mutex::new(None),
        })
    }

    fn send_json(&self, value: serde_json::Value) {
        self.downlink.send_text(value.to_string());
    }

    fn send_error(&self, session_id: u32, message: &str) {
        self.send_json(serde_json::json!({
            "type": "voice_error",
            "sessionId": session_id,
            "message": message,
        }));
    }

    fn send_state(&self, session_id: u32, state: &str, message: Option<&str>) {
        let mut v = serde_json::json!({
            "type": "voice_state",
            "sessionId": session_id,
            "state": state,
        });
        if let Some(m) = message {
            v["message"] = serde_json::json!(m);
        }
        self.send_json(v);
    }

    /// Returns true if the text frame was a voice control message.
    pub fn handle_text(self: &Arc<Self>, text: &str) -> bool {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(text) else {
            return false;
        };
        let Some(kind) = msg["type"].as_str() else {
            return false;
        };
        if !kind.starts_with("voice_") {
            return false;
        }
        let session_id = msg["sessionId"].as_u64().unwrap_or(0) as u32;
        match kind {
            "voice_start" => self.start(session_id, &msg),
            "voice_interrupt" => {
                if let Some(s) = self.session.lock().unwrap().as_ref() {
                    if s.id == session_id {
                        s.handle.interrupt();
                        self.send_json(serde_json::json!({
                            "type": "voice_flush",
                            "sessionId": session_id,
                        }));
                        self.send_state(session_id, "listening", None);
                    }
                }
            }
            "voice_stop" => self.stop(session_id, true),
            _ => {}
        }
        true
    }

    /// Returns true if the binary frame was a voice mic frame.
    pub fn handle_binary(&self, bytes: &[u8]) -> bool {
        let Some(frame) = decode_frame(bytes) else {
            return false;
        };
        if frame.kind != KIND_MIC {
            return true; // voice frame, wrong direction: consume + drop
        }
        let guard = self.session.lock().unwrap();
        if let Some(s) = guard.as_ref() {
            if s.id == frame.session_id {
                s.handle.push_phone_audio(PhoneAudioFrame {
                    pcm16: frame.pcm16,
                    sample_rate: 16_000,
                });
            }
        }
        true
    }

    /// Socket closed: release the session without replying.
    pub fn on_disconnect(&self) {
        if let Some(s) = self.session.lock().unwrap().take() {
            s.handle.stop();
            s.line.hush();
        }
        self.downlink.set_voice_active(false);
    }

    fn stop(&self, session_id: u32, reply_ended: bool) {
        let taken = {
            let mut guard = self.session.lock().unwrap();
            match guard.as_ref() {
                Some(s) if s.id == session_id => guard.take(),
                _ => None,
            }
        };
        if let Some(s) = taken {
            s.handle.stop();
            s.line.hush();
            self.downlink.set_voice_active(false);
            if reply_ended {
                self.send_state(session_id, "ended", None);
            }
        }
    }

    fn start(self: &Arc<Self>, session_id: u32, msg: &serde_json::Value) {
        // One session per phone connection: a second start replaces it.
        if let Some(old) = self.session.lock().unwrap().take() {
            old.handle.stop();
            old.line.hush();
        }
        if session_id == 0 {
            self.send_error(
                session_id,
                "Voice could not start. Please try again.",
            );
            return;
        }
        let format_ok = msg["format"].as_str().unwrap_or("pcm_s16le") == "pcm_s16le"
            && msg["sampleRate"].as_u64().unwrap_or(16_000) == 16_000
            && msg["channels"].as_u64().unwrap_or(1) == 1;
        if !format_ok {
            self.send_error(
                session_id,
                "This phone audio format is not supported. Please update the phone app.",
            );
            return;
        }
        let Some(key) = self.secrets.get(KEY_GEMINI) else {
            self.send_error(
                session_id,
                "No Gemini key on the PC yet. On the PC, open AI and \
                 add your Gemini key.",
            );
            return;
        };

        self.downlink.set_voice_active(true);
        let bridge = self.clone();
        let ready = Arc::new(AtomicBool::new(false));
        let line = Line::open(self.downlink.clone(), session_id);
        let to_phone = line.clone();
        let reply_buffer: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::new()));
        let user_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let assistant_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let last_status: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

        let on_event: super::EventFn = Arc::new(move |event: LiveEvent| {
            let line = &to_phone;
            match event {
                LiveEvent::Ready => {
                    ready.store(true, Ordering::SeqCst);
                    line.put(Item::Text(serde_json::json!({
                        "type": "voice_ready",
                        "sessionId": session_id,
                    })));
                    line.state("listening", None);
                }
                LiveEvent::State(state) => match state {
                    LiveState::Stopped => {
                        // Flush any partial reply chunk + transcripts.
                        flush_reply(line, &reply_buffer);
                        flush_transcripts(line, &user_text, &assistant_text);
                        let status = last_status.lock().unwrap().clone();
                        let still_current = bridge
                            .session
                            .lock()
                            .unwrap()
                            .as_ref()
                            .map(|s| s.id == session_id)
                            .unwrap_or(false);
                        if still_current {
                            *bridge.session.lock().unwrap() = None;
                            bridge.downlink.set_voice_active(false);
                            if ready.load(Ordering::SeqCst) {
                                line.state(
                                    "ended",
                                    if status.is_empty() {
                                        None
                                    } else {
                                        Some(status.as_str())
                                    },
                                );
                            } else {
                                bridge.send_error(
                                    session_id,
                                    if status.is_empty() {
                                        "Voice could not start on the PC. Please try again."
                                    } else {
                                        status.as_str()
                                    },
                                );
                            }
                        }
                        line.close();
                    }
                    // Phone protocol states are fixed
                    // (listening|thinking|speaking|ended); Connecting
                    // rides as thinking with a clear message.
                    LiveState::Connecting => line.state(
                        "thinking",
                        Some("Connecting to Gemini Live..."),
                    ),
                    LiveState::Listening => {
                        flush_reply(line, &reply_buffer);
                        flush_transcripts(line, &user_text, &assistant_text);
                        if ready.load(Ordering::SeqCst) {
                            line.state("listening", None);
                        }
                    }
                    LiveState::Thinking => {
                        line.state("thinking", None)
                    }
                    LiveState::Working => line.state(
                        "thinking",
                        Some("Working on it"),
                    ),
                    LiveState::Speaking => {
                        line.state("speaking", None)
                    }
                },
                LiveEvent::UserText(t) => {
                    user_text.lock().unwrap().push_str(&t);
                }
                LiveEvent::AssistantText(t) => {
                    assistant_text.lock().unwrap().push_str(&t);
                }
                LiveEvent::ReplyAudio(pcm) => {
                    let mut buf = reply_buffer.lock().unwrap();
                    buf.extend_from_slice(&pcm);
                    while buf.len() >= REPLY_SAMPLES_40MS {
                        let chunk: Vec<i16> =
                            buf.drain(..REPLY_SAMPLES_40MS).collect();
                        line.put(Item::Sound(chunk, false));
                    }
                }
                LiveEvent::Flush => {
                    reply_buffer.lock().unwrap().clear();
                    line.hush();
                    bridge.send_json(serde_json::json!({
                        "type": "voice_flush",
                        "sessionId": session_id,
                    }));
                }
                LiveEvent::Status(msg) => {
                    *last_status.lock().unwrap() = msg;
                }
                // "Yes" can be said on the phone too.
                LiveEvent::ConfirmationNeeded { prompt } => {
                    line.state("listening", Some(&prompt));
                }
                LiveEvent::ConfirmationDone
                | LiveEvent::Level(_)
                | LiveEvent::TimeLeft(_) => {
                    // Confirmation asks keep using the existing confirm
                    // messages from core; the GUI banner also shows them.
                }
            }
        });

        let handle = super::start_session(
            key,
            self.adapter.clone(),
            false, // phone mic, not PC mic
            // The reply plays on the phone, or is only written there.
            msg["quiet"].as_bool().unwrap_or(false),
            None,
            on_event,
        );
        *self.session.lock().unwrap() = Some(BridgeSession {
            id: session_id,
            handle,
            line,
        });
    }
}

fn flush_reply(line: &Line, reply_buffer: &Mutex<Vec<i16>>) {
    let chunk: Vec<i16> = reply_buffer.lock().unwrap().drain(..).collect();
    if chunk.is_empty() {
        return;
    }
    // Pad the final partial chunk to 40 ms so chunking stays uniform.
    let mut chunk = chunk;
    if chunk.len() < REPLY_SAMPLES_40MS {
        chunk.resize(REPLY_SAMPLES_40MS, 0);
    }
    line.put(Item::Sound(chunk, true));
}

fn flush_transcripts(line: &Line, user_text: &Mutex<String>, assistant_text: &Mutex<String>) {
    for (role, buf) in [("user", user_text), ("assistant", assistant_text)] {
        let text = std::mem::take(&mut *buf.lock().unwrap());
        let text = text.trim();
        if !text.is_empty() {
            line.put(Item::Text(serde_json::json!({
                "type": "voice_transcript",
                "sessionId": line.session_id,
                "role": role,
                "text": text,
                "final": true,
            })));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip_matches_contract() {
        let pcm = vec![0i16, 100, -100, 32767, -32768];
        let bytes = encode_frame(KIND_MIC, 0, 7, 123456, &pcm);
        assert_eq!(&bytes[0..4], b"RPA1");
        assert_eq!(bytes[4], 1);
        assert_eq!(bytes[5], 0);
        assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 16);
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 7);
        assert_eq!(
            u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
            123456
        );
        let decoded = decode_frame(&bytes).unwrap();
        assert_eq!(decoded.pcm16, pcm);
        assert_eq!(decoded.session_id, 123456);
    }

    #[test]
    fn chunk_sizes_are_40ms() {
        assert_eq!(MIC_SAMPLES_40MS * 2, 1280);
        assert_eq!(REPLY_SAMPLES_40MS * 2, 1920);
        let mic = encode_frame(KIND_MIC, 0, 0, 1, &vec![0; MIC_SAMPLES_40MS]);
        assert_eq!(mic.len(), 16 + 1280);
        let reply = encode_frame(KIND_REPLY, 1, 0, 1, &vec![0; REPLY_SAMPLES_40MS]);
        assert_eq!(reply.len(), 16 + 1920);
        assert_eq!(reply[5], 1);
    }

    #[derive(Default)]
    struct Phone {
        got: Mutex<Vec<(Instant, String)>>,
    }

    impl VoiceDownlink for Phone {
        fn send_text(&self, json: String) {
            let v: serde_json::Value = serde_json::from_str(&json).unwrap();
            let what = v["state"].as_str().unwrap_or(v["type"].as_str().unwrap()).to_string();
            self.got.lock().unwrap().push((Instant::now(), what));
        }
        fn send_binary(&self, frame: Vec<u8>) {
            let frame = decode_frame(&frame).unwrap();
            self.got.lock().unwrap().push((Instant::now(), format!("sound {}", frame.seq)));
        }
        fn set_voice_active(&self, _: bool) {}
    }

    /// Two seconds of reply come at once. The phone gets them at the
    /// speed of speech, all of them, and "listening" comes after them.
    #[test]
    fn the_phone_gets_the_reply_at_the_speed_of_speech() {
        let phone = Arc::new(Phone::default());
        let line = Line::open(phone.clone(), 5);
        let began = Instant::now();
        for _ in 0..50 {
            line.state("speaking", None);
            line.put(Item::Sound(vec![1; REPLY_SAMPLES_40MS], false));
        }
        line.state("listening", None);
        line.close();
        std::thread::sleep(Duration::from_millis(1_800));
        let got = phone.got.lock().unwrap();
        let names: Vec<&str> = got.iter().map(|(_, what)| what.as_str()).collect();
        assert_eq!(names.len(), 52, "a state is told once: {names:?}");
        assert_eq!((names[0], names[1], names[50], names[51]), ("speaking", "sound 0", "sound 49", "listening"));
        let early = got.iter().filter(|(at, _)| *at - began < Duration::from_millis(100)).count();
        assert!((15..=25).contains(&early), "{early} at once");
        assert!(got[51].0 - began > Duration::from_millis(1_100));
    }

    #[test]
    fn after_an_interruption_the_rest_is_not_sent() {
        let phone = Arc::new(Phone::default());
        let line = Line::open(phone.clone(), 5);
        for _ in 0..50 {
            line.put(Item::Sound(vec![1; REPLY_SAMPLES_40MS], false));
        }
        std::thread::sleep(Duration::from_millis(100));
        line.hush();
        line.state("listening", None);
        std::thread::sleep(Duration::from_millis(1_500));
        let got = phone.got.lock().unwrap();
        assert!(got.len() < 25, "{}", got.len());
        assert_eq!(got.last().unwrap().1, "listening");
    }

    #[test]
    fn rejects_bad_magic() {
        assert!(decode_frame(b"XXXX................").is_none());
        assert!(decode_frame(b"RPA1").is_none());
    }
}
