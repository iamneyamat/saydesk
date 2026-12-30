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
    clean_input: Option<agent_core::win_mic::Mic>,
    #[cfg(windows)]
    _output: Option<cpal::Stream>,
    #[cfg(windows)]
    play_tx: Option<Sender<Vec<i16>>>,
    #[cfg(windows)]
    waiting: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<f32>>>,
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

    /// Can the microphone stay open while the speaker talks?
    pub fn echo_free(&self) -> bool {
        #[cfg(windows)]
        return self.clean_input.is_some();
        #[cfg(not(windows))]
        false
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
    use super::{resample, unless_muted, AudioIo, MicChunk};
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::collections::VecDeque;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex};

    pub fn microphone(mic_tx: std::sync::mpsc::SyncSender<MicChunk>) -> Result<AudioIo, String> {
        let host = cpal::default_host();

        // Best is a microphone without the sound of this PC in it: then
        // music does not disturb and the user can talk over the reply.
        let clean_tx = mic_tx.clone();
        let clean_input = agent_core::win_mic::open_without_echo(move |sound| {
            let _ = clean_tx.try_send(unless_muted(sound));
        });
        let input_stream = match clean_input {
            Some(_) => None,
            None => Some(plain_microphone(&host, mic_tx)?),
        };
        Ok(AudioIo {
            _input: input_stream,
            clean_input,
            _output: None,
            play_tx: None,
            waiting: Arc::default(),
        })
    }

    pub fn start(mic_tx: std::sync::mpsc::SyncSender<MicChunk>) -> Result<AudioIo, String> {
        let mut io = microphone(mic_tx)?;
        // A PC without a speaker can still listen; the answer is
        // on screen.
        if let Ok((stream, tx)) = speaker(&cpal::default_host(), io.waiting.clone()) {
            (io._output, io.play_tx) = (Some(stream), Some(tx));
        }
        Ok(io)
    }

    fn plain_microphone(
        host: &cpal::Host,
        mic_tx: std::sync::mpsc::SyncSender<MicChunk>,
    ) -> Result<cpal::Stream, String> {
        // --- Microphone -> 16 kHz mono ---
        let in_device = host
            .default_input_device()
            .ok_or("No microphone was found on this PC.")?;
        let in_config = in_device
            .default_input_config()
            .map_err(|_| "Check the default input device and allow microphone access for desktop apps in Windows Settings.")?;
        let in_rate = in_config.sample_rate().0;
        let in_channels = in_config.channels() as usize;
        let err_fn = |_| {};
        let input_stream = match in_config.sample_format() {
            cpal::SampleFormat::F32 => in_device.build_input_stream(
                &in_config.config(),
                move |data: &[f32], _| {
                    let mono: Vec<i16> = data
                        .chunks(in_channels.max(1))
                        .map(|frame| {
                            let avg: f32 = frame.iter().sum::<f32>() / frame.len() as f32;
                            (avg.clamp(-1.0, 1.0) * 32767.0) as i16
                        })
                        .collect();
                    let _ = mic_tx.try_send(unless_muted(resample(&mono, in_rate, 16_000)));
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => in_device.build_input_stream(
                &in_config.config(),
                move |data: &[i16], _| {
                    let mono: Vec<i16> = data
                        .chunks(in_channels.max(1))
                        .map(|frame| {
                            (frame.iter().map(|s| *s as i32).sum::<i32>()
                                / frame.len() as i32) as i16
                        })
                        .collect();
                    let _ = mic_tx.try_send(unless_muted(resample(&mono, in_rate, 16_000)));
                },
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
        queue: Arc<Mutex<VecDeque<f32>>>,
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
        // Feeder thread: 24 kHz chunks -> device-rate float queue.
        {
            let queue = queue.clone();
            std::thread::spawn(move || {
                while let Ok(chunk) = play_rx.recv() {
                    let mut q = queue.lock().unwrap();
                    if chunk.is_empty() {
                        q.clear();
                        continue;
                    }
                    for s in resample(&chunk, 24_000, out_rate) {
                        q.push_back(s as f32 / 32768.0);
                    }
                    // A stalled output device must not retain an entire session.
                    let excess = q.len().saturating_sub(out_rate as usize * 12);
                    q.drain(..excess);
                }
            });
        }
        let output_stream = match out_config.sample_format() {
            cpal::SampleFormat::F32 => out_device.build_output_stream(
                &out_config.config(),
                move |data: &mut [f32], _| {
                    let mut q = queue.lock().unwrap();
                    for frame in data.chunks_mut(out_channels.max(1)) {
                        let s = q.pop_front().unwrap_or(0.0);
                        for ch in frame.iter_mut() {
                            *ch = s;
                        }
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => out_device.build_output_stream(
                &out_config.config(),
                move |data: &mut [i16], _| {
                    let mut q = queue.lock().unwrap();
                    for frame in data.chunks_mut(out_channels.max(1)) {
                        let s = (q.pop_front().unwrap_or(0.0) * 32767.0) as i16;
                        for ch in frame.iter_mut() {
                            *ch = s;
                        }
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
