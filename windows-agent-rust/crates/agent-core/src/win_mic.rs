//! The microphone with the PC's own sound taken out of it.
//!
//! Windows can remove what the speakers play from what the microphone
//! hears (echo cancellation). It does so only for a recording that says
//! it is for speech or a call, and only when the sound driver or
//! Windows itself has the part for it. So this asks for it and then
//! looks whether it is really on: only then can SayDesk keep listening
//! while it talks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::Arc;
use std::time::Duration;

use windows::core::GUID;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, AudioCategory_Communications, AudioCategory_Speech, AudioClientProperties,
    IAudioCaptureClient, IAudioClient2, IAudioEffectsManager, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIO_EFFECT_STATE_ON, AUDIO_STREAM_CATEGORY, WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// AUDIO_EFFECT_TYPE_ACOUSTIC_ECHO_CANCELLATION
const ECHO_CANCELLATION: GUID = GUID::from_u128(0x6f64adbe_8211_11e2_8c70_2c27d7f001fa);
const RATE: u32 = 16_000;
/// Sound Windows keeps for us, in units of 100 ns: a fifth of a second.
const BUFFER: i64 = 2_000_000;

/// An open microphone. Dropping it closes it.
pub struct Mic {
    stop: Arc<AtomicBool>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Open the default microphone, 16 kHz mono, but only when Windows
/// takes the echo out. `None` = it does not; use the usual way then.
pub fn open_without_echo(heard: impl Fn(Vec<i16>) + Send + 'static) -> Option<Mic> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tell, opened) = sync_channel(1);
    let stopped = stop.clone();
    std::thread::spawn(move || {
        // SAFETY: all calls are made and all interfaces are dropped on
        // this one thread; a device that goes away gives errors.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Some(client) = [AudioCategory_Speech, AudioCategory_Communications]
                .into_iter()
                .find_map(|category| client(category).filter(|c| cancels_echo(c)))
            else {
                let _ = tell.send(false);
                return;
            };
            let Ok(capture) = client.GetService::<IAudioCaptureClient>() else {
                let _ = tell.send(false);
                return;
            };
            let started = client.Start().is_ok();
            let _ = tell.send(started);
            while started && !stopped.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
                match read(&capture) {
                    Some(sound) if sound.is_empty() => {}
                    Some(sound) => heard(sound),
                    None => break,
                }
            }
            let _ = client.Stop();
        }
    });
    opened.recv_timeout(Duration::from_secs(3)).ok().filter(|ok| *ok)?;
    Some(Mic { stop })
}

/// # Safety
/// COM must be set up on this thread.
unsafe fn client(category: AUDIO_STREAM_CATEGORY) -> Option<IAudioClient2> {
    unsafe {
        let list: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = list.GetDefaultAudioEndpoint(eCapture, eConsole).ok()?;
        let client: IAudioClient2 = device.Activate(CLSCTX_ALL, None).ok()?;
        client
            .SetClientProperties(&AudioClientProperties {
                cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
                eCategory: category,
                ..Default::default()
            })
            .ok()?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER,
                0,
                &format,
                None,
            )
            .ok()?;
        Some(client)
    }
}

/// # Safety
/// `client` must be initialised.
unsafe fn cancels_echo(client: &IAudioClient2) -> bool {
    unsafe {
        let Ok(effects) = client.GetService::<IAudioEffectsManager>() else {
            return false;
        };
        let (mut list, mut many) = (std::ptr::null_mut(), 0u32);
        if effects.GetAudioEffects(&mut list, &mut many).is_err() || list.is_null() {
            return false;
        }
        let on = std::slice::from_raw_parts(list, many as usize)
            .iter()
            .any(|effect| effect.id == ECHO_CANCELLATION && effect.state == AUDIO_EFFECT_STATE_ON);
        CoTaskMemFree(Some(list as *const _));
        on
    }
}

/// Everything that waits. `None` = the device is gone.
///
/// # Safety
/// `capture` must belong to a running client of this thread.
unsafe fn read(capture: &IAudioCaptureClient) -> Option<Vec<i16>> {
    let mut sound = Vec::new();
    unsafe {
        while capture.GetNextPacketSize().ok()? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
            capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None).ok()?;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                sound.resize(sound.len() + frames as usize, 0);
            } else {
                sound.extend_from_slice(std::slice::from_raw_parts(data as *const i16, frames as usize));
            }
            capture.ReleaseBuffer(frames).ok()?;
        }
    }
    Some(sound)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records nothing: it only asks Windows what it would do.
    #[test]
    #[ignore = "asks the real sound card of this PC"]
    fn what_this_pc_does_about_echo() {
        // SAFETY: as in `open_without_echo`; the stream is never started.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            for (name, category) in
                [("speech", AudioCategory_Speech), ("call", AudioCategory_Communications)]
            {
                match client(category) {
                    Some(c) => println!("{name}: echo cancellation {}", cancels_echo(&c)),
                    None => println!("{name}: no microphone"),
                }
            }
        }
    }
}
