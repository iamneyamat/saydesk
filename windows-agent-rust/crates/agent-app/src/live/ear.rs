//! Hears when somebody talks, here on the PC. Quiet is not sent to
//! Google: it costs the free limit and says nothing. And the end of a
//! sentence is noticed sooner here than there.

use std::time::Duration;

use super::audio::level;

const PER_SECOND: usize = 16_000;
/// Sound is judged in pieces of 10 ms.
const PIECE: usize = PER_SECOND / 100;
/// Never call anything softer than this a voice.
const SOFTEST: f32 = 0.002;
/// A voice is this much louder than the room.
const ABOVE_ROOM: f32 = 2.0;
/// Pieces in a row until it counts, so a key click does not.
const SURE: u32 = 4;
/// Sound from just before the voice was noticed: soft first letters.
const BEFORE: usize = PER_SECOND / 2;
/// After this much quiet nothing more is sent.
const LONG_QUIET: usize = PER_SECOND * 12 / 10;

pub struct Ear {
    room: f32,
    loud: u32,
    quiet: usize,
    open: bool,
    before: Vec<i16>,
}

/// What came of one chunk of sound.
#[derive(Debug, Default, PartialEq)]
pub struct Heard {
    /// This part goes to Google.
    pub send: Vec<i16>,
    /// Somebody just began to talk.
    pub began: bool,
    /// It has been quiet for a while; nothing more is sent.
    pub ended: bool,
}

impl Ear {
    pub fn new() -> Self {
        Self { room: SOFTEST / ABOVE_ROOM, loud: 0, quiet: 0, open: false, before: Vec::new() }
    }

    /// Is somebody talking, or only just quiet?
    pub fn open(&self) -> bool {
        self.open
    }

    /// How long it has been quiet since the last word.
    pub fn quiet_for(&self) -> Duration {
        Duration::from_millis((self.quiet * 1000 / PER_SECOND) as u64)
    }

    pub fn hear(&mut self, pcm: &[i16]) -> Heard {
        let mut heard = Heard::default();
        for piece in pcm.chunks(PIECE) {
            let now = level(piece);
            let voice = now > (self.room * ABOVE_ROOM).max(SOFTEST);
            // The room is learned quickly from quiet, and very slowly
            // from a noise that stays, such as a fan.
            self.room += (now - self.room) * if voice { 0.0005 } else { 0.05 };
            self.loud = if voice { (self.loud + 1).min(SURE * 2) } else { self.loud.saturating_sub(1) };
            if self.open {
                heard.send.extend_from_slice(piece);
                self.quiet = if voice && self.loud >= 2 { 0 } else { self.quiet + piece.len() };
                if self.quiet >= LONG_QUIET {
                    self.close();
                    heard.ended = true;
                }
            } else {
                self.before.extend_from_slice(piece);
                if self.before.len() > BEFORE {
                    self.before.drain(..self.before.len() - BEFORE);
                }
                if self.loud >= SURE {
                    (self.open, self.quiet) = (true, 0);
                    heard.send.append(&mut self.before);
                    heard.began = true;
                }
            }
        }
        heard
    }

    /// The sentence is over; wait for the next voice.
    pub fn close(&mut self) {
        (self.open, self.quiet, self.loud) = (false, 0, 0);
        self.before.clear();
    }

    /// What was too soft to be sure about, when the talk key comes up.
    pub fn rest(&mut self) -> Vec<i16> {
        std::mem::take(&mut self.before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(ms: usize, loudness: i16) -> Vec<i16> {
        (0..PER_SECOND * ms / 1000).map(|i| if i % 2 == 0 { loudness } else { -loudness }).collect()
    }

    #[test]
    fn only_the_voice_is_sent_with_a_little_before_it() {
        let mut ear = Ear::new();
        assert_eq!(ear.hear(&sound(3_000, 20)), Heard::default(), "a quiet room");
        let voice = ear.hear(&sound(600, 2_000));
        assert!(voice.began && !voice.ended);
        assert!(voice.send.len() > PER_SECOND * 9 / 10, "the half second before is sent too");
        let after = ear.hear(&sound(2_000, 20));
        assert!(after.ended && !ear.open());
        assert!(after.send.len() < PER_SECOND * 13 / 10);
        assert_eq!(ear.hear(&sound(1_000, 20)).send.len(), 0);
    }

    #[test]
    fn a_click_is_no_voice_and_a_fan_becomes_the_room() {
        let mut ear = Ear::new();
        ear.hear(&sound(500, 20));
        assert!(!ear.hear(&sound(20, 9_000)).began);
        ear.hear(&sound(500, 20));
        // A fan starts: taken for a voice at first, then for the room.
        ear.hear(&sound(90_000, 200));
        assert!(!ear.open());
        assert!(ear.hear(&sound(300, 3_000)).began, "a voice over the fan");
    }

    #[test]
    fn a_short_stop_between_words_does_not_end_the_sentence() {
        let mut ear = Ear::new();
        ear.hear(&sound(500, 1_500));
        let stop = ear.hear(&sound(700, 10));
        assert!(!stop.ended && ear.open());
        assert!((690..=700).contains(&ear.quiet_for().as_millis()));
        assert!(!ear.hear(&sound(200, 1_500)).began, "still the same sentence");
        assert_eq!(ear.quiet_for(), Duration::ZERO);
    }
}
