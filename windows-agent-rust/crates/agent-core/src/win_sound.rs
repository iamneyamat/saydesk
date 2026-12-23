//! The PC's volume, straight from Windows (Core Audio).

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

/// The speakers in use right now; `None` when the PC has none.
fn speakers() -> Option<IAudioEndpointVolume> {
    // SAFETY: plain COM calls. Initialising twice on one thread, or
    // finding it already set up another way, is harmless here.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let list: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = list.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        device.Activate(CLSCTX_ALL, None).ok()
    }
}

/// Loudness in percent, and whether the sound is off.
pub fn get() -> Option<(i64, bool)> {
    let speakers = speakers()?;
    // SAFETY: the interface is alive for both calls.
    unsafe {
        let level = speakers.GetMasterVolumeLevelScalar().ok()?;
        let muted = speakers.GetMute().ok()?.as_bool();
        Some(((level * 100.0).round() as i64, muted))
    }
}

/// Set loudness and sound on / off; gives back what Windows then says.
pub fn set(percent: i64, muted: bool) -> Option<(i64, bool)> {
    let speakers = speakers()?;
    let level = percent.clamp(0, 100) as f32 / 100.0;
    // SAFETY: a null event context is allowed.
    unsafe {
        speakers.SetMasterVolumeLevelScalar(level, std::ptr::null()).ok()?;
        speakers.SetMute(muted, std::ptr::null()).ok()?;
    }
    get()
}
