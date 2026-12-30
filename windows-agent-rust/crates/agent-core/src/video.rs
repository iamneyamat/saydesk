//! The screen as real video (H.264) for the phone. Only what changed is
//! sent, so it is smoother than single pictures and needs less data.
//!
//! The phone asks with `"video": "h264"` in its `stream` message. The PC
//! answers with one `video` text message (the size) and then binary
//! frames; phones that do not ask still get pictures.
//!
//! Binary frame, little-endian: `SDV1`, flags (bit 0 = a picture that
//! needs no earlier one), one byte 0, header length (16) as u16,
//! sequence number u32, time in milliseconds u32, then H.264 with start
//! codes. A frame without H.264 says that nothing moved, so that the
//! phone knows its picture is still true.

use crate::masking::{CapturePrivacy, MaskReason};
use crate::protocol::CmdError;
use serde_json::json;
use std::time::{Duration, Instant};

pub const VIDEO_MAGIC: &[u8; 4] = b"SDV1";
pub const VIDEO_HEADER_LEN: usize = 16;
pub const MAX_FPS: u32 = 30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoWanted {
    pub max_width: u32,
    pub fps: u32,
}

impl VideoWanted {
    pub fn clamped(fps: Option<i64>, width: Option<i64>) -> Self {
        Self {
            fps: fps.unwrap_or(24).clamp(1, MAX_FPS as i64) as u32,
            max_width: width.unwrap_or(1280).clamp(320, 1920) as u32,
        }
    }
    pub fn interval(&self) -> Duration {
        Duration::from_micros(1_000_000 / self.fps.max(1) as u64)
    }
    /// The most this size and speed can make use of, in bits a second.
    pub fn best_rate(&self) -> u32 {
        let pixels = self.max_width as u64 * (self.max_width as u64 * 9 / 16);
        ((pixels * self.fps as u64) / 7).clamp(600_000, 8_000_000) as u32
    }
}

/// One look of the video source.
#[derive(Debug, PartialEq)]
pub enum VideoEvent {
    Frame { key: bool, data: Vec<u8> },
    /// Nothing on the screen moved.
    Still,
    /// The screen must not be shown now.
    Hidden(MaskReason),
}

/// The screen as video. Made and used on one thread.
pub trait ScreenVideo {
    fn size(&self) -> (u32, u32);
    /// `fresh`: send a picture that needs no earlier one, even if
    /// nothing moved.
    fn next(&mut self, privacy: &CapturePrivacy, fresh: bool) -> Result<VideoEvent, CmdError>;
    fn set_rate(&mut self, bits_per_second: u32);
}

pub fn video_message(width: u32, height: u32, fps: u32) -> String {
    json!({"type": "video", "codec": "h264", "width": width, "height": height, "fps": fps})
        .to_string()
}

pub fn encode_frame(key: bool, sequence: u32, at_ms: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(VIDEO_HEADER_LEN + data.len());
    out.extend_from_slice(VIDEO_MAGIC);
    out.push(key as u8);
    out.push(0);
    out.extend_from_slice(&(VIDEO_HEADER_LEN as u16).to_le_bytes());
    out.extend_from_slice(&sequence.to_le_bytes());
    out.extend_from_slice(&at_ms.to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// Finds the data rate this connection can carry: down quickly when
/// frames pile up, up again slowly.
#[derive(Debug)]
pub struct RateControl {
    best: u32,
    pub rate: u32,
    calm_since: Instant,
    last_drop: Option<Instant>,
}

impl RateControl {
    const FLOOR: u32 = 250_000;

    pub fn new(best: u32, now: Instant) -> Self {
        Self { best, rate: best / 2, calm_since: now, last_drop: None }
    }

    /// Frames are waiting. Returns the new rate if it changed.
    pub fn crowded(&mut self, now: Instant) -> Option<u32> {
        self.calm_since = now;
        if self.last_drop.is_some_and(|at| now - at < Duration::from_millis(700)) {
            return None;
        }
        self.last_drop = Some(now);
        self.change(self.rate / 10 * 6)
    }

    /// The network took everything at once.
    pub fn clear(&mut self, now: Instant) -> Option<u32> {
        if now - self.calm_since < Duration::from_secs(3) {
            return None;
        }
        self.calm_since = now;
        self.change(self.rate / 4 * 5)
    }

    fn change(&mut self, to: u32) -> Option<u32> {
        let to = to.clamp(Self::FLOOR.min(self.best), self.best);
        (to != self.rate).then(|| {
            self.rate = to;
            to
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_phone_asks_for_stays_within_reason() {
        assert_eq!(VideoWanted::clamped(Some(500), Some(9000)), VideoWanted { max_width: 1920, fps: 30 });
        assert_eq!(VideoWanted::clamped(Some(0), Some(1)), VideoWanted { max_width: 320, fps: 1 });
        assert_eq!(VideoWanted::clamped(None, None), VideoWanted { max_width: 1280, fps: 24 });
        assert!(VideoWanted::clamped(None, None).best_rate() > 2_000_000);
    }

    #[test]
    fn a_frame_carries_its_header() {
        let frame = encode_frame(true, 7, 0x0102, &[9, 9]);
        assert_eq!(frame, b"SDV1\x01\x00\x10\x00\x07\x00\x00\x00\x02\x01\x00\x00\x09\x09");
    }

    #[test]
    fn a_slow_network_gets_less_and_recovers() {
        let mut now = Instant::now();
        let mut rate = RateControl::new(4_000_000, now);
        assert_eq!(rate.rate, 2_000_000);
        assert_eq!(rate.crowded(now), Some(1_200_000));
        assert_eq!(rate.crowded(now), None, "one drop at a time");
        for _ in 0..20 {
            now += Duration::from_secs(1);
            rate.crowded(now);
        }
        assert_eq!(rate.rate, 250_000);
        assert_eq!(rate.clear(now + Duration::from_secs(1)), None);
        for _ in 0..40 {
            now += Duration::from_secs(4);
            rate.clear(now);
        }
        assert_eq!(rate.rate, 4_000_000);
    }
}
