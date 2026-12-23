//! Onboarding wizard flow state: the one place that decides how
//! Next / Back / Skip / Finish move between steps.
//!
//! Invariant (the bug this fixes): actions inside a step — Connect
//! AI, the voice/mic test, showing the phone-pair QR — never leave
//! the wizard. Only Finish on the last step closes it, and only
//! Finish marks setup done (`wizard_done`). Skip moves one step
//! forward, exactly like Next, but records that the step was
//! skipped; it never exits either.

/// Welcome/guideline, Connect AI, voice/mic test, theme, floating
/// style, phone pair QR, practice.
pub const STEP_COUNT: i32 = 7;
pub const LAST_STEP: i32 = STEP_COUNT - 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WizardFlow {
    pub open: bool,
    pub step: i32,
    /// Setup finished (Finish pressed on the last step). This is
    /// what gets persisted as `wizard_done=1`.
    pub done: bool,
    pub skipped: [bool; STEP_COUNT as usize],
}

impl Default for WizardFlow {
    fn default() -> Self {
        Self::new(false, 0)
    }
}

impl WizardFlow {
    pub fn new(open: bool, step: i32) -> Self {
        Self {
            open,
            step: step.clamp(0, LAST_STEP),
            done: false,
            skipped: [false; STEP_COUNT as usize],
        }
    }

    /// The UI can also set the step directly (Settings re-runs the
    /// wizard from step 0, the screenshot harness jumps to a step).
    /// Trust the UI's open/step when they disagree with us, so the
    /// next transition starts from what the user actually sees.
    pub fn sync_from_ui(&mut self, open: bool, step: i32) {
        let step = step.clamp(0, LAST_STEP);
        if open != self.open || step != self.step {
            self.open = open;
            self.step = step;
            if open && step == 0 {
                // A fresh run: yesterday's skips are not today's.
                self.skipped = [false; STEP_COUNT as usize];
            }
        }
    }

    /// An in-step action (connect a provider, start/stop the mic
    /// test, copy the pairing code, pick a theme...). It must not
    /// navigate anywhere: same step, still open, not done.
    pub fn stay(&mut self) {
        // Deliberately no state change. Named so call sites and
        // tests state the invariant instead of assuming it.
    }

    /// Next: one step forward. On the last step it does nothing —
    /// leaving is Finish's job, never Next's.
    pub fn next(&mut self) -> bool {
        if !self.open || self.step >= LAST_STEP {
            return false;
        }
        self.step += 1;
        true
    }

    /// Back: one step back, clamped at the first step.
    pub fn back(&mut self) -> bool {
        if !self.open || self.step <= 0 {
            return false;
        }
        self.step -= 1;
        true
    }

    /// Skip this step: forward one, like Next, and remember it was
    /// skipped. Skipping the last step does not exit; the user
    /// still presses Finish there.
    pub fn skip(&mut self) -> bool {
        if !self.open || self.step >= LAST_STEP {
            return false;
        }
        self.skipped[self.step as usize] = true;
        self.step += 1;
        true
    }

    /// Finish: the ONLY way out, and only from the last step.
    /// Returns true exactly when this call closed the wizard, so
    /// the caller persists `wizard_done` only then.
    pub fn finish(&mut self) -> bool {
        if !self.open || self.step != LAST_STEP {
            return false;
        }
        self.open = false;
        self.done = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_at(step: i32) -> WizardFlow {
        WizardFlow::new(true, step)
    }

    #[test]
    fn next_walks_through_all_seven_steps_without_exiting() {
        let mut flow = open_at(0);
        for expected in 1..=LAST_STEP {
            assert!(flow.next(), "next from step {}", expected - 1);
            assert_eq!(flow.step, expected);
            assert!(flow.open, "still in the wizard at step {expected}");
            assert!(!flow.done, "not done before Finish");
        }
        // Next on the last step neither exits nor wraps.
        assert!(!flow.next());
        assert_eq!(flow.step, LAST_STEP);
        assert!(flow.open);
        assert!(!flow.done);
    }

    #[test]
    fn connect_ai_action_stays_on_its_step() {
        // Regression: welcome -> Next -> Connect AI -> connect used
        // to close the wizard and mark setup done, losing every
        // remaining step.
        let mut flow = open_at(0);
        assert!(flow.next());
        assert_eq!(flow.step, 1, "Connect AI step");
        flow.stay(); // connecting a provider inside the step
        assert!(flow.open);
        assert_eq!(flow.step, 1);
        assert!(!flow.done);
        // And the rest of setup is still reachable afterwards.
        assert!(flow.next());
        assert_eq!(flow.step, 2, "voice/mic test is next");
    }

    #[test]
    fn in_step_actions_never_exit_on_any_step() {
        for step in 0..STEP_COUNT {
            let mut flow = open_at(step);
            flow.stay();
            assert!(flow.open, "step {step} stays open");
            assert_eq!(flow.step, step);
            assert!(!flow.done, "step {step} does not mark done");
        }
    }

    #[test]
    fn back_walks_to_the_first_step_and_stops_there() {
        let mut flow = open_at(LAST_STEP);
        for expected in (0..LAST_STEP).rev() {
            assert!(flow.back());
            assert_eq!(flow.step, expected);
            assert!(flow.open);
        }
        assert!(!flow.back(), "no step before the first");
        assert_eq!(flow.step, 0);
        assert!(flow.open);
    }

    #[test]
    fn skip_advances_one_step_and_records_it_without_exiting() {
        let mut flow = open_at(1); // Connect AI
        assert!(flow.skip());
        assert_eq!(flow.step, 2);
        assert!(flow.skipped[1]);
        assert!(!flow.skipped[2]);
        assert!(flow.open);
        assert!(!flow.done);
    }

    #[test]
    fn skipping_every_step_still_ends_at_finish_not_an_exit() {
        let mut flow = open_at(0);
        while flow.skip() {}
        assert_eq!(flow.step, LAST_STEP);
        assert!(flow.open, "skip never exits, even on the last step");
        assert!(!flow.done);
        assert!(flow.skipped[..LAST_STEP as usize].iter().all(|s| *s));
        assert!(!flow.skipped[LAST_STEP as usize]);
    }

    #[test]
    fn only_finish_on_the_last_step_exits_and_marks_done() {
        for step in 0..LAST_STEP {
            let mut flow = open_at(step);
            assert!(!flow.finish(), "finish is a no-op at step {step}");
            assert!(flow.open);
            assert!(!flow.done);
        }
        let mut flow = open_at(LAST_STEP);
        assert!(flow.finish());
        assert!(!flow.open);
        assert!(flow.done);
        // A second Finish does not re-exit (caller must not
        // persist wizard_done twice off one press).
        assert!(!flow.finish());
    }

    #[test]
    fn full_run_mixed_next_skip_back_then_finish() {
        let mut flow = open_at(0);
        assert!(flow.next()); // guideline -> Connect AI
        flow.stay(); // connect inside the step
        assert!(flow.next()); // -> voice/mic test
        assert!(flow.back()); // back to Connect AI
        assert_eq!(flow.step, 1);
        assert!(flow.skip()); // skip Connect AI this time
        assert!(flow.skip()); // skip voice/mic test
        assert_eq!(flow.step, 3, "theme");
        assert!(flow.next()); // floating style
        assert!(flow.next()); // phone pair QR
        flow.stay(); // showing/copying the QR stays put
        assert!(flow.next()); // practice
        assert_eq!(flow.step, LAST_STEP);
        assert!(flow.open && !flow.done);
        assert!(flow.finish());
        assert!(!flow.open && flow.done);
    }

    #[test]
    fn closed_wizard_ignores_navigation() {
        let mut flow = WizardFlow::new(false, 3);
        assert!(!flow.next());
        assert!(!flow.back());
        assert!(!flow.skip());
        assert!(!flow.finish());
        assert_eq!(flow.step, 3);
        assert!(!flow.done);
    }

    #[test]
    fn step_is_clamped_into_range() {
        assert_eq!(WizardFlow::new(true, -5).step, 0);
        assert_eq!(WizardFlow::new(true, 99).step, LAST_STEP);
    }

    #[test]
    fn sync_from_ui_follows_a_settings_rerun() {
        let mut flow = open_at(LAST_STEP);
        assert!(flow.finish());
        flow.skipped[1] = true;
        // Settings re-opens the wizard at step 0 behind our back.
        flow.sync_from_ui(true, 0);
        assert!(flow.open);
        assert_eq!(flow.step, 0);
        assert!(!flow.skipped[1], "fresh run, fresh skips");
        assert!(flow.next(), "navigation works from the real step");
        assert_eq!(flow.step, 1);
    }
}
