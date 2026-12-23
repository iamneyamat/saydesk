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

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::adapter::{CoreAdapter, PhoneAudioFrame};
use crate::providers::secret_store::KEY_GEMINI;
use crate::providers::SecretStore;

use super::{LiveEvent, LiveSessionHandle, LiveState};

pub const MAGIC: &[u8; 4] = b"RPA1";
pub const KIND_MIC: u8 = 1;
pub const KIND_REPLY: u8 = 2;
pub const HEADER_LEN: usize = 16;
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

struct BridgeSession {
    id: u32,
    handle: Arc<LiveSessionHandle>,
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
                    seq: frame.seq as u64,
                    timestamp_ms: 0,
                });
            }
        }
        true
    }

    /// Socket closed: release the session without replying.
    pub fn on_disconnect(&self) {
        if let Some(s) = self.session.lock().unwrap().take() {
            s.handle.stop();
        }
        self.downlink.set_voice_active(false);
        self.adapter.set_phone_audio_sink(None);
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
            self.downlink.set_voice_active(false);
            self.adapter.set_phone_audio_sink(None);
            if reply_ended {
                self.send_state(session_id, "ended", None);
            }
        }
    }

    fn start(self: &Arc<Self>, session_id: u32, msg: &serde_json::Value) {
        // One session per phone connection: a second start replaces it.
        if let Some(old) = self.session.lock().unwrap().take() {
            old.handle.stop();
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
                "No Gemini key on the PC yet. On the PC, open Connect AI, \
                 press Get free key, and paste the free key there.",
            );
            return;
        };

        self.downlink.set_voice_active(true);
        let bridge = self.clone();
        let ready = Arc::new(AtomicBool::new(false));
        let reply_seq = Arc::new(AtomicU32::new(0));
        let reply_buffer: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::new()));
        let user_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let assistant_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let last_status: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

        let on_event: super::EventFn = Arc::new(move |event: LiveEvent| {
            match event {
                LiveEvent::Ready => {
                    ready.store(true, Ordering::SeqCst);
                    bridge.send_json(serde_json::json!({
                        "type": "voice_ready",
                        "sessionId": session_id,
                    }));
                    bridge.send_state(session_id, "listening", None);
                }
                LiveEvent::State(state) => match state {
                    LiveState::Stopped => {
                        // Flush any partial reply chunk + transcripts.
                        flush_reply(&bridge, session_id, &reply_seq, &reply_buffer, true);
                        flush_transcripts(
                            &bridge,
                            session_id,
                            &user_text,
                            &assistant_text,
                        );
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
                            bridge.adapter.set_phone_audio_sink(None);
                            if ready.load(Ordering::SeqCst) {
                                bridge.send_state(
                                    session_id,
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
                    }
                    // Phone protocol states are fixed
                    // (listening|thinking|speaking|ended); Connecting
                    // rides as thinking with a clear message.
                    LiveState::Connecting => bridge.send_state(
                        session_id,
                        "thinking",
                        Some("Connecting to Gemini Live..."),
                    ),
                    LiveState::Listening => {
                        flush_reply(&bridge, session_id, &reply_seq, &reply_buffer, true);
                        flush_transcripts(
                            &bridge,
                            session_id,
                            &user_text,
                            &assistant_text,
                        );
                        if ready.load(Ordering::SeqCst) {
                            bridge.send_state(session_id, "listening", None);
                        }
                    }
                    LiveState::Thinking => {
                        bridge.send_state(session_id, "thinking", None)
                    }
                    LiveState::Working => bridge.send_state(
                        session_id,
                        "thinking",
                        Some("Working on it"),
                    ),
                    LiveState::Speaking => {
                        bridge.send_state(session_id, "speaking", None)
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
                        let seq = reply_seq.fetch_add(1, Ordering::SeqCst);
                        bridge.downlink.send_binary(encode_frame(
                            KIND_REPLY,
                            0,
                            seq,
                            session_id,
                            &chunk,
                        ));
                    }
                }
                LiveEvent::Flush => {
                    reply_buffer.lock().unwrap().clear();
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
                    bridge.send_state(session_id, "listening", Some(&prompt));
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
            on_event,
        );
        self.adapter.set_phone_audio_sink(Some(Arc::new(
            super::SessionPhoneSink(handle.clone()),
        )));
        *self.session.lock().unwrap() = Some(BridgeSession {
            id: session_id,
            handle,
        });
    }
}

fn flush_reply(
    bridge: &Arc<PhoneVoiceBridge>,
    session_id: u32,
    reply_seq: &Arc<AtomicU32>,
    reply_buffer: &Arc<Mutex<Vec<i16>>>,
    end_of_turn: bool,
) {
    let chunk: Vec<i16> = reply_buffer.lock().unwrap().drain(..).collect();
    if chunk.is_empty() {
        return;
    }
    // Pad the final partial chunk to 40 ms so chunking stays uniform.
    let mut chunk = chunk;
    if chunk.len() < REPLY_SAMPLES_40MS {
        chunk.resize(REPLY_SAMPLES_40MS, 0);
    }
    let seq = reply_seq.fetch_add(1, Ordering::SeqCst);
    bridge.downlink.send_binary(encode_frame(
        KIND_REPLY,
        if end_of_turn { 1 } else { 0 },
        seq,
        session_id,
        &chunk,
    ));
}

fn flush_transcripts(
    bridge: &Arc<PhoneVoiceBridge>,
    session_id: u32,
    user_text: &Arc<Mutex<String>>,
    assistant_text: &Arc<Mutex<String>>,
) {
    for (role, buf) in [("user", user_text), ("assistant", assistant_text)] {
        let text = std::mem::take(&mut *buf.lock().unwrap());
        let text = text.trim();
        if !text.is_empty() {
            bridge.send_json(serde_json::json!({
                "type": "voice_transcript",
                "sessionId": session_id,
                "role": role,
                "text": text,
                "final": true,
            }));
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

    #[test]
    fn rejects_bad_magic() {
        assert!(decode_frame(b"XXXX................").is_none());
        assert!(decode_frame(b"RPA1").is_none());
    }
}
