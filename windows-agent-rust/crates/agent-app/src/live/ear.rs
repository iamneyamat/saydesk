//! Hears when somebody talks, here on the PC. Quiet is not sent to
//! Google: it costs the free limit and says nothing. Noise is not sent
//! either: Google makes words of it that nobody said. And the end of a
//! sentence is noticed sooner here than there.

use std::collections::VecDeque;
use std::time::Duration;

use super::audio::level;

const PER_SECOND: usize = 16_000;
/// Sound is judged in pieces of 16 ms.
const PIECE: usize = earshot::FRAME_SIZE;
const PIECE_MS: usize = PIECE * 1000 / PER_SECOND;

/// How sure the network must be at least once. Measured: noise, however
/// loud, stays below 0.935; speech passes 0.96, also when it is soft.
const CLEAR: f32 = 0.94;

/// Tells a human voice from a fan, a key click or music without words,
/// with a small neural network that runs on this PC.
pub struct Human {
    net: Box<earshot::Detector>,
    part: Vec<i16>,
    /// Was there a voice, in the pieces of the last half second?
    last: VecDeque<bool>,
    /// Pieces since a voice was clear.
    unclear: usize,
}

impl Human {
    pub fn new() -> Self {
        Self { net: earshot::Detector::default_boxed(), part: Vec::new(), last: VecDeque::new(), unclear: usize::MAX }
    }

    /// How sure it is that this piece is a voice, 0 to 1.
    fn sure(&mut self, piece: &[i16]) -> f32 {
        let sure = self.net.predict(piece).as_f32();
        self.unclear = if sure > CLEAR { 0 } else { self.unclear.saturating_add(1) };
        sure
    }

    /// Was it clearly a voice in the last so many thousandths of a second?
    fn clear_within(&self, ms: usize) -> bool {
        self.unclear < ms / PIECE_MS
    }

    /// Any amount of sound. Only what is louder than `softest` counts.
    pub fn hear(&mut self, pcm: &[i16], softest: f32) {
        self.part.extend_from_slice(pcm);
        while self.part.len() >= PIECE {
            let piece: Vec<i16> = self.part.drain(..PIECE).collect();
            let voice = self.sure(&piece) > 0.5 && level(&piece) > softest;
            self.last.push_back(voice);
            if self.last.len() > 500 / PIECE_MS {
                self.last.pop_front();
            }
        }
    }

    /// How much of the last half second was a voice.
    pub fn voice_ms(&self) -> usize {
        if !self.clear_within(500) {
            return 0;
        }
        self.last.iter().filter(|voice| **voice).count() * PIECE_MS
    }

    pub fn forget(&mut self) {
        self.last.clear();
        self.part.clear();
        self.unclear = usize::MAX;
    }
}

/// Never call anything softer than this a voice.
const SOFTEST: f32 = 0.002;
/// A voice is this much louder than the room.
const ABOVE_ROOM: f32 = 1.5;
/// Pieces in a row until it counts, so a key click does not.
const SURE: u32 = 5;
/// Sound from just before the voice was noticed. It takes up to 0.4 s
/// to be sure of it, and the first letters are soft.
const BEFORE: usize = PER_SECOND * 7 / 10;
/// After this much quiet nothing more is sent.
const LONG_QUIET: usize = PER_SECOND * 12 / 10;
/// What was loud but no clear voice is kept this long. Whoever held the
/// talk key meant it, so then it is sent after all.
const UNSURE: usize = PER_SECOND * 8;

pub struct Ear {
    human: Human,
    part: Vec<i16>,
    room: f32,
    loud: u32,
    quiet: usize,
    /// Nothing more is sent after this much quiet.
    patience: usize,
    /// How much was said since somebody began.
    spoken: usize,
    open: bool,
    before: Vec<i16>,
    unsure: bool,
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
        Self {
            human: Human::new(),
            part: Vec::new(),
            room: SOFTEST / ABOVE_ROOM,
            loud: 0,
            quiet: 0,
            patience: LONG_QUIET,
            spoken: 0,
            open: false,
            before: Vec::new(),
            unsure: false,
        }
    }

    /// Is somebody talking, or only just quiet?
    pub fn open(&self) -> bool {
        self.open
    }

    /// How much was said since somebody began, without the pauses.
    pub fn spoken(&self) -> Duration {
        Duration::from_millis((self.spoken * 1000 / PER_SECOND) as u64)
    }

    /// How long a pause may get before the sentence counts as over.
    pub fn wait_for(&mut self, pause: Duration) {
        self.patience = pause.as_millis() as usize * PER_SECOND / 1000;
    }

    /// How long it has been quiet since the last word.
    pub fn quiet_for(&self) -> Duration {
        Duration::from_millis((self.quiet * 1000 / PER_SECOND) as u64)
    }

    pub fn hear(&mut self, pcm: &[i16]) -> Heard {
        let mut heard = Heard::default();
        self.part.extend_from_slice(pcm);
        while self.part.len() >= PIECE {
            let piece: Vec<i16> = self.part.drain(..PIECE).collect();
            let now = level(&piece);
            let sure = self.human.sure(&piece);
            let loud = now > (self.room * ABOVE_ROOM).max(SOFTEST);
            // Once somebody talks, a soft end of a word still counts.
            // But a noise that began meanwhile does not go on for ever.
            let voice = loud && if self.open { sure > 0.35 && self.human.clear_within(3_000) } else { sure > 0.5 };
            // The room is learned quickly from quiet, slower from a noise
            // that stays, such as a fan, and hardly from a voice.
            self.room += (now - self.room) * if voice { 0.0005 } else if loud { 0.01 } else { 0.08 };
            self.loud = if voice { (self.loud + 1).min(SURE * 2) } else { self.loud.saturating_sub(1) };
            if self.open {
                heard.send.extend_from_slice(&piece);
                self.spoken += if voice { piece.len() } else { 0 };
                self.quiet = if voice && self.loud >= 2 { 0 } else { self.quiet + piece.len() };
                if self.quiet >= self.patience {
                    self.close();
                    heard.ended = true;
                }
            } else {
                self.before.extend_from_slice(&piece);
                self.unsure |= loud && sure > 0.2;
                let keep = if self.unsure { UNSURE } else { BEFORE };
                if self.before.len() > keep {
                    self.before.drain(..self.before.len() - keep);
                    // Nobody held a key for that long.
                    self.unsure &= keep == BEFORE;
                }
                if self.loud >= SURE && self.human.clear_within(500) {
                    let from = self.before.len().saturating_sub(BEFORE);
                    heard.send.extend(self.before.drain(..).skip(from));
                    (self.open, self.quiet, self.unsure, self.spoken) = (true, 0, false, 0);
                    (heard.began, heard.ended) = (true, false);
                }
            }
        }
        heard
    }

    /// The sentence is over; wait for the next voice.
    pub fn close(&mut self) {
        (self.open, self.quiet, self.loud, self.unsure) = (false, 0, 0, false);
        self.before.clear();
    }

    /// What was not clear enough, when the talk key comes up.
    pub fn rest(&mut self) -> Vec<i16> {
        self.unsure = false;
        let mut rest = std::mem::take(&mut self.before);
        rest.append(&mut self.part);
        rest
    }
}

/// Something like a voice for the tests: a throat that hums, a mouth
/// that says a, i, o by turns, four times a second. A plain tone or one
/// value does not pass for a voice.
#[cfg(test)]
pub fn voice_like(ms: usize) -> Vec<i16> {
    use std::f32::consts::{PI, TAU};
    const VOWELS: [[f32; 3]; 3] = [[700.0, 1200.0, 2500.0], [350.0, 2100.0, 2800.0], [450.0, 900.0, 2400.0]];
    let (mut mouth, mut beat) = ([[0.0f32; 2]; 3], 0.0f32);
    (0..PER_SECOND * ms / 1000)
        .map(|i| {
            let t = i as f32 / PER_SECOND as f32;
            let word = (t * 4.0).fract();
            beat = (beat + (125.0 + 25.0 * (t * 3.1).sin() - 10.0 * word) / PER_SECOND as f32).fract();
            let throat = if beat < 0.4 { (beat / 0.4 * PI).sin().powi(2) * (1.0 - beat) } else { -0.13 };
            let mut out = 0.0;
            for (k, at) in VOWELS[(t * 4.0) as usize % 3].iter().enumerate() {
                let r = (-PI * [80.0, 100.0, 140.0][k] / PER_SECOND as f32).exp();
                let [one, two] = mouth[k];
                let y = (1.0 - r) * throat + 2.0 * r * (TAU * at / PER_SECOND as f32).cos() * one - r * r * two;
                mouth[k] = [y, one];
                out += y * [1.0, 0.7, 0.5][k];
            }
            let loud = if word < 0.75 { (word / 0.75 * PI).sin().sqrt() } else { 0.02 };
            (out * loud * 9_000.0).clamp(-20_000.0, 20_000.0) as i16
        })
        .collect()
}

/// Sentences said by the voice of Windows, 16 kHz. An echo can only be
/// told from a voice with real speech.
#[cfg(test)]
pub fn spoken() -> Option<(Vec<i16>, Vec<i16>)> {
    static SPOKEN: std::sync::OnceLock<Option<(Vec<i16>, Vec<i16>)>> = std::sync::OnceLock::new();
    SPOKEN
        .get_or_init(|| {
            let file = std::env::temp_dir().join(format!("saydesk-test-voice-{}.wav", std::process::id()));
            let say = |text: &str| -> Option<Vec<i16>> {
                let script = format!(
                    "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
                     $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, 'Sixteen', 'Mono'); \
                     $s.SetOutputToWaveFile('{}', $f); $s.Speak('{text}'); $s.Dispose()",
                    file.display()
                );
                std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output().ok()?;
                let wav = std::fs::read(&file).ok()?;
                let _ = std::fs::remove_file(&file);
                let pcm: Vec<i16> = wav.get(44..)?.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                let first = pcm.iter().position(|s| s.abs() > 300)?;
                Some(pcm[first..].to_vec())
            };
            let reply = say("There are three people with that name, so please tell me which one you mean before I send it.")?;
            // The same throat, but larger: another person.
            let user = super::audio::resample(&say("No wait, open the downloads folder instead and play some music.")?, 13, 16);
            Some((reply, user))
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(ms: usize, loudness: i16) -> Vec<i16> {
        (0..PER_SECOND * ms / 1000).map(|i| if i % 2 == 0 { loudness } else { -loudness }).collect()
    }

    /// A fan, rain, a vacuum cleaner.
    fn noise(ms: usize, loudness: f32) -> Vec<i16> {
        let mut seed = 77u32;
        (0..PER_SECOND * ms / 1000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (((seed >> 16) as f32 / 32_768.0 - 1.0) * loudness) as i16
            })
            .collect()
    }

    #[test]
    fn only_the_voice_is_sent_with_a_little_before_it() {
        let mut ear = Ear::new();
        assert_eq!(ear.hear(&sound(3_000, 20)), Heard::default(), "a quiet room");
        let voice = ear.hear(&voice_like(600));
        assert!(voice.began && !voice.ended);
        assert!(voice.send.len() > PER_SECOND * 9 / 10, "the half second before is sent too");
        let after = ear.hear(&sound(2_000, 20));
        assert!(after.ended && !ear.open());
        assert!(after.send.len() < PER_SECOND * 14 / 10);
        assert_eq!(ear.hear(&sound(1_000, 20)).send.len(), 0);
    }

    /// The reason for the neural network: Google makes words of noise.
    #[test]
    fn no_noise_is_a_voice_however_loud() {
        for loudness in [300.0, 3_000.0, 20_000.0] {
            let mut ear = Ear::new();
            ear.hear(&sound(500, 20));
            assert!(!ear.hear(&noise(5_000, loudness)).began, "noise of {loudness}");
        }
        let mut ear = Ear::new();
        ear.hear(&sound(500, 20));
        assert!(!ear.hear(&sound(20, 9_000)).began, "a click");
        ear.hear(&sound(500, 20));
        ear.hear(&noise(8_000, 400.0));
        assert!(ear.hear(&voice_like(500)).began, "a voice over the fan");
    }

    /// With the key held the user decides what is meant for SayDesk.
    #[test]
    fn what_was_not_clear_goes_along_when_the_key_comes_up() {
        let mut ear = Ear::new();
        ear.hear(&sound(300, 20));
        let soft: Vec<i16> = voice_like(60);
        ear.hear(&soft);
        assert!(!ear.open());
        assert!(ear.rest().len() >= soft.len());
        assert!(ear.rest().is_empty());
    }

    #[test]
    fn a_short_stop_between_words_does_not_end_the_sentence() {
        let mut ear = Ear::new();
        ear.hear(&voice_like(1_200));
        let stop = ear.hear(&sound(700, 10));
        assert!(!stop.ended && ear.open());
        assert!((600..=780).contains(&ear.quiet_for().as_millis()), "{:?}", ear.quiet_for());
        assert!(!ear.hear(&voice_like(1_200)).began, "still the same sentence");
        assert!(ear.quiet_for() < Duration::from_millis(150));
        assert!((1_400..=2_500).contains(&ear.spoken().as_millis()), "{:?}", ear.spoken());
        ear.wait_for(Duration::from_millis(500));
        assert!(ear.hear(&sound(700, 10)).ended);
    }
}
