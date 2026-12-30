//! The screen as H.264, made by the encoder that comes with Windows.

use crate::masking::{classify_privacy, CapturePrivacy, MaskPlan, MaskReason, Rect};
use crate::platform_windows::foreground_info;
use crate::protocol::CmdError;
use crate::video::{ScreenVideo, VideoEvent, VideoWanted};
use std::mem::ManuallyDrop;
use std::time::Instant;
use windows::core::Interface;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO,
};

fn no_picture() -> CmdError {
    CmdError::new(
        "capture_failed",
        "The screen could not be captured. This happens when the PC is locked or Windows is asking for permission.",
    )
}

/// A copy of one part of the screen that is used again for every frame.
struct ScreenCopy {
    rect: (i32, i32, i32, i32),
    memory: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u8,
    /// Which picture and which pointer the bitmap shows.
    seen: Option<(u64, (isize, i32, i32))>,
}

/// Shape and place of the mouse pointer; a hidden one has shape 0.
fn pointer_now() -> (isize, i32, i32) {
    let mut info =
        CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
    // SAFETY: `info` knows its size and outlives the call.
    if unsafe { GetCursorInfo(&mut info) }.is_err() || info.flags != CURSOR_SHOWING {
        return (0, 0, 0);
    }
    (info.hCursor.0 as isize, info.ptScreenPos.x, info.ptScreenPos.y)
}

impl ScreenCopy {
    fn new(rect: (i64, i64, i64, i64)) -> Result<Self, CmdError> {
        let (left, top, width, height) =
            (rect.0 as i32, rect.1 as i32, rect.2 as i32, rect.3 as i32);
        if !(16..=32_000).contains(&width) || !(16..=32_000).contains(&height) {
            return Err(no_picture());
        }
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
        // SAFETY: what is made here is released in `drop`, or right
        // here when the bitmap cannot be made.
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err(no_picture());
            }
            let memory = CreateCompatibleDC(Some(screen));
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            ReleaseDC(None, screen);
            match bitmap {
                Ok(bitmap) if !bits.is_null() => {
                    let before = SelectObject(memory, HGDIOBJ(bitmap.0));
                    Ok(Self {
                        rect: (left, top, width, height),
                        memory,
                        bitmap,
                        before,
                        bits: bits as *mut u8,
                        seen: None,
                    })
                }
                _ => {
                    let _ = DeleteDC(memory);
                    Err(no_picture())
                }
            }
        }
    }

    /// The screen now, with the mouse pointer on it. False = the same as
    /// last time.
    fn take(&mut self) -> Result<bool, CmdError> {
        let (left, top, width, height) = self.rect;
        let pointer = pointer_now();
        let (seen, bits) = (self.seen, self.bits);
        let quick = crate::win_duplicate::look(
            (left as i64, top as i64, width as i64, height as i64),
            |bgrx, version| {
                let now = Some((version, pointer));
                if now != seen {
                    // SAFETY: the bitmap has exactly this size, and
                    // nothing else touches it now.
                    unsafe { std::ptr::copy_nonoverlapping(bgrx.as_ptr(), bits, bgrx.len()) };
                }
                now
            },
        );
        if let Some(now) = quick {
            if now == seen {
                return Ok(false);
            }
            self.seen = now;
            // SAFETY: as below.
            unsafe {
                self.draw_pointer();
                let _ = GdiFlush();
            }
            return Ok(true);
        }
        self.seen = None;
        // SAFETY: the handles live as long as `self`.
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err(no_picture());
            }
            let copied = BitBlt(self.memory, 0, 0, width, height, Some(screen), left, top, SRCCOPY);
            ReleaseDC(None, screen);
            copied.map_err(|_| no_picture())?;
            self.draw_pointer();
            let _ = GdiFlush();
        }
        Ok(true)
    }

    unsafe fn draw_pointer(&self) {
        unsafe {
            let mut info = CURSORINFO {
                cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut info).is_err() || info.flags != CURSOR_SHOWING {
                return;
            }
            let mut icon = ICONINFO::default();
            let POINT { x, y } = info.ptScreenPos;
            if GetIconInfo(info.hCursor.into(), &mut icon).is_ok() {
                let _ = DrawIconEx(
                    self.memory,
                    x - self.rect.0 - icon.xHotspot as i32,
                    y - self.rect.1 - icon.yHotspot as i32,
                    info.hCursor.into(),
                    0,
                    0,
                    0,
                    None,
                    DI_NORMAL,
                );
                let _ = DeleteObject(HGDIOBJ(icon.hbmMask.0));
                let _ = DeleteObject(HGDIOBJ(icon.hbmColor.0));
            }
        }
    }

    fn pixels(&mut self) -> &mut [u8] {
        let length = self.rect.2 as usize * self.rect.3 as usize * 4;
        // SAFETY: the bitmap has exactly this size and lives as long as
        // `self`; nothing draws on it while the slice is borrowed.
        unsafe { std::slice::from_raw_parts_mut(self.bits, length) }
    }

    /// Paint over what must not be seen.
    fn cover(&mut self, plan: &MaskPlan) {
        let (left, top, width, height) = self.rect;
        let pixels = self.pixels();
        for (Rect { x, y, width: w, height: h }, _) in &plan.rects {
            let (x0, x1) = ((x - left).clamp(0, width), (x - left + w).clamp(0, width));
            for row in (y - top).clamp(0, height)..(y - top + h).clamp(0, height) {
                let line = row as usize * width as usize * 4;
                pixels[line + x0 as usize * 4..line + x1.max(x0) as usize * 4].fill(32);
            }
        }
    }
}

impl Drop for ScreenCopy {
    fn drop(&mut self) {
        // SAFETY: made in `new`, released only here.
        unsafe {
            SelectObject(self.memory, self.before);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.memory);
        }
    }
}

/// Shrink a BGRX picture and turn it into NV12 (the encoder's format),
/// on a few threads at once.
struct Shrink {
    from: (usize, usize),
    to: (usize, usize),
    /// For every output column: byte offset of the left pixel, and how
    /// much of the right one is mixed in (0-256).
    columns: Vec<(usize, u32)>,
}

impl Shrink {
    fn new(from: (usize, usize), to: (usize, usize)) -> Self {
        let columns = (0..to.0).map(|x| {
            let (left, part) = Self::place(x, from.0, to.0);
            (left * 4, part)
        });
        Self { from, to, columns: columns.collect() }
    }

    /// The two source lines an output line lies between.
    fn place(at: usize, from: usize, to: usize) -> (usize, u32) {
        let middle = ((2 * at + 1) * from * 128 / to).saturating_sub(128);
        let first = (middle / 256).min(from.saturating_sub(2));
        (first, (middle - first * 256).min(256) as u32)
    }

    fn run(&self, bgrx: &[u8], nv12: &mut [u8]) {
        let (w, h) = self.to;
        let (luma, chroma) = nv12.split_at_mut(w * h);
        let bands = 4;
        let rows = (h / 2).div_ceil(bands) * 2;
        std::thread::scope(|threads| {
            for (band, (luma, chroma)) in
                luma.chunks_mut(rows * w).zip(chroma.chunks_mut(rows / 2 * w)).enumerate()
            {
                threads.spawn(move || self.band(bgrx, band * rows, luma, chroma));
            }
        });
    }

    fn band(&self, bgrx: &[u8], first: usize, luma: &mut [u8], chroma: &mut [u8]) {
        let (w, h) = self.to;
        let stride = self.from.0 * 4;
        let plain = self.from == self.to;
        // Blue, green and red of two output lines, for the shared colour.
        let mut sums = vec![[0u32; 3]; w / 2];
        for (index, line) in luma.chunks_exact_mut(w).enumerate() {
            let (top, down) = if plain { (first + index, 0) } else { Self::place(first + index, self.from.1, h) };
            let upper = &bgrx[top * stride..][..stride];
            let lower = if plain { upper } else { &bgrx[(top + 1) * stride..][..stride] };
            for (x, out) in line.iter_mut().enumerate() {
                let mut color = [0u32; 3];
                if plain {
                    for c in 0..3 {
                        color[c] = upper[x * 4 + c] as u32;
                    }
                } else {
                    let (at, part) = self.columns[x];
                    let (a, b) = (&upper[at..at + 8], &lower[at..at + 8]);
                    for c in 0..3 {
                        let above = a[c] as u32 * (256 - part) + a[c + 4] as u32 * part;
                        let below = b[c] as u32 * (256 - part) + b[c + 4] as u32 * part;
                        color[c] = (above * (256 - down) + below * down + 32_768) >> 16;
                    }
                }
                let [b, g, r] = color;
                *out = (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16) as u8;
                let sum = &mut sums[x / 2];
                sum[0] += b;
                sum[1] += g;
                sum[2] += r;
            }
            if index % 2 == 1 {
                let pairs = chroma[index / 2 * w..][..w].chunks_exact_mut(2);
                for (pair, sum) in pairs.zip(&mut sums) {
                    let [b, g, r] = sum.map(|s| (s / 4) as i32);
                    pair[0] = (((-26 * r - 86 * g + 112 * b + 128) >> 8) + 128) as u8;
                    pair[1] = (((112 * r - 102 * g - 10 * b + 128) >> 8) + 128) as u8;
                    *sum = [0; 3];
                }
            }
        }
    }
}

struct Encoder {
    transform: IMFTransform,
    settings: Option<ICodecAPI>,
    output_size: u32,
    own_samples: bool,
    began: Instant,
    /// Size and shape of the pictures, needed before the first one.
    header: Vec<u8>,
}

impl Encoder {
    fn new((width, height): (u32, u32), fps: u32, rate: u32) -> windows::core::Result<Self> {
        // SAFETY: plain calls on interfaces owned here.
        unsafe {
            let transform: IMFTransform =
                CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)?;
            let settings = transform.cast::<ICodecAPI>().ok();
            if let Some(settings) = &settings {
                // Each of these is a wish; the encoder works without.
                let set = |what, value: VARIANT| {
                    let _ = settings.SetValue(&what, &value);
                };
                set(CODECAPI_AVLowLatencyMode, VARIANT::from(true));
                set(
                    CODECAPI_AVEncCommonRateControlMode,
                    VARIANT::from(eAVEncCommonRateControlMode_LowDelayVBR.0 as u32),
                );
                set(CODECAPI_AVEncCommonMeanBitRate, VARIANT::from(rate));
                set(CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32));
                // The connection loses nothing, so whole pictures are
                // only made when asked for.
                set(CODECAPI_AVEncMPVGOPSize, VARIANT::from(3_000u32));
            }
            let both = |high: u32, low: u32| ((high as u64) << 32) | low as u64;
            let kind = |format| -> windows::core::Result<IMFMediaType> {
                let kind = MFCreateMediaType()?;
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                kind.SetGUID(&MF_MT_SUBTYPE, format)?;
                kind.SetUINT64(&MF_MT_FRAME_SIZE, both(width, height))?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, both(fps, 1))?;
                kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, both(1, 1))?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                Ok(kind)
            };
            let output = kind(&MFVideoFormat_H264)?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, rate)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)?;
            transform.SetOutputType(0, &output, 0)?;
            transform.SetInputType(0, &kind(&MFVideoFormat_NV12)?, 0)?;
            let info = transform.GetOutputStreamInfo(0)?;
            let gives = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            let mut encoder = Self {
                transform,
                settings,
                output_size: info.cbSize.max(width * height * 3 / 2),
                own_samples: info.dwFlags & gives == 0,
                began: Instant::now(),
                header: Vec::new(),
            };
            encoder.read_header();
            Ok(encoder)
        }
    }

    fn read_header(&mut self) {
        // SAFETY: as above; the buffer has the size that was told.
        unsafe {
            let Ok(kind) = self.transform.GetOutputCurrentType(0) else { return };
            let Ok(size) = kind.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else { return };
            let mut header = vec![0u8; size as usize];
            if kind.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None).is_ok() {
                self.header = header;
            }
        }
    }

    fn set_rate(&self, rate: u32) {
        if let Some(settings) = &self.settings {
            // SAFETY: the value lives through the call.
            unsafe {
                let _ = settings.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(rate));
            }
        }
    }

    /// One picture in, one frame out. `None` = the encoder keeps it for
    /// a moment.
    fn encode(&mut self, nv12: &[u8], fresh: bool, fps: u32) -> windows::core::Result<Option<(bool, Vec<u8>)>> {
        // SAFETY: buffers are only touched between Lock and Unlock, and
        // never past the length they were made with.
        unsafe {
            if fresh {
                if let Some(settings) = &self.settings {
                    let _ = settings.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                }
            }
            let buffer = MFCreateMemoryBuffer(nv12.len() as u32)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None)?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), to, nv12.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(nv12.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime((self.began.elapsed().as_nanos() / 100) as i64)?;
            sample.SetSampleDuration(10_000_000 / fps.max(1) as i64)?;
            self.transform.ProcessInput(0, &sample, 0)?;

            let mut whole: Option<(bool, Vec<u8>)> = None;
            loop {
                let room = if self.own_samples {
                    let room = MFCreateSample()?;
                    room.AddBuffer(&MFCreateMemoryBuffer(self.output_size)?)?;
                    Some(room)
                } else {
                    None
                };
                let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(room), ..Default::default() }];
                let mut status = 0;
                let done = self.transform.ProcessOutput(0, &mut out, &mut status);
                let [out] = out;
                let sample = ManuallyDrop::into_inner(out.pSample);
                drop(ManuallyDrop::into_inner(out.pEvents));
                match done {
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(e) => return Err(e),
                    Ok(()) => {}
                }
                let Some(sample) = sample else { break };
                let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut from, mut length) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut from, None, Some(&mut length))?;
                let data = std::slice::from_raw_parts(from, length as usize);
                let (any_key, bytes) = whole.get_or_insert_with(Default::default);
                *any_key |= key;
                bytes.extend_from_slice(data);
                buffer.Unlock()?;
            }
            if self.header.is_empty() {
                self.read_header();
            }
            if let Some((true, bytes)) = &mut whole {
                if !starts_with_header(bytes) {
                    bytes.splice(0..0, self.header.iter().copied());
                }
            }
            Ok(whole)
        }
    }
}

/// Is there a sequence header (NAL type 7) among the first parts?
fn starts_with_header(data: &[u8]) -> bool {
    data.windows(4).take(64).any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7)
}

/// Windows media and COM, closed again on the thread that opened them.
struct Opened(bool);

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: pairs with the calls in `open`.
        unsafe {
            let _ = MFShutdown();
            if self.0 {
                CoUninitialize();
            }
        }
    }
}

/// After the last change the picture gets sharp over a few more frames.
const SHARPEN: u32 = 10;

struct WindowsVideo {
    // Dropped in this order: `opened` last.
    encoder: Encoder,
    copy: ScreenCopy,
    shrink: Shrink,
    nv12: Vec<u8>,
    last: Vec<u8>,
    still_for: u32,
    hidden: bool,
    covered: MaskPlan,
    fps: u32,
    size: (u32, u32),
    _opened: Opened,
}

/// Open the video of one part of the desktop on this thread.
pub fn open(rect: (i64, i64, i64, i64), wanted: VideoWanted) -> Result<Box<dyn ScreenVideo>, CmdError> {
    let failed = |e: windows::core::Error| CmdError::new("video_unavailable", e.message());
    // SAFETY: closed again when `opened` is dropped.
    let opened = unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let media = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        let opened = Opened(com);
        media.map_err(failed)?;
        opened
    };
    let copy = ScreenCopy::new(rect)?;
    let (w, h) = (rect.2 as u32, rect.3 as u32);
    // Whole blocks of 16: some phones show the filled-up rest of a
    // block as a green line.
    let blocks = |n: u32| ((n + 8) / 16 * 16).max(16);
    let width = (w.min(wanted.max_width) / 16 * 16).max(16);
    let size = (width, blocks((h as u64 * width as u64 / w as u64) as u32));
    let encoder = Encoder::new(size, wanted.fps, wanted.best_rate() / 2).map_err(failed)?;
    Ok(Box::new(WindowsVideo {
        encoder,
        shrink: Shrink::new((w as usize, h as usize), (size.0 as usize, size.1 as usize)),
        nv12: vec![0; size.0 as usize * size.1 as usize * 3 / 2],
        last: Vec::new(),
        still_for: 0,
        hidden: false,
        covered: MaskPlan::default(),
        fps: wanted.fps,
        size,
        copy,
        _opened: opened,
    }))
}

impl ScreenVideo for WindowsVideo {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn set_rate(&mut self, bits_per_second: u32) {
        self.encoder.set_rate(bits_per_second);
    }

    fn next(&mut self, privacy: &CapturePrivacy, fresh: bool) -> Result<VideoEvent, CmdError> {
        let look = || {
            if privacy.active() { classify_privacy(&foreground_info(), privacy) } else { MaskPlan::default() }
        };
        // Asked before and after, like for single pictures: a private
        // window that comes or goes in between is never shown.
        let mut plan = look();
        let taken = self.copy.take();
        plan.merge(look());
        let hide = match (&taken, plan.full_frame) {
            (_, Some(reason)) => Some(reason),
            (Err(_), None) if privacy.active() => Some(MaskReason::CaptureFailed),
            _ => None,
        };
        if let Some(reason) = hide {
            self.hidden = true;
            // What came meanwhile was never sent: start from anew.
            self.copy.seen = None;
            return Ok(VideoEvent::Hidden(reason));
        }
        // A new cover needs a new picture below it.
        let moved = taken? || plan != self.covered;
        if moved {
            self.copy.cover(&plan);
        }
        if plan != self.covered {
            // Next time the picture is copied anew, without old covers.
            self.copy.seen = None;
            self.covered = plan;
        }
        let fresh = fresh || std::mem::take(&mut self.hidden);
        let pixels = self.copy.pixels();
        if !moved || self.last.as_slice() == &*pixels {
            self.still_for += 1;
            if self.still_for > SHARPEN && !fresh {
                return Ok(VideoEvent::Still);
            }
        } else {
            self.still_for = 0;
            self.last.clear();
            self.last.extend_from_slice(pixels);
            self.shrink.run(&self.last, &mut self.nv12);
        }
        let frame = self
            .encoder
            .encode(&self.nv12, fresh, self.fps)
            .map_err(|e| CmdError::new("video_unavailable", e.message()))?;
        Ok(match frame {
            Some((key, data)) => VideoEvent::Frame { key, data },
            None => VideoEvent::Still,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_way_into_the_video() {
        // White, black, red and blue, one quarter each, made half as big.
        let (w, h) = (64usize, 64usize);
        let mut bgrx = Vec::new();
        for y in 0..h {
            for x in 0..w {
                bgrx.extend_from_slice(match (x < 32, y < 32) {
                    (true, true) => &[255, 255, 255, 0],
                    (false, true) => &[0, 0, 0, 0],
                    (true, false) => &[0, 0, 255, 0],
                    (false, false) => &[255, 0, 0, 0],
                });
            }
        }
        for to in [(32, 32), (64, 64), (48, 48)] {
            let mut out = vec![0u8; to.0 * to.1 * 3 / 2];
            Shrink::new((w, h), to).run(&bgrx, &mut out);
            let at = |x: usize, y: usize| {
                let c = to.0 * to.1 + y / 2 * to.0 + x / 2 * 2;
                [out[y * to.0 + x], out[c], out[c + 1]]
            };
            let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
            let (l, r) = (4, to.0 - 5);
            assert!(near(at(l, l), [235, 128, 128]), "white {:?} {to:?}", at(l, l));
            assert!(near(at(r, l), [16, 128, 128]), "black {:?} {to:?}", at(r, l));
            assert!(near(at(l, r), [63, 102, 240]), "red {:?} {to:?}", at(l, r));
            assert!(near(at(r, r), [32, 240, 118]), "blue {:?} {to:?}", at(r, r));
        }
    }

    #[test]
    fn a_sequence_header_is_found() {
        assert!(starts_with_header(&[0, 0, 0, 1, 0x67, 1, 2, 3]));
        assert!(starts_with_header(&[0, 0, 0, 1, 9, 16, 0, 0, 0, 1, 0x67, 1]));
        assert!(!starts_with_header(&[0, 0, 0, 1, 0x65, 1, 2, 3]));
    }
}
