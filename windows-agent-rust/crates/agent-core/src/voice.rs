//! Phone voice contract (phone-app/OVERLAY-VOICE.md): binary RPA1
//! audio frames + `voice_*` JSON over the same WebSocket. The Gemini
//! Live session runs on the PC (GUI/live-agent crate implements
//! [`LiveVoiceHandler`]); the phone is a thin audio endpoint and the
//! API key never reaches it.
//!
//! Backward compatible: unknown/malformed binary frames are dropped
//! safely; old phones ignore `voice_*` JSON and binary frames.

use crate::dispatcher::ProviderError;
use crate::platform::BoxFuture;
use crate::protocol::Frame;
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio::sync::mpsc;

pub const VOICE_MAGIC: &[u8; 4] = b"RPA1";
pub const VOICE_HEADER_LEN: usize = 16;
pub const KIND_MIC: u8 = 1;
pub const KIND_REPLY: u8 = 2;
pub const MIC_SAMPLE_RATE: u32 = 16_000;
pub const REPLY_SAMPLE_RATE: u32 = 24_000;
/// 40 ms chunks: mic 1280 B, reply 1920 B payload. Smaller chunks
/// would blow the relay's 1800 messages/minute/socket cap.
pub const MIC_CHUNK_BYTES: usize = 1280;
pub const REPLY_CHUNK_BYTES: usize = 1920;

#[derive(Debug, Clone, PartialEq)]
pub struct VoiceFrame {
    pub kind: u8,
    pub end_of_turn: bool,
    pub sequence: u32,
    pub session_id: u32,
    pub pcm: Vec<u8>,
}

impl VoiceFrame {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(VOICE_HEADER_LEN + self.pcm.len());
        out.extend_from_slice(VOICE_MAGIC);
        out.push(self.kind);
        out.push(if self.end_of_turn { 1 } else { 0 });
        out.extend_from_slice(&(VOICE_HEADER_LEN as u16).to_le_bytes());
        out.extend_from_slice(&self.sequence.to_le_bytes());
        out.extend_from_slice(&self.session_id.to_le_bytes());
        out.extend_from_slice(&self.pcm);
        out
    }

    /// Parse; None = not a voice frame / malformed (safe-drop).
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() < VOICE_HEADER_LEN || &data[0..4] != VOICE_MAGIC {
            return None;
        }
        let header_len = u16::from_le_bytes([data[6], data[7]]) as usize;
        if header_len < VOICE_HEADER_LEN || data.len() < header_len {
            return None;
        }
        let pcm = data[header_len..].to_vec();
        if pcm.len() % 2 != 0 {
            return None; // s16le payload must be even
        }
        Some(Self {
            kind: data[4],
            end_of_turn: data[5] & 1 != 0,
            sequence: u32::from_le_bytes(data[8..12].try_into().ok()?),
            session_id: u32::from_le_bytes(data[12..16].try_into().ok()?),
            pcm,
        })
    }
}

#[derive(Debug, Clone)]
pub struct VoiceStart {
    pub session_id: u32,
    pub format: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub chunk_ms: u32,
    /// The phone shows the answers and does not speak them.
    pub quiet: bool,
}

/// Sends voice replies back to the phone (JSON control + binary PCM).
#[derive(Clone)]
pub struct VoiceSink {
    tx: mpsc::Sender<Frame>,
    session_id: u32,
    sequence: std::sync::Arc<AtomicU32>,
}

impl VoiceSink {
    pub fn new(tx: mpsc::Sender<Frame>, session_id: u32) -> Self {
        Self { tx, session_id, sequence: std::sync::Arc::new(AtomicU32::new(0)) }
    }
    pub fn session_id(&self) -> u32 {
        self.session_id
    }
    fn send_json(&self, value: serde_json::Value) {
        let _ = self.tx.try_send(Frame::Text(value.to_string()));
    }
    /// Gemini session open, phone may send audio.
    pub fn ready(&self) {
        self.send_json(json!({"type": "voice_ready", "sessionId": self.session_id}));
    }
    pub fn error(&self, message: &str) {
        self.send_json(json!({
            "type": "voice_error", "sessionId": self.session_id, "message": message,
        }));
    }
    pub fn state(&self, state: &str, message: Option<&str>) {
        let mut obj = json!({
            "type": "voice_state", "sessionId": self.session_id, "state": state,
        });
        if let Some(message) = message {
            obj["message"] = json!(message);
        }
        self.send_json(obj);
    }
    pub fn transcript(&self, role: &str, text: &str, is_final: bool) {
        self.send_json(json!({
            "type": "voice_transcript", "sessionId": self.session_id,
            "role": role, "text": text, "final": is_final,
        }));
    }
    /// Drop queued reply audio on the phone now (barge-in).
    pub fn flush(&self) {
        self.send_json(json!({"type": "voice_flush", "sessionId": self.session_id}));
    }
    /// Reply PCM (24 kHz s16le mono), chunked to 40 ms frames.
    pub fn send_reply_pcm(&self, pcm: &[u8], end_of_turn: bool) {
        let chunks: Vec<&[u8]> = if pcm.is_empty() {
            vec![&[]]
        } else {
            pcm.chunks(REPLY_CHUNK_BYTES).collect()
        };
        let last = chunks.len() - 1;
        for (i, chunk) in chunks.into_iter().enumerate() {
            let frame = VoiceFrame {
                kind: KIND_REPLY,
                end_of_turn: end_of_turn && i == last,
                sequence: self.sequence.fetch_add(1, Ordering::SeqCst),
                session_id: self.session_id,
                pcm: chunk.to_vec(),
            };
            let _ = self.tx.try_send(Frame::Binary(frame.encode()));
        }
    }
}

/// Live-voice handler implemented by the GUI/live-agent crate.
/// One voice session per phone connection; a second `voice_start`
/// replaces the first (core calls `stop` for the old session).
pub trait LiveVoiceHandler: Send + Sync {
    /// Open the provider live session. On Ok, core expects the handler
    /// to call `sink.ready()` when audio can be accepted. Errors must
    /// carry provider status/message (never the API key).
    fn start<'a>(
        &'a self,
        start: VoiceStart,
        sink: VoiceSink,
    ) -> BoxFuture<'a, Result<(), ProviderError>>;
    /// Mic PCM chunk (16 kHz s16le mono), in order.
    fn audio<'a>(
        &'a self,
        session_id: u32,
        sequence: u32,
        end_of_turn: bool,
        pcm: Vec<u8>,
    ) -> BoxFuture<'a, ()>;
    /// User talked over the reply: stop current reply turn; core also
    /// sends `voice_flush` to the phone.
    fn interrupt<'a>(&'a self, session_id: u32) -> BoxFuture<'a, ()>;
    /// Release the session (voice_stop, socket close, replacement).
    fn stop<'a>(&'a self, session_id: u32) -> BoxFuture<'a, ()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_and_safe_drop() {
        let frame = VoiceFrame {
            kind: KIND_MIC,
            end_of_turn: true,
            sequence: 42,
            session_id: 123456,
            pcm: vec![0u8; MIC_CHUNK_BYTES],
        };
        let encoded = frame.encode();
        assert_eq!(encoded.len(), 16 + 1280);
        assert_eq!(&encoded[0..4], b"RPA1");
        assert_eq!(VoiceFrame::decode(&encoded), Some(frame));
        // Malformed/unknown binary safe-drops.
        assert_eq!(VoiceFrame::decode(b"hello"), None);
        assert_eq!(VoiceFrame::decode(&[0u8; 100]), None);
        let mut odd = encoded.clone();
        odd.push(1);
        assert_eq!(VoiceFrame::decode(&odd), None);
    }
}
