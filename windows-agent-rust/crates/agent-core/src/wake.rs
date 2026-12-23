//! Wake polling logic (inventory §11): pure decision functions; the
//! Windows waitable-timer arming lives in `platform_windows`, the relay
//! poll itself in `relay`. Shutdown wake is NOT implemented (no WoL).

use std::time::Duration;

#[derive(Debug, Clone)]
pub struct WakeConfig {
    pub enabled: bool,
    pub interval_minutes: u32,
    pub resleep: bool,
    pub relay_url: String,
    pub pairing_code: String,
}

impl WakeConfig {
    pub fn usable(&self) -> bool {
        self.enabled && !self.relay_url.trim().is_empty() && !self.pairing_code.trim().is_empty()
    }
    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.interval_minutes.clamp(5, 15) as u64 * 60)
    }
    pub fn short_code_warning(&self) -> bool {
        self.pairing_code.chars().count() < 20
    }
}

/// Poll collection rules: wait until authed and (a frame pending or
/// 2.5 s quiet after last frame/auth); collect deadline 15 s from poll
/// start; max 50 frames; overall poll cap 5 min.
#[derive(Debug, Clone)]
pub struct PollCollector {
    pub frames_delivered: usize,
    pub quiet_needed: Duration,
    pub collect_deadline: Duration,
    pub overall_cap: Duration,
    pub max_frames: usize,
}

impl Default for PollCollector {
    fn default() -> Self {
        Self {
            frames_delivered: 0,
            quiet_needed: Duration::from_millis(2500),
            collect_deadline: Duration::from_secs(15),
            overall_cap: Duration::from_secs(300),
            max_frames: 50,
        }
    }
}

impl PollCollector {
    /// Should collection stop? `elapsed` since poll start,
    /// `since_last_frame` since last frame (or auth).
    pub fn should_stop(&self, elapsed: Duration, since_last_frame: Duration, authed: bool) -> bool {
        if elapsed >= self.overall_cap {
            return true;
        }
        if self.frames_delivered >= self.max_frames {
            return true;
        }
        if !authed {
            return elapsed >= self.collect_deadline;
        }
        if elapsed >= self.collect_deadline && self.frames_delivered == 0 {
            return true;
        }
        since_last_frame >= self.quiet_needed
    }
}

/// Re-sleep decision (all conditions, v1 §11).
#[derive(Debug, Clone, Copy)]
pub struct ResleepInputs {
    pub resleep_enabled: bool,
    pub was_asleep_during_wait: bool,
    pub frames_delivered: usize,
    pub poll_failed: bool,
    /// Seconds since last user input; None = unknown.
    pub idle_seconds: Option<u64>,
    /// Last input happened before the resume moment.
    pub last_input_before_resume: Option<bool>,
}

pub fn should_resleep(inputs: &ResleepInputs) -> bool {
    if !inputs.resleep_enabled
        || !inputs.was_asleep_during_wait
        || inputs.frames_delivered > 0
        || inputs.poll_failed
    {
        return false;
    }
    match inputs.idle_seconds {
        None => true, // idle unknown -> allowed
        Some(idle) if idle >= 90 => true,
        Some(_) => inputs.last_input_before_resume == Some(true),
    }
}

/// Suspend/resume heuristic fallback: wall-vs-monotonic gap > 60 s
/// means the PC slept during the wait.
pub fn slept_during_wait(wall_elapsed: Duration, monotonic_elapsed: Duration) -> bool {
    wall_elapsed > monotonic_elapsed + Duration::from_secs(60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resleep_rules() {
        let base = ResleepInputs {
            resleep_enabled: true,
            was_asleep_during_wait: true,
            frames_delivered: 0,
            poll_failed: false,
            idle_seconds: None,
            last_input_before_resume: None,
        };
        assert!(should_resleep(&base));
        assert!(!should_resleep(&ResleepInputs { frames_delivered: 1, ..base }));
        assert!(!should_resleep(&ResleepInputs { poll_failed: true, ..base }));
        assert!(!should_resleep(&ResleepInputs { was_asleep_during_wait: false, ..base }));
        assert!(!should_resleep(&ResleepInputs {
            idle_seconds: Some(10), last_input_before_resume: Some(false), ..base
        }));
        assert!(should_resleep(&ResleepInputs {
            idle_seconds: Some(10), last_input_before_resume: Some(true), ..base
        }));
        assert!(should_resleep(&ResleepInputs { idle_seconds: Some(120), ..base }));
    }

    #[test]
    fn collector_stops() {
        let c = PollCollector::default();
        assert!(c.should_stop(Duration::from_secs(16), Duration::from_secs(16), false));
        assert!(!c.should_stop(Duration::from_secs(3), Duration::from_millis(100), true));
        assert!(c.should_stop(Duration::from_secs(3), Duration::from_secs(3), true));
        assert!(c.should_stop(Duration::from_secs(301), Duration::ZERO, true));
    }

    #[test]
    fn config_usable_and_clamp() {
        let cfg = WakeConfig {
            enabled: true, interval_minutes: 99, resleep: true,
            relay_url: "https://x".into(), pairing_code: "A".repeat(20),
        };
        assert!(cfg.usable());
        assert_eq!(cfg.interval(), Duration::from_secs(15 * 60));
    }
}
