//! Adaptive live-frame stream logic (inventory §9.4): sequential
//! capture/encode/send, never queued; EMA cost drives quality/width.

use std::time::Duration;

#[derive(Debug, Clone)]
pub struct StreamParams {
    pub enabled: bool,
    pub fps: u32,
    pub width: u32,
    pub quality: Option<u32>,
}

impl StreamParams {
    /// v1 clamps: fps 1-10 (default 2), width 320-2560 (default 1280),
    /// quality 50-80 when given.
    pub fn clamped(enabled: bool, fps: Option<i64>, width: Option<i64>, quality: Option<i64>) -> Self {
        Self {
            enabled,
            fps: fps.unwrap_or(2).clamp(1, 10) as u32,
            width: width.unwrap_or(1280).clamp(320, 2560) as u32,
            quality: quality.map(|q| q.clamp(50, 80) as u32),
        }
    }
    pub fn interval(&self) -> Duration {
        Duration::from_millis(1000 / self.fps.max(1) as u64)
    }
}

#[derive(Debug, Clone)]
pub struct AdaptiveStream {
    params: StreamParams,
    quality_cap: u32,
    pub quality: u32,
    pub width: u32,
    width_floor: u32,
    ema_ms: Option<f64>,
    fast_frames: u32,
}

impl AdaptiveStream {
    pub fn new(params: StreamParams) -> Self {
        let quality_cap = params.quality.unwrap_or(80);
        let initial = params.quality.unwrap_or(if params.fps >= 8 {
            55
        } else if params.fps >= 4 {
            65
        } else {
            75
        });
        Self {
            width: params.width,
            width_floor: params.width.min(640),
            quality: initial.clamp(50, quality_cap),
            quality_cap,
            params,
            ema_ms: None,
            fast_frames: 0,
        }
    }

    pub fn params(&self) -> &StreamParams {
        &self.params
    }

    /// Feed one frame's capture+encode+send cost; returns how long to
    /// wait before the next frame (remaining interval).
    pub fn on_frame_cost(&mut self, cost: Duration) -> Duration {
        let cost_ms = cost.as_secs_f64() * 1000.0;
        let ema = match self.ema_ms {
            None => cost_ms,
            Some(old) => 0.6 * old + 0.4 * cost_ms,
        };
        self.ema_ms = Some(ema);
        let interval_ms = self.params.interval().as_secs_f64() * 1000.0;

        if ema > 0.95 * interval_ms {
            self.fast_frames = 0;
            if self.quality > 50 {
                self.quality = self.quality.saturating_sub(10).max(50);
            } else if self.width > self.width_floor {
                self.width = (self.width * 3 / 4).max(self.width_floor);
            }
        } else if ema < 0.45 * interval_ms {
            self.fast_frames += 1;
            if self.fast_frames >= 8 {
                self.fast_frames = 0;
                if self.width < self.params.width {
                    self.width = (self.width * 4 / 3 + 1).min(self.params.width);
                } else if self.quality < self.quality_cap {
                    self.quality = (self.quality + 5).min(self.quality_cap);
                }
            }
        } else {
            self.fast_frames = 0;
        }

        let interval = self.params.interval();
        interval.saturating_sub(cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_and_initial_quality() {
        let p = StreamParams::clamped(true, Some(99), Some(100), Some(10));
        assert_eq!((p.fps, p.width, p.quality), (10, 320, Some(50)));
        let s = AdaptiveStream::new(StreamParams::clamped(true, Some(2), Some(1280), None));
        assert_eq!(s.quality, 75);
        let s = AdaptiveStream::new(StreamParams::clamped(true, Some(10), Some(1280), None));
        assert_eq!(s.quality, 55);
    }

    #[test]
    fn slow_link_drops_quality_then_width() {
        let mut s = AdaptiveStream::new(StreamParams::clamped(true, Some(2), Some(1280), None));
        for _ in 0..10 {
            s.on_frame_cost(Duration::from_millis(900));
        }
        assert_eq!(s.quality, 50);
        assert!(s.width < 1280, "width should shrink after quality floor: {}", s.width);
        assert!(s.width >= 640);
    }

    #[test]
    fn fast_link_recovers_after_8_frames() {
        let mut s = AdaptiveStream::new(StreamParams::clamped(true, Some(2), Some(1280), Some(80)));
        s.quality = 50;
        s.width = 640;
        for _ in 0..8 {
            s.on_frame_cost(Duration::from_millis(10));
        }
        assert!(s.width > 640);
    }
}
