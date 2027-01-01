//! SayDesk must not listen to itself. Three things see to that:
//!
//! 1. [`Cleaner`] takes what this PC plays out of what the microphone
//!    hears (the echo canceller of WebRTC, as used in calls).
//! 2. While SayDesk talks, nothing from the microphone goes to Google,
//!    unless it is a human voice that goes on for a moment.
//! 3. And that voice must not be SayDesk's own, come back from the
//!    loudspeaker of the PC or the phone: [`OwnVoice`] compares them.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sonora::config::{EchoCanceller, TransparentModeType};
use sonora::{AudioProcessing, Config, StreamConfig};

use super::ear::Human;

const RATE: u32 = 16_000;
/// The canceller works in pieces of 10 ms.
const PIECE: usize = RATE as usize / 100;
/// The sound a device played comes to us in bursts. So much is kept in
/// hand, so that a late burst is no hole.
const IN_HAND: usize = PIECE * 3;
/// The microphone waits a little longer than that: an echo must never
/// be looked at before the sound that made it.
const MIC_WAITS: usize = PIECE * 5;
/// The canceller has to hear the room first. Until it has heard this
/// much, the microphone is passed on as it is: a half removed echo is
/// harder to recognise than a whole one.
const LEARNS: usize = RATE as usize * 5 / 2;
/// With headphones there is no echo, and then the canceller only hurts
/// the voice of the user. So many looks, one for each second of sound
/// from the speaker, without an echo mean headphones.
const NO_ECHO: u32 = 6;

/// Takes the sound of this PC out of the microphone.
pub struct Cleaner {
    canceller: AudioProcessing,
    played: VecDeque<i16>,
    flows: bool,
    heard: VecDeque<i16>,
    learned: usize,
    /// The newest of both, side by side, to look for an echo.
    both: VecDeque<(i16, i16)>,
    look: usize,
    without_echo: u32,
}

impl Cleaner {
    pub fn new() -> Self {
        // With headphones there is no echo; this mode notices it sooner.
        let echo = EchoCanceller { transparent_mode: TransparentModeType::Hmm, ..Default::default() };
        let config = Config { echo_canceller: Some(echo), ..Default::default() };
        let mono = StreamConfig::new(RATE, 1);
        Self {
            canceller: AudioProcessing::builder().config(config).capture_config(mono).render_config(mono).build(),
            played: VecDeque::new(),
            flows: false,
            heard: std::iter::repeat_n(0, MIC_WAITS).collect(),
            learned: 0,
            both: VecDeque::new(),
            look: 0,
            without_echo: NO_ECHO,
        }
    }

    /// What the speaker plays now, 16 kHz.
    pub fn played(&mut self, pcm: &[i16]) {
        self.played.extend(pcm);
        // The microphone stood still; begin again at the newest.
        if self.played.len() > RATE as usize / 2 {
            self.played.drain(..self.played.len() - IN_HAND);
        }
    }

    /// The microphone without it, 16 kHz, in whole pieces.
    pub fn clean(&mut self, pcm: &[i16]) -> Vec<i16> {
        self.heard.extend(pcm);
        let mut out = Vec::with_capacity(pcm.len() + PIECE);
        while self.heard.len() >= MIC_WAITS + PIECE {
            let mic: Vec<i16> = self.heard.drain(..PIECE).collect();
            self.flows = self.played.len() >= if self.flows { PIECE } else { IN_HAND };
            // A speaker that is quiet sends nothing at all.
            let speaker: Vec<i16> =
                if self.flows { self.played.drain(..PIECE).collect() } else { vec![0; PIECE] };
            if super::audio::level(&speaker) > 0.003 {
                self.learned += PIECE;
                self.look += PIECE;
            }
            self.both.extend(mic.iter().copied().zip(speaker.iter().copied()));
            let more = self.both.len().saturating_sub(RATE as usize * 3 / 2);
            self.both.drain(..more);
            if self.look >= RATE as usize {
                self.look = 0;
                let (mic, speaker): (Vec<i16>, Vec<i16>) = self.both.iter().copied().unzip();
                let echo = echo_of(&mic[mic.len().saturating_sub(COMPARE)..], &speaker) > MINE;
                self.without_echo = if echo { 0 } else { self.without_echo + 1 };
            }
            let mut clean = vec![0; PIECE];
            let _ = self.canceller.process_render_i16(&speaker, &mut clean);
            let _ = self.canceller.set_stream_delay_ms(0);
            if self.canceller.process_capture_i16(&mic, &mut clean).is_err() 
                || self.learned < LEARNS
                || self.without_echo >= NO_ECHO
            {
                clean = mic;
            }
            out.extend(clean);
        }
        out
    }
}

/// Fourier transform in place; the length is a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let turn: Vec<(f32, f32)> = (0..n / 2)
        .map(|i| (-std::f64::consts::TAU * i as f64 / n as f64).sin_cos())
        .map(|(s, c)| (c as f32, s as f32))
        .collect();
    let mut half = 1;
    while half < n {
        for start in (0..n).step_by(half * 2) {
            for k in 0..half {
                let (c, s) = turn[k * (n / 2 / half)];
                let (a, b) = (start + k, start + k + half);
                let (r, i) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - r, im[a] - i);
                (re[a], im[a]) = (re[a] + r, im[a] + i);
            }
        }
        half *= 2;
    }
}

/// Is `heard` somewhere in `said`? Both are laid over each other at
/// every distance (GCC-PHAT, the usual way to find an echo). The answer
/// is how far the best fit stands out: two different sounds stay around
/// 6, an echo is near 20, however soft or late it is.
fn echo_of(heard: &[i16], said: &[i16]) -> f32 {
    // Half as many samples are enough for a voice, and much less work.
    let n = (heard.len() / 2 + said.len() / 2).next_power_of_two();
    let wave = |pcm: &[i16]| {
        let mut re: Vec<f32> = pcm.chunks_exact(2).map(|s| (s[0] as f32 + s[1] as f32) / 2.0).collect();
        re.resize(n, 0.0);
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        (re, im)
    };
    let ((ar, ai), (br, bi)) = (wave(heard), wave(said));
    let (mut re, mut im) = (vec![0.0f32; n], vec![0.0f32; n]);
    // Only where a voice has its strength: 200 to 3400 Hz.
    let per_second = RATE as usize / 2;
    for k in n * 200 / per_second..n * 3_400 / per_second {
        let (r, i) = (ar[k] * br[k] + ai[k] * bi[k], ai[k] * br[k] - ar[k] * bi[k]);
        let strength = (r * r + i * i).sqrt();
        if strength > 1.0 {
            (re[k], im[k]) = (r / strength, i / strength);
        }
    }
    fft(&mut re, &mut im);
    let fit: Vec<f32> = re.iter().zip(&im).map(|(r, i)| r * r + i * i).collect();
    let usual = fit.iter().sum::<f32>() / n as f32;
    (fit.iter().copied().fold(0.0, f32::max) / usual.max(1e-9)).sqrt()
}

/// From here on it is SayDesk's own voice.
const MINE: f32 = 9.0;
/// So much of the sound is compared.
const COMPARE: usize = RATE as usize * 8 / 10;
/// So much voice, in the last half second, is somebody talking.
const SURE: usize = 300;
/// What is kept from before that, so no first word is lost.
const KEEP: usize = RATE as usize * 12 / 10;
/// Softer than this is a rest of the echo.
const SOFTEST: f32 = 0.005;

/// What SayDesk is saying, and who talks meanwhile.
pub struct OwnVoice {
    /// The reply, 16 kHz, from `from` on. It arrives faster than it is
    /// heard, so this goes ahead of now.
    said: VecDeque<i16>,
    from: Instant,
    /// How late it can come back: loudspeaker, and for a phone the way
    /// there and back.
    late: Duration,
    ear: Human,
    held: VecDeque<i16>,
    /// Sound to wait for before looking once more.
    again: usize,
    /// It sounded like somebody else the last time already.
    other: bool,
}

fn samples(time: Duration) -> usize {
    time.as_millis() as usize * PIECE / 10
}

impl OwnVoice {
    pub fn new(late: Duration) -> Self {
        Self {
            said: VecDeque::new(),
            from: Instant::now(),
            late,
            ear: Human::new(),
            held: VecDeque::new(),
            again: 0,
            other: false,
        }
    }

    fn at(&self, now: Instant) -> usize {
        samples(now.saturating_duration_since(self.from))
    }

    /// When the last of it will have been played.
    fn end(&self) -> Instant {
        self.from + Duration::from_micros(self.said.len() as u64 * 1_000_000 / RATE as u64)
    }

    /// The next part of the reply, 24 kHz. It is played after the last.
    pub fn says(&mut self, pcm: &[i16], now: Instant) {
        if !self.talks(now) {
            self.take();
            self.said.clear();
        }
        // Long over: nobody can hear that any more.
        let over = self.at(now).saturating_sub(samples(self.late) + COMPARE + RATE as usize).min(self.said.len());
        let over = over / PIECE * PIECE;
        self.said.drain(..over);
        self.from += Duration::from_millis((over / PIECE) as u64 * 10);
        if self.said.is_empty() {
            self.from = now;
        }
        let quiet = self.at(now).saturating_sub(self.said.len());
        self.said.extend(std::iter::repeat_n(0, quiet));
        self.said.extend(super::audio::resample(pcm, 24_000, RATE));
    }

    /// The reply was cut off now.
    pub fn stops(&mut self, now: Instant) {
        self.said.truncate(self.at(now));
    }

    /// Is some of it still to be heard, or just over?
    pub fn talks(&self, now: Instant) -> bool {
        !self.said.is_empty() && now < self.end() + self.late
    }

    /// The microphone while SayDesk talks. Gives the sound back once it
    /// is clear that a person talks over it.
    pub fn over(&mut self, pcm: &[i16], now: Instant) -> Option<Vec<i16>> {
        self.held.extend(pcm);
        let more = self.held.len().saturating_sub(KEEP);
        self.held.drain(..more);
        self.ear.hear(pcm, SOFTEST);
        self.again = self.again.saturating_sub(pcm.len());
        if self.again > 0 || self.ear.voice_ms() < SURE {
            return None;
        }
        self.again = RATE as usize / 10;
        let other = !self.is_mine(now);
        let before = std::mem::replace(&mut self.other, other);
        (before && other).then(|| self.take())
    }

    /// SayDesk is done. Somebody may have begun to talk just before.
    pub fn rest(&mut self, now: Instant) -> Vec<i16> {
        let someone = self.ear.voice_ms() >= 60 && !self.is_mine(now);
        let held = self.take();
        if someone { held } else { Vec::new() }
    }

    fn take(&mut self) -> Vec<i16> {
        self.ear.forget();
        (self.again, self.other) = (0, false);
        self.held.drain(..).collect()
    }

    /// Is the sound of the last moment what SayDesk said itself?
    fn is_mine(&self, now: Instant) -> bool {
        self.likeness(now) > MINE
    }

    fn likeness(&self, now: Instant) -> f32 {
        let held: Vec<i16> = self.held.iter().skip(self.held.len().saturating_sub(COMPARE)).copied().collect();
        // Half a second early: when the speaker began is a guess.
        let last = (self.at(now) + RATE as usize / 2).min(self.said.len());
        let first = self.at(now).saturating_sub(samples(self.late) + COMPARE + RATE as usize / 2).min(last);
        echo_of(&held, &self.said.range(first..last).copied().collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A microphone in a room: the speaker, its echoes, the user and noise.
    fn room(speaker: &[i16], echo: f32, user: &[i16], from: usize, loud: f32) -> Vec<i16> {
        let mut seed = 9u32;
        let mut random = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32_768.0 - 1.0
        };
        let echoes: Vec<(usize, f32)> = (0..120)
            .map(|i| (960 + i * 23, if i == 0 { 1.0 } else { 0.4 * random() * (-(i as f32) / 50.0).exp() }))
            .collect();
        (0..speaker.len())
            .map(|i| {
                let echo: f32 = echoes
                    .iter()
                    .filter_map(|(late, part)| Some(speaker[i.checked_sub(*late)?] as f32 * part * echo))
                    .sum();
                let user = i.checked_sub(from).and_then(|i| user.get(i)).map_or(0.0, |s| *s as f32 * loud);
                (echo + user + random() * 40.0).clamp(-32_768.0, 32_767.0) as i16
            })
            .collect()
    }

    /// When was somebody noticed, in seconds after the reply began, and
    /// how loud was the microphone in the end, before and after cleaning?
    fn listen(mic: &[i16], speaker: &[i16]) -> (Option<f32>, f32, f32) {
        let (mut cleaner, mut own) = (Cleaner::new(), OwnVoice::new(Duration::from_millis(450)));
        let start = Instant::now();
        own.says(&super::super::audio::resample(speaker, RATE, 24_000), start);
        let (mut noticed, mut all) = (None, Vec::new());
        for (i, (mic, speaker)) in mic.chunks(480).zip(speaker.chunks(480)).enumerate() {
            cleaner.played(speaker);
            let clean = cleaner.clean(mic);
            all.extend(&clean);
            let now = start + Duration::from_millis(i as u64 * 30);
            if own.over(&clean, now).is_some() && noticed.is_none() {
                noticed = Some(i as f32 * 0.03);
            }
        }
        let end = |pcm: &[i16]| super::super::audio::level(&pcm[pcm.len() * 2 / 3..]);
        (noticed, end(mic), end(&all))
    }

    #[test]
    fn the_sound_of_this_pc_is_taken_out_and_a_person_stays() {
        let (said, user) = super::super::ear::spoken().expect("Windows has no voice");
        let speaker = [said.clone(), said].concat();
        let second = RATE as usize;
        for echo in [1.2, 0.4, 0.08] {
            let (noticed, before, after) = listen(&room(&speaker, echo, &[], 0, 0.0), &speaker);
            assert_eq!(noticed, None, "echo {echo}: it took itself for a person");
            assert!(after < before / 5.0, "echo {echo}: {before} is still {after}");
        }
        for (echo, what) in [(0.4, "over the speaker"), (0.0, "with headphones")] {
            let (noticed, ..) = listen(&room(&speaker, echo, &user, 5 * second, 0.7), &speaker);
            assert!(noticed.is_some_and(|at| (5.2..7.0).contains(&at)), "{what}: {noticed:?}");
        }
    }

    /// The real speaker and microphone of this PC. Nothing is stored or
    /// sent; only how loud it was is shown.
    #[test]
    #[ignore = "plays a sentence aloud and opens the microphone"]
    fn this_pc_does_not_hear_itself() {
        use super::super::audio::{level, resample, AudioIo};
        let (said, _) = super::super::ear::spoken().expect("Windows has no voice");
        let (tx, rx) = std::sync::mpsc::sync_channel(512);
        let io = AudioIo::start(tx).unwrap();
        let mut own = OwnVoice::new(Duration::from_millis(450));
        let (mut loud, mut times) = (Vec::new(), 0);
        for _ in 0..2 {
            let reply = resample(&said, RATE, 24_000);
            for part in reply.chunks(2_400) {
                io.play(part);
            }
            io.whole_reply();
            own.says(&reply, Instant::now());
            let end = Instant::now() + Duration::from_millis(said.len() as u64 / 16 + 700);
            while Instant::now() < end {
                let Ok(sound) = rx.recv_timeout(Duration::from_millis(100)) else { continue };
                loud.push(level(&sound));
                times += own.over(&sound, Instant::now()).is_some() as u32;
            }
        }
        let many = loud.len() / 4;
        let mean = |part: &[f32]| part.iter().sum::<f32>() / part.len().max(1) as f32;
        println!("windows cleans: {}, hears the speaker: {}", io.windows_cleans(), io.hears_speaker());
        println!("microphone in each quarter: {:.4} {:.4} {:.4} {:.4}", mean(&loud[..many]), mean(&loud[many..2 * many]), mean(&loud[2 * many..3 * many]), mean(&loud[3 * many..]));
        println!("took itself for a person: {times} times");
    }

    /// How much of the PC the listening takes. It has to keep up with
    /// the microphone with a lot to spare, or a person is heard late.
    #[test]
    fn listening_is_quick() {
        let (reply, user) = super::super::ear::spoken().expect("Windows has no voice");
        let (mut cleaner, mut ear) = (Cleaner::new(), super::super::ear::Ear::new());
        let sound: Vec<i16> = reply.iter().chain(&user).copied().collect();
        let began = std::time::Instant::now();
        for part in sound.chunks_exact(640) {
            cleaner.played(part);
            let clean = cleaner.clean(part);
            ear.hear(&clean);
        }
        let share = began.elapsed().as_secs_f32() / (sound.len() as f32 / 16_000.0);
        println!("listening takes {:.1} % of the time", share * 100.0);
        assert!(share < 0.5, "{share}");
    }
}
