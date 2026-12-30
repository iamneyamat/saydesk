//! The picture of each display, kept up to date by the graphics card
//! (desktop duplication). The old way of copying the screen takes up to
//! half a second on some PCs; this takes a few milliseconds, and nothing
//! at all while the screen stands still.
//!
//! Windows allows one duplication of a display per program, so
//! everything that looks at the screen shares the one here. It closes
//! itself when nobody has looked for a while.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};

type Part = (i64, i64, i64, i64);

/// Close after this long without a look.
const IDLE: Duration = Duration::from_secs(8);
/// After a failure the old way is used this long before a new try.
const RETRY: Duration = Duration::from_secs(5);

struct Display {
    rect: Part,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging: ID3D11Texture2D,
    /// Blue, green, red, unused; no gaps between lines.
    pixels: Vec<u8>,
    /// The first picture has come.
    filled: bool,
}

#[derive(Default)]
struct Keeper {
    displays: Vec<Display>,
    /// Counts up whenever any display shows something new.
    version: u64,
    last_look: Option<Instant>,
    failed_at: Option<Instant>,
}

// SAFETY: the interfaces are free-threaded (the device is made without
// the single-thread flag) and only used while the mutex is held.
unsafe impl Send for Keeper {}

static KEEPER: Mutex<Option<Keeper>> = Mutex::new(None);

impl Display {
    unsafe fn open(adapter: &IDXGIAdapter1, output: &IDXGIOutput1) -> windows::core::Result<Self> {
        unsafe {
            let about = output.GetDesc()?;
            let turned = about.Rotation != DXGI_MODE_ROTATION_IDENTITY
                && about.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED;
            if turned {
                // The picture would come lying on its side.
                return Err(windows::Win32::Foundation::E_NOTIMPL.into());
            }
            let (mut device, mut context) = (None::<ID3D11Device>, None);
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let nothing = || windows::core::Error::from(windows::Win32::Foundation::E_POINTER);
            let device = device.ok_or_else(nothing)?;
            let duplication = output.DuplicateOutput(&device)?;
            let r = about.DesktopCoordinates;
            let (width, height) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
            // A program that Windows scales is told smaller numbers than
            // the picture has; copying it then gives only black.
            let real = duplication.GetDesc().ModeDesc;
            if (real.Width, real.Height) != (width, height) {
                return Err(windows::Win32::Foundation::E_NOTIMPL.into());
            }
            let kind = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging = None;
            device.CreateTexture2D(&kind, None, Some(&mut staging))?;
            Ok(Self {
                rect: (r.left as i64, r.top as i64, width as i64, height as i64),
                context: context.ok_or_else(nothing)?,
                duplication,
                staging: staging.ok_or_else(nothing)?,
                pixels: vec![0; width as usize * height as usize * 4],
                filled: false,
            })
        }
    }

    /// Fetch what changed since the last look. True = something did.
    unsafe fn refresh(&mut self) -> windows::core::Result<bool> {
        unsafe {
            let began = Instant::now();
            loop {
                let (mut info, mut resource) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
                // The very first picture is worth waiting for.
                let wait = if self.filled { 0 } else { 100 };
                match self.duplication.AcquireNextFrame(wait, &mut info, &mut resource) {
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                        if self.filled {
                            return Ok(false);
                        }
                        if began.elapsed() > Duration::from_millis(600) {
                            return Err(e);
                        }
                        continue;
                    }
                    Err(e) => return Err(e),
                    Ok(()) => {}
                }
                // Without a present time only the mouse has moved.
                let new = info.LastPresentTime != 0;
                let copied = match (new, resource) {
                    (true, Some(resource)) => resource
                        .cast::<ID3D11Texture2D>()
                        .map(|picture| self.context.CopyResource(&self.staging, &picture)),
                    _ => Ok(()),
                };
                self.duplication.ReleaseFrame()?;
                copied?;
                if !new {
                    if !self.filled && began.elapsed() > Duration::from_millis(600) {
                        return Err(DXGI_ERROR_WAIT_TIMEOUT.into());
                    }
                    if self.filled {
                        return Ok(false);
                    }
                    continue;
                }
                self.read()?;
                self.filled = true;
                // On a busy screen there is always one more; this one
                // is new enough.
                return Ok(true);
            }
        }
    }

    unsafe fn read(&mut self) -> windows::core::Result<()> {
        unsafe {
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let line = self.rect.2 as usize * 4;
            for (row, to) in self.pixels.chunks_exact_mut(line).enumerate() {
                let from = (map.pData as *const u8).add(row * map.RowPitch as usize);
                to.copy_from_slice(std::slice::from_raw_parts(from, line));
            }
            self.context.Unmap(&self.staging, 0);
            Ok(())
        }
    }
}

impl Keeper {
    fn open(&mut self) -> bool {
        if self.failed_at.is_some_and(|at| at.elapsed() < RETRY) {
            return false;
        }
        self.displays.clear();
        // SAFETY: plain calls; every interface is owned.
        let opened = unsafe {
            (|| -> windows::core::Result<Vec<Display>> {
                let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
                let mut displays = Vec::new();
                for a in 0.. {
                    let Ok(adapter) = factory.EnumAdapters1(a) else { break };
                    for o in 0.. {
                        let Ok(output) = adapter.EnumOutputs(o) else { break };
                        if output.GetDesc()?.AttachedToDesktop.as_bool() {
                            displays.push(Display::open(&adapter, &output.cast()?)?);
                        }
                    }
                }
                Ok(displays)
            })()
        };
        match opened {
            Ok(displays) if !displays.is_empty() => {
                self.displays = displays;
                self.failed_at = None;
                true
            }
            _ => {
                self.failed_at = Some(Instant::now());
                false
            }
        }
    }

    fn refresh(&mut self) -> bool {
        // A changed resolution or a security prompt ends a duplication;
        // one new try, and never an old picture.
        for attempt in 0..2 {
            if self.displays.is_empty() && !self.open() {
                return false;
            }
            let mut fine = true;
            for display in &mut self.displays {
                // SAFETY: only this thread has the keeper now.
                match unsafe { display.refresh() } {
                    Ok(true) => self.version += 1,
                    Ok(false) => {}
                    Err(_) => fine = false,
                }
            }
            if fine {
                return true;
            }
            self.displays.clear();
            if attempt == 1 {
                self.failed_at = Some(Instant::now());
            }
        }
        false
    }

    fn covers(&self, part: Part) -> bool {
        // Displays never overlap, so equal areas mean fully covered.
        let shared: i64 = self.displays.iter().map(|d| overlap(d.rect, part)).map(|(_, _, w, h)| w * h).sum();
        shared == part.2 * part.3
    }
}

fn overlap(a: Part, b: Part) -> Part {
    let (left, top) = (a.0.max(b.0), a.1.max(b.1));
    let (right, bottom) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
    (left, top, (right - left).max(0), (bottom - top).max(0))
}

/// Read one part of the desktop: `read(bytes, version)` gets BGRX lines
/// without gaps. A version that is the same as last time means the same
/// picture. `None` = not possible now; copy the screen the old way.
/// Parts of the desktop where no display is come out black.
pub fn look<T>(part: Part, read: impl FnOnce(&[u8], u64) -> T) -> Option<T> {
    let mut slot = KEEPER.lock().unwrap_or_else(|e| e.into_inner());
    let first = slot.is_none();
    let keeper = slot.get_or_insert_with(Keeper::default);
    if first {
        std::thread::spawn(close_when_idle);
    }
    keeper.last_look = Some(Instant::now());
    if !keeper.refresh() {
        return None;
    }
    let version = keeper.version;
    if let Some(display) = keeper.displays.iter().find(|d| d.rect == part) {
        return Some(read(&display.pixels, version));
    }
    if keeper.displays.len() == 1 && !keeper.covers(part) {
        // Coordinates that do not belong to this display.
        return None;
    }
    let line = part.2 as usize * 4;
    let mut whole = vec![0u8; line * part.3 as usize];
    for display in &keeper.displays {
        let (x, y, w, h) = overlap(display.rect, part);
        let (from_line, bytes) = (display.rect.2 as usize * 4, w as usize * 4);
        for row in 0..h {
            let from = (y - display.rect.1 + row) as usize * from_line + (x - display.rect.0) as usize * 4;
            let to = (y - part.1 + row) as usize * line + (x - part.0) as usize * 4;
            whole[to..to + bytes].copy_from_slice(&display.pixels[from..from + bytes]);
        }
    }
    Some(read(&whole, version))
}

fn close_when_idle() {
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let mut slot = KEEPER.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_none_or(|k| k.last_look.is_none_or(|at| at.elapsed() > IDLE)) {
            *slot = None;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tells which part does not work on this PC.
    #[test]
    #[ignore = "needs a real, unlocked desktop"]
    fn each_display_answers() {
        // SAFETY: plain calls; every interface is owned.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            for a in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(a) else { break };
                let name = adapter.GetDesc1().unwrap().Description;
                println!("graphics {a}: {}", String::from_utf16_lossy(&name).trim_end_matches('\0'));
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else { break };
                    let began = Instant::now();
                    let display = Display::open(&adapter, &output.cast().unwrap());
                    println!("  display {o}: opened in {:?}, {:?}", began.elapsed(), display.as_ref().map(|d| d.rect));
                    let Ok(mut display) = display else { continue };
                    for _ in 0..12 {
                        let began = Instant::now();
                        let answer = display.refresh();
                        let lit = display.pixels.chunks_exact(4 * 97).filter(|p| p[..3].iter().any(|c| *c > 6)).count();
                        println!("    look: {:?} {answer:?}, {lit} lit points", began.elapsed());
                        std::thread::sleep(Duration::from_millis(40));
                    }
                }
            }
        }
    }

    #[test]
    fn parts_of_two_displays_are_found() {
        let (left, right) = ((-1920, 0, 1920, 1080), (0, 0, 2560, 1440));
        assert_eq!(overlap(left, (-100, 50, 200, 100)), (-100, 50, 100, 100));
        assert_eq!(overlap(right, (-100, 50, 200, 100)), (0, 50, 100, 100));
        assert_eq!(overlap(right, (-500, 0, 100, 100)).2, 0);
    }
}
