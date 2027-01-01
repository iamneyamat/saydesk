//! Microphone in / speaker out for live voice.
//!
//! Windows: cpal (WASAPI). Input is downmixed and resampled to 16 kHz
//! mono PCM16 for Gemini Live; output is 24 kHz mono PCM16 from the
//! model, resampled to the device rate.
//!
//! Other platforms: stubs that report clearly, so the crate compiles and
//! `cargo check` passes on the Linux VM. Phone audio does not need this
//! module: it arrives through `LiveSessionHandle::push_phone_audio`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

/// The user pressed Mute. One switch for every use of the microphone:
/// the sound becomes silence before any other part gets it.
static MUTED: AtomicBool = AtomicBool::new(false);

pub fn set_muted(on: bool) {
    MUTED.store(on, Ordering::SeqCst);
}

pub fn muted() -> bool {
    MUTED.load(Ordering::SeqCst)
}

fn unless_muted(mut sound: MicChunk) -> MicChunk {
    if muted() {
        sound.fill(0);
    }
    sound
}

/// One chunk of 16 kHz mono PCM16 ready to send to Gemini Live.
pub type MicChunk = Vec<i16>;

pub struct AudioIo {
    #[cfg(windows)]
    _input: Option<cpal::Stream>,
    /// The microphone Windows takes the echo out of, when it can.
    #[cfg(windows)]
    _clean_input: Option<agent_core::win_mic::Mic>,
    #[cfg(windows)]
    _output: Option<cpal::Stream>,
    #[cfg(windows)]
    play_tx: Option<Sender<Vec<i16>>>,
    #[cfg(windows)]
    waiting: std::sync::Arc<std::sync::Mutex<Playback>>,
    /// Listens to what this PC plays, to take it out of the microphone.
    #[cfg(windows)]
    _played: Option<cpal::Stream>,
}

/// The reply on its way to the speaker. It comes over the internet in
/// pieces that are sometimes late. Each hole would cut a word in two, so
/// it begins with a little in hand, and after a hole it waits again.
#[derive(Default)]
pub struct Playback {
    sound: std::collections::VecDeque<f32>,
    /// Samples for each second.
    rate: usize,
    plays: bool,
    /// No more comes for now: do not wait for it.
    whole: bool,
    /// How loud it is now. It goes up and down quickly, but never jumps:
    /// a jump is a click in the ear.
    fade: f32,
    last: f32,
}

impl Playback {
    /// So many thousandths of a second are in hand before it begins.
    const IN_HAND: usize = 220;
    /// The longest reply kept. Gemini sends faster than it is spoken, so
    /// a long answer waits here almost whole. With less room its middle
    /// was thrown away, and it sounded cut.
    const LONGEST: usize = 300;

    pub fn new(rate: usize) -> Self {
        Self { rate, ..Self::default() }
    }

    pub fn add(&mut self, sound: impl Iterator<Item = f32>) {
        self.whole = false;
        self.sound.extend(sound);
        self.sound.truncate(self.rate * Self::LONGEST);
    }

    pub fn whole(&mut self) {
        self.whole = true;
    }

    pub fn clear(&mut self) {
        self.sound.clear();
        self.plays = false;
    }

    pub fn is_empty(&self) -> bool {
        self.sound.is_empty()
    }

    pub fn next(&mut self) -> f32 {
        if !self.plays {
            self.plays = !self.sound.is_empty()
                && (self.whole || self.sound.len() >= self.rate * Self::IN_HAND / 1000);
        }
        let step = 1.0 / (self.rate as f32 * 0.005).max(1.0);
        if let Some(sample) = self.plays.then(|| self.sound.pop_front()).flatten() {
            self.fade = (self.fade + step).min(1.0);
            self.last = sample;
            return sample * self.fade;
        }
        self.plays = false;
        self.fade = (self.fade - step).max(0.0);
        self.last * self.fade
    }
}

/// Changes the number of samples a second, piece after piece, without a
/// seam between them.
pub struct Resampler {
    from: u32,
    to: u32,
    last: i16,
    /// Where the next sample is, counted from `last`.
    at: f64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self { from, to, last: 0, at: 1.0 }
    }

    pub fn more(&mut self, input: &[i16]) -> Vec<i16> {
        let step = self.from as f64 / self.to as f64;
        let mut out = Vec::with_capacity((input.len() as f64 / step) as usize + 1);
        while (self.at as usize) < input.len() || (self.at as usize == input.len() && self.at.fract() == 0.0) {
            let at = self.at as usize;
            let of = |i: usize| if i == 0 { self.last } else { input[i - 1] } as f64;
            let b = if at < input.len() { of(at + 1) } else { of(at) };
            out.push((of(at) + (b - of(at)) * self.at.fract()) as i16);
            self.at += step;
        }
        if let Some(last) = input.last() {
            self.at -= input.len() as f64;
            self.last = *last;
        }
        out
    }
}

impl AudioIo {
    /// Start mic capture (chunks go to `mic_tx`) and speaker playback.
    pub fn start(mic_tx: std::sync::mpsc::SyncSender<MicChunk>) -> Result<Self, String> {
        #[cfg(windows)]
        {
            windows_impl::start(mic_tx)
        }
        #[cfg(not(windows))]
        {
            let _ = mic_tx;
            Err(
                "Microphone and speaker work in the Windows app. \
                 On this test build, use phone audio or text."
                    .into(),
            )
        }
    }

    /// Only the microphone, for listening while nothing is said back.
    pub fn microphone(mic_tx: std::sync::mpsc::SyncSender<MicChunk>) -> Result<Self, String> {
        #[cfg(windows)]
        return windows_impl::microphone(mic_tx);
        #[cfg(not(windows))]
        Self::start(mic_tx)
    }

    /// Queue 24 kHz mono PCM16 from the model for playback.
    pub fn play(&self, _pcm24k: &[i16]) {
        #[cfg(windows)]
        if let Some(tx) = &self.play_tx {
            let _ = tx.send(_pcm24k.to_vec());
        }
    }

    #[cfg(test)]
    pub fn windows_cleans(&self) -> bool {
        self._clean_input.is_some()
    }

    #[cfg(test)]
    pub fn hears_speaker(&self) -> bool {
        self._played.is_some()
    }

    /// The reply is complete: play the rest without waiting for more.
    pub fn whole_reply(&self) {
        #[cfg(windows)]
        self.waiting.lock().unwrap().whole();
    }

    /// Is part of the reply still to be heard?
    pub fn is_playing(&self) -> bool {
        #[cfg(windows)]
        return self.play_tx.is_some() && !self.waiting.lock().unwrap().is_empty();
        #[cfg(not(windows))]
        false
    }

    /// Drop queued playback (user interrupted / Stop pressed).
    pub fn clear_playback(&self) {
        #[cfg(windows)]
        if let Some(tx) = &self.play_tx {
            // Empty chunk = clear marker handled in the output callback.
            let _ = tx.send(Vec::new());
        }
    }
}

/// Linear resample mono PCM16 between rates. Good enough for speech.
pub fn resample(input: &[i16], from_rate: u32, to_rate: u32) -> Vec<i16> {
    if from_rate == to_rate || input.is_empty() {
        return input.to_vec();
    }
    let out_len = (input.len() as u64 * to_rate as u64 / from_rate as u64) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * from_rate as f64 / to_rate as f64;
        let idx = pos.floor() as usize;
        let frac = pos - idx as f64;
        let a = input[idx.min(input.len() - 1)] as f64;
        let b = input[(idx + 1).min(input.len() - 1)] as f64;
        out.push((a + (b - a) * frac) as i16);
    }
    out
}

/// RMS level 0.0..=1.0 for the waveform indicator.
pub fn level(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let sum: f64 = pcm.iter().map(|s| (*s as f64 / 32768.0).powi(2)).sum();
    ((sum / pcm.len() as f64).sqrt() as f32).clamp(0.0, 1.0)
}

#[cfg(windows)]
mod windows_impl {
    use super::super::own_voice::Cleaner;
    use super::{unless_muted, AudioIo, MicChunk, Playback, Resampler};
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex};

    type Hears = Arc<dyn Fn(Vec<i16>) + Send + Sync>;

    pub fn microphone(mic_tx: std::sync::mpsc::SyncSender<MicChunk>) -> Result<AudioIo, String> {
        open(Arc::new(move |sound| {
            let _ = mic_tx.try_send(unless_muted(sound));
        }))
    }

    fn open(heard: Hears) -> Result<AudioIo, String> {
        let host = cpal::default_host();

        // Best is a microphone without the sound of this PC in it: then
        // music does not disturb and the user can talk over the reply.
        let clean = heard.clone();
        let clean_input = agent_core::win_mic::open_without_echo(move |sound| clean(sound));
        let input_stream = match clean_input {
            Some(_) => None,
            None => Some(plain_microphone(&host, heard)?),
        };
        Ok(AudioIo {
            _input: input_stream,
            _clean_input: clean_input,
            _output: None,
            play_tx: None,
            waiting: Arc::default(),
            _played: None,
        })
    }

    pub fn start(mic_tx: std::sync::mpsc::SyncSender<MicChunk>) -> Result<AudioIo, String> {
        // Windows may take the echo out, but seldom all of it, so what
        // the speaker plays is taken out here too.
        let cleaner = Arc::new(Mutex::new(Cleaner::new()));
        let of_mic = cleaner.clone();
        let mut io = open(Arc::new(move |sound| {
            let sound = of_mic.lock().unwrap().clean(&sound);
            if !sound.is_empty() {
                let _ = mic_tx.try_send(unless_muted(sound));
            }
        }))?;
        let host = cpal::default_host();
        // Everything this PC plays: the reply, but music and films too.
        io._played = whats_played(&host, cleaner.clone()).ok();
        let tell = io._played.is_none().then_some(cleaner);
        // A PC without a speaker can still listen; the answer is
        // on screen.
        if let Ok((stream, tx)) = speaker(&host, io.waiting.clone(), tell) {
            (io._output, io.play_tx) = (Some(stream), Some(tx));
        }
        Ok(io)
    }

    fn mono<T: Copy>(data: &[T], channels: usize, as_f32: fn(T) -> f32) -> Vec<i16> {
        data.chunks(channels.max(1))
            .map(|frame| {
                let sum: f32 = frame.iter().map(|s| as_f32(*s)).sum();
                ((sum / frame.len() as f32).clamp(-1.0, 1.0) * 32767.0) as i16
            })
            .collect()
    }

    fn of_i16(sample: i16) -> f32 {
        sample as f32 / 32768.0
    }

    /// Windows lets a program hear what goes to the speaker.
    fn whats_played(host: &cpal::Host, cleaner: Arc<Mutex<Cleaner>>) -> Result<cpal::Stream, String> {
        let device = host.default_output_device().ok_or("")?;
        let config = device.default_output_config().map_err(|_| "")?;
        let channels = config.channels() as usize;
        let mut rate = Resampler::new(config.sample_rate().0, 16_000);
        let mut tell = move |sound: Vec<i16>| cleaner.lock().unwrap().played(&rate.more(&sound));
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.config(),
                move |data: &[f32], _| tell(mono(data, channels, |s| s)),
                |_| {},
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.config(),
                move |data: &[i16], _| tell(mono(data, channels, of_i16)),
                |_| {},
                None,
            ),
            _ => return Err(String::new()),
        }
        .map_err(|_| String::new())?;
        stream.play().map_err(|_| String::new())?;
        Ok(stream)
    }

    fn plain_microphone(host: &cpal::Host, heard: Hears) -> Result<cpal::Stream, String> {
        // --- Microphone -> 16 kHz mono ---
        let in_device = host
            .default_input_device()
            .ok_or("No microphone was found on this PC.")?;
        let in_config = in_device
            .default_input_config()
            .map_err(|_| "Check the default input device and allow microphone access for desktop apps in Windows Settings.")?;
        let mut rate = Resampler::new(in_config.sample_rate().0, 16_000);
        let in_channels = in_config.channels() as usize;
        let err_fn = |_| {};
        let input_stream = match in_config.sample_format() {
            cpal::SampleFormat::F32 => in_device.build_input_stream(
                &in_config.config(),
                move |data: &[f32], _| heard(rate.more(&mono(data, in_channels, |s| s))),
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => in_device.build_input_stream(
                &in_config.config(),
                move |data: &[i16], _| heard(rate.more(&mono(data, in_channels, of_i16))),
                err_fn,
                None,
            ),
            _ => return Err("This microphone format is not supported yet.".into()),
        }
        .map_err(|_| "Check the default input device and allow microphone access for desktop apps in Windows Settings.")?;
        input_stream
            .play()
            .map_err(|_| "The microphone could not start. Check Windows microphone access and close other apps using the device.")?;
        Ok(input_stream)
    }

    fn speaker(
        host: &cpal::Host,
        queue: Arc<Mutex<Playback>>,
        tell: Option<Arc<Mutex<Cleaner>>>,
    ) -> Result<(cpal::Stream, Sender<Vec<i16>>), String> {
        let err_fn = |_| {};
        // --- Speaker <- 24 kHz mono ---
        let (play_tx, play_rx) = channel::<Vec<i16>>();
        let out_device = host
            .default_output_device()
            .ok_or("No speaker was found on this PC.")?;
        let out_config = out_device
            .default_output_config()
            .map_err(|_| "The speaker could not be opened.")?;
        let out_rate = out_config.sample_rate().0;
        let out_channels = out_config.channels() as usize;
        *queue.lock().unwrap() = Playback::new(out_rate as usize);
        // Feeder thread: 24 kHz chunks -> device-rate float queue.
        {
            let queue = queue.clone();
            std::thread::spawn(move || {
                let mut rate = Resampler::new(24_000, out_rate);
                while let Ok(chunk) = play_rx.recv() {
                    let mut q = queue.lock().unwrap();
                    if chunk.is_empty() {
                        q.clear();
                        continue;
                    }
                    q.add(rate.more(&chunk).into_iter().map(of_i16));
                }
            });
        }
        // Fills one block and tells the cleaner what it was, if nobody
        // else does.
        let mut to_mic = Resampler::new(out_rate, 16_000);
        let mut block = move |many: usize| -> Vec<f32> {
            let sound: Vec<f32> = {
                let mut q = queue.lock().unwrap();
                (0..many).map(|_| q.next()).collect()
            };
            if let Some(cleaner) = &tell {
                let sound: Vec<i16> = sound.iter().map(|s| (s * 32767.0) as i16).collect();
                cleaner.lock().unwrap().played(&to_mic.more(&sound));
            }
            sound
        };
        let out_channels = out_channels.max(1);
        let output_stream = match out_config.sample_format() {
            cpal::SampleFormat::F32 => out_device.build_output_stream(
                &out_config.config(),
                move |data: &mut [f32], _| {
                    let sound = block(data.len() / out_channels);
                    for (frame, s) in data.chunks_mut(out_channels).zip(sound) {
                        frame.fill(s);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => out_device.build_output_stream(
                &out_config.config(),
                move |data: &mut [i16], _| {
                    let sound = block(data.len() / out_channels);
                    for (frame, s) in data.chunks_mut(out_channels).zip(sound) {
                        frame.fill((s * 32767.0) as i16);
                    }
                },
                err_fn,
                None,
            ),
            _ => return Err("This speaker format is not supported yet.".into()),
        }
        .map_err(|_| "The speaker could not be opened.")?;
        output_stream
            .play()
            .map_err(|_| "The speaker could not start.")?;

        Ok((output_stream, play_tx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(reply: &mut Playback, ms: usize) -> Vec<f32> {
        (0..reply.rate * ms / 1000).map(|_| reply.next()).collect()
    }

    fn holes(heard: &[f32]) -> usize {
        let first = heard.iter().position(|s| *s > 0.4).unwrap_or(heard.len());
        let last = heard.iter().rposition(|s| *s > 0.4).unwrap_or(0);
        heard[first..last.max(first)].windows(2).filter(|w| w[0] > 0.25 && w[1] <= 0.25).count()
    }

    /// Pieces of 40 ms that are up to 150 ms late, as on a bad line.
    #[test]
    fn late_pieces_make_no_holes() {
        let mut reply = Playback::new(1_000);
        let mut heard = Vec::new();
        for late in [0, 80, 150, 0, 120, 0, 90, 150, 0, 0].repeat(4) {
            heard.extend(play(&mut reply, late));
            // What was held up comes together with the next.
            reply.add(std::iter::repeat_n(0.5, 40 + late));
            heard.extend(play(&mut reply, 40));
        }
        reply.whole();
        heard.extend(play(&mut reply, 2_000));
        assert_eq!(holes(&heard), 0);
        assert!(reply.is_empty());
    }

    /// Gemini sends a minute of speech in a few seconds.
    #[test]
    fn nothing_of_a_long_answer_is_thrown_away() {
        let mut reply = Playback::new(1_000);
        reply.add((0..60_000).map(|i| i as f32));
        reply.whole();
        let heard = play(&mut reply, 60_000);
        assert_eq!(heard[30_000], 30_000.0);
        assert_eq!(heard[59_999], 59_999.0);
    }

    #[test]
    fn a_short_answer_is_not_kept_waiting() {
        let mut reply = Playback::new(1_000);
        reply.add(std::iter::repeat_n(0.5, 100));
        assert!(play(&mut reply, 50).iter().all(|s| *s == 0.0), "more may come");
        reply.whole();
        assert!(play(&mut reply, 100)[50] == 0.5);
        reply.add(std::iter::repeat_n(0.5, 300));
        assert!(play(&mut reply, 50)[40] == 0.5);
        reply.clear();
        let after = play(&mut reply, 50);
        assert!(after[0] > 0.0 && after[20] == 0.0, "it fades out instead of a click");
    }

    #[test]
    fn pieces_join_without_a_seam() {
        for (from, to) in [(24_000, 48_000), (24_000, 44_100), (48_000, 16_000), (44_100, 16_000), (16_000, 16_000)] {
            let line: Vec<i16> = (0..9_600).map(|i| i as i16).collect();
            let mut rate = Resampler::new(from, to);
            let out: Vec<i16> = line.chunks(441).flat_map(|part| rate.more(part)).collect();
            let wanted = line.len() * to as usize / from as usize;
            assert!(out.len().abs_diff(wanted) <= 2, "{from} to {to}: {} of {wanted}", out.len());
            let step = from as f32 / to as f32;
            assert!(out.windows(2).all(|w| ((w[1] - w[0]) as f32 - step).abs() <= 1.0), "{from} to {to}");
        }
    }
}
