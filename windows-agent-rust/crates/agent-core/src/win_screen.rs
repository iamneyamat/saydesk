//! Pictures of the screen, straight from Windows. No helper program is
//! started, so one picture takes a few hundredths of a second instead
//! of one or two seconds.

use crate::platform::MonitorInfo;
use crate::protocol::CmdError;
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    CAPTUREBLT, DIB_RGB_COLORS, HDC, HGDIOBJ, HMONITOR, MONITORINFO, MONITORINFOEXW, SRCCOPY,
};

/// The displays, in the order Windows lists them, in real pixels.
pub fn monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the vector below, alive for the whole call.
        let out = unsafe { &mut *(out.0 as *mut Vec<MonitorInfo>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: cbSize says the buffer is the longer EX form.
        if unsafe { GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO) }.as_bool() {
            let r = info.monitorInfo.rcMonitor;
            let end = info.szDevice.iter().position(|c| *c == 0).unwrap_or(info.szDevice.len());
            const PRIMARY: u32 = 1; // MONITORINFOF_PRIMARY
            out.push(MonitorInfo {
                index: out.len() as u32,
                name: String::from_utf16_lossy(&info.szDevice[..end]),
                rect: (
                    r.left as i64,
                    r.top as i64,
                    (r.right - r.left) as i64,
                    (r.bottom - r.top) as i64,
                ),
                primary: info.monitorInfo.dwFlags & PRIMARY != 0,
            });
        }
        BOOL(1)
    }
    let mut found: Vec<MonitorInfo> = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut found as *mut _ as isize));
    }
    found
}

/// Copy one part of the screen. Fails while the PC is locked or a
/// Windows security prompt covers the screen.
pub fn grab(rect: (i64, i64, i64, i64)) -> Result<image::RgbImage, CmdError> {
    with_pixels(rect, true, |bgrx, width, height| {
        let mut rgb = Vec::with_capacity(bgrx.len() / 4 * 3);
        for p in bgrx.chunks_exact(4) {
            rgb.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        image::RgbImage::from_raw(width, height, rgb)
    })
}

/// A small grey copy, only for "did anything change?". It takes every
/// second or third pixel as it is, so a thin line stays sharp.
pub fn glance(rect: (i64, i64, i64, i64)) -> Result<image::GrayImage, CmdError> {
    with_pixels(rect, false, |bgrx, width, height| {
        let step = (width as usize).div_ceil(1000).max(1);
        let (w, h) = (width as usize / step, height as usize / step);
        let mut gray = Vec::with_capacity(w * h);
        for y in 0..h {
            let line = &bgrx[y * step * width as usize * 4..][..width as usize * 4];
            gray.extend(line.chunks_exact(4 * step).take(w).map(|p| {
                ((p[0] as u32 * 29 + p[1] as u32 * 150 + p[2] as u32 * 77) >> 8) as u8
            }));
        }
        image::GrayImage::from_raw(w as u32, h as u32, gray)
    })
}

/// `blt_layers`: ask for see-through windows too. That makes the mouse
/// pointer blink, so the quick look goes without.
fn with_pixels<T>(
    rect: (i64, i64, i64, i64),
    blt_layers: bool,
    read: impl FnOnce(&[u8], u32, u32) -> Option<T>,
) -> Result<T, CmdError> {
    let failed = || {
        CmdError::new(
            "capture_failed",
            "The screen could not be captured. This happens when the PC is locked or Windows is asking for permission.",
        )
    };
    let (left, top, width, height) = (rect.0 as i32, rect.1 as i32, rect.2 as i32, rect.3 as i32);
    if width <= 0 || height <= 0 || width > 32_000 || height > 32_000 {
        return Err(failed());
    }
    let mut read = Some(read);
    let quick = crate::win_duplicate::look(rect, |bgrx, _| {
        read.take().and_then(|read| read(bgrx, width as u32, height as u32))
    });
    if let Some(picture) = quick {
        return picture.ok_or_else(failed);
    }
    let Some(read) = read else { return Err(failed()) };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: every handle made here is released below on every path,
    // and `bits` is only read while its bitmap is alive.
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err(failed());
        }
        let memory = CreateCompatibleDC(Some(screen));
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut picture = None;
        if let Ok(bitmap) = bitmap {
            let before = SelectObject(memory, HGDIOBJ(bitmap.0));
            let copied = BitBlt(
                memory, 0, 0, width, height, Some(screen), left, top,
                if blt_layers { SRCCOPY | CAPTUREBLT } else { SRCCOPY },
            );
            if copied.is_ok() && !bits.is_null() {
                let count = width as usize * height as usize;
                let bgrx = std::slice::from_raw_parts(bits as *const u8, count * 4);
                picture = read(bgrx, width as u32, height as u32);
            }
            SelectObject(memory, before);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        picture.ok_or_else(failed)
    }
}
