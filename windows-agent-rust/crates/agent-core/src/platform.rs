//! Platform boundary: everything that touches the OS sits behind
//! [`Platform`]. Windows implementation in `platform_windows`
//! (`#[cfg(windows)]`, `windows` crate + a few PowerShell helpers for
//! COM-only surfaces). Elsewhere [`StubPlatform`] runs the pure-Rust
//! commands (file search, folder/zip/rename, temp cleanup, system info)
//! and returns honest errors for Windows-only actions.

use crate::masking::{CapturePrivacy, ForegroundInfo, MaskPlan, MaskReason, MASK_RGB};
use crate::protocol::*;
use serde_json::{json, Map, Value};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone)]
pub struct Capture {
    pub bytes: Vec<u8>,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub masked: bool,
    pub mask_reason: Option<MaskReason>,
}

impl Capture {
    pub fn to_data(&self) -> Value {
        use base64::Engine;
        json!({
            "format": self.format,
            "width": self.width,
            "height": self.height,
            "sizeBytes": self.bytes.len(),
            "imageBase64": base64::engine::general_purpose::STANDARD.encode(&self.bytes),
            "masked": self.masked,
            "maskReason": self.mask_reason.map(|r| r.as_str()),
        })
    }
}

/// How fast the agent pointer travels to a click target. Animated
/// movement lets the user follow what the agent is about to click
/// (Skydive slow/fast parity); `Fast` is the default smooth glide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseSpeed {
    Instant,
    #[default]
    Fast,
    Slow,
}

impl MouseSpeed {
    pub fn as_str(&self) -> &'static str {
        match self {
            MouseSpeed::Instant => "instant",
            MouseSpeed::Fast => "fast",
            MouseSpeed::Slow => "slow",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "instant" | "none" | "off" => Some(MouseSpeed::Instant),
            "fast" | "fast_smooth" | "fast-smooth" | "smooth" => Some(MouseSpeed::Fast),
            "slow" => Some(MouseSpeed::Slow),
            _ => None,
        }
    }
    /// Glide duration for a move of `distance_px` pixels. Short hops
    /// stay snappy; long cross-screen moves get time to be followed.
    pub fn animation_duration(&self, distance_px: f64) -> std::time::Duration {
        let ms = match self {
            MouseSpeed::Instant => 0.0,
            MouseSpeed::Fast => (140.0 + distance_px * 0.12).clamp(140.0, 380.0),
            MouseSpeed::Slow => (550.0 + distance_px * 0.35).clamp(550.0, 1300.0),
        };
        std::time::Duration::from_millis(ms as u64)
    }
}

/// Ease-in-out pointer path from `from` to `to` (inclusive of `to`,
/// exclusive of `from`). Empty for `Instant` or a zero-length move:
/// the caller then sets the cursor directly.
pub fn mouse_animation_points(
    from: (i64, i64),
    to: (i64, i64),
    speed: MouseSpeed,
) -> Vec<(i64, i64)> {
    let dx = (to.0 - from.0) as f64;
    let dy = (to.1 - from.1) as f64;
    let distance = (dx * dx + dy * dy).sqrt();
    let duration = speed.animation_duration(distance);
    if duration.is_zero() || distance < 2.0 {
        return Vec::new();
    }
    // ~60 fps steps, capped so a slow glide stays a glide, not a crawl.
    let steps = ((duration.as_millis() as usize) / 16).clamp(4, 90);
    let mut points = Vec::with_capacity(steps);
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        // Smoothstep easing: gentle start, gentle landing on target.
        let eased = t * t * (3.0 - 2.0 * t);
        points.push((
            from.0 + (dx * eased).round() as i64,
            from.1 + (dy * eased).round() as i64,
        ));
    }
    if let Some(last) = points.last_mut() {
        *last = to;
    }
    points
}

/// One physical display. `rect` is (left, top, width, height) in
/// virtual-screen coordinates (left/top may be negative).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MonitorInfo {
    pub index: u32,
    pub name: String,
    pub rect: (i64, i64, i64, i64),
    pub primary: bool,
}

/// Snapshot of the user's own hands on the PC, for pause-on-input.
/// `cursor: None` / all-false means "cannot tell" (non-Windows stub),
/// never "the user is definitely idle" — callers must fail open only
/// where a click guard would otherwise block every task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputSnapshot {
    pub cursor: Option<(i64, i64)>,
    /// A non-modifier key (or mouse button) is physically down now.
    pub typing: bool,
    pub mouse_button_down: bool,
}

impl InputSnapshot {
    pub fn hands_busy(&self) -> bool {
        self.typing || self.mouse_button_down
    }
}

/// What to do with a text box.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FillText {
    pub text: String,
    /// Press Enter once the text is there.
    pub enter: bool,
    /// After the old text (true) or instead of it (false). None = a
    /// one-line box is replaced, a page of text is added to.
    pub append: Option<bool>,
}

pub trait Platform: Send + Sync {
    /// Execute one OS command from the catalog. Dispatcher-handled
    /// commands (ping/help/stop/routines/vision confirm) never arrive.
    fn execute<'a>(
        &'a self,
        command: &'a str,
        params: &'a Map<String, Value>,
        cancel: CancelToken,
    ) -> BoxFuture<'a, CmdResult>;

    /// Current lock state for status push (poll trait).
    fn pc_state(&self) -> PcState;

    /// The folder the user calls by this name, wherever it is.
    fn find_folder(&self, name: &str) -> Option<std::path::PathBuf> {
        shared::find_folder(name)
    }

    /// Virtual screen rect (left, top, width, height) for fraction
    /// click mapping. Default 1920x1080 at origin.
    fn virtual_screen(&self) -> (i64, i64, i64, i64) {
        (0, 0, 1920, 1080)
    }

    /// Masked screenshot capture (masking applied before encode).
    /// `monitor` is "all" (virtual screen), "primary", or a display
    /// index as a decimal string ("0", "1", ...) matching
    /// [`MonitorInfo::index`].
    fn capture<'a>(
        &'a self,
        monitor: &'a str,
        format: &'a str,
        quality: u8,
        max_width: u32,
        privacy: &'a CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>>;

    /// A small grey copy of one display, only to see whether something
    /// changed. It is not masked, so it must never leave this PC or be
    /// stored. `None` = not possible here.
    fn glance<'a>(&'a self, _monitor: &'a str) -> BoxFuture<'a, Option<image::GrayImage>> {
        Box::pin(async { None })
    }

    /// The whole desktop as video, for this thread only. An error means
    /// the caller sends single pictures instead.
    fn open_video(
        &self,
        _wanted: crate::video::VideoWanted,
    ) -> Result<Box<dyn crate::video::ScreenVideo>, CmdError> {
        Err(CmdError::new("video_unavailable", "This PC cannot make video of the screen."))
    }

    /// Foreground window facts (process, title, rect) for the
    /// never-capture check and recipe expect verification.
    /// `None` = cannot tell on this platform.
    fn foreground_info(&self) -> Option<ForegroundInfo> {
        None
    }

    /// Displays the user can pick from. Default: one virtual display.
    fn monitors(&self) -> Vec<MonitorInfo> {
        vec![MonitorInfo {
            index: 0,
            name: "Primary display".to_string(),
            rect: self.virtual_screen(),
            primary: true,
        }]
    }

    /// Rect a capture of `monitor` covers, for mapping 0-1000 brain
    /// coordinates back to absolute pixels. `None` = unknown index.
    fn monitor_rect(&self, monitor: &str) -> Option<(i64, i64, i64, i64)> {
        match monitor {
            "all" => Some(self.virtual_screen()),
            "primary" => self
                .monitors()
                .into_iter()
                .find(|m| m.primary)
                .map(|m| m.rect)
                .or_else(|| Some(self.virtual_screen())),
            other => {
                let index: u32 = other.trim().parse().ok()?;
                self.monitors()
                    .into_iter()
                    .find(|m| m.index == index)
                    .map(|m| m.rect)
            }
        }
    }

    /// Find a button, link or field by the name the user said, without
    /// any AI. `near` is where an AI saw it. `None` = no such name.
    fn find_element<'a>(
        &'a self,
        _target: &'a str,
        _near: Option<(i64, i64)>,
    ) -> BoxFuture<'a, Option<crate::elements::Found>> {
        Box::pin(async { None })
    }

    /// The same for long lists that make their rows while they are
    /// scrolled: page through them until the name turns up.
    fn seek_element<'a>(&'a self, _target: &'a str) -> BoxFuture<'a, Option<crate::elements::Found>> {
        Box::pin(async { None })
    }

    /// Where one can draw in the window in front, in pixels, and
    /// whether the window itself calls it a canvas.
    fn canvas<'a>(&'a self) -> BoxFuture<'a, Option<((i64, i64, i64, i64), bool)>> {
        Box::pin(async { None })
    }

    /// Draw these lines with the mouse, in pixels: press at the first
    /// point, follow the others, let go at the last.
    fn draw_strokes<'a>(
        &'a self,
        _strokes: &'a [Vec<(i64, i64)>],
        _cancel: CancelToken,
    ) -> BoxFuture<'a, Result<(), CmdError>> {
        Box::pin(async { Err(CmdError::new("not_supported", "This PC cannot draw with the mouse.")) })
    }

    /// What is at this point of the screen, if it has a name.
    fn element_at<'a>(&'a self, _x: i64, _y: i64) -> BoxFuture<'a, Option<crate::elements::Found>> {
        Box::pin(async { None })
    }

    /// The user's window in front: its number and its program.
    fn front_window(&self) -> Option<(i64, String)> {
        None
    }

    /// The number of the last copy, and its text if it is newer than
    /// `seen` and may leave this PC.
    fn copied(&self, _seen: Option<u32>) -> Option<(u32, Option<String>)> {
        None
    }

    /// Everything in the window in front that can be clicked or
    /// written in, and (for an AI without eyes) the words on it.
    fn screen_items<'a>(
        &'a self,
        _with_words: bool,
    ) -> BoxFuture<'a, (Vec<crate::elements::ScreenItem>, Vec<String>)> {
        Box::pin(async { (Vec::new(), Vec::new()) })
    }

    /// Scroll a page to its own box with this name, when it has one that
    /// cannot be seen now.
    fn bring_box<'a>(&'a self, _into: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    /// Press the thing with this name at this place without the mouse.
    /// `false` = it does not let us, so it needs a real click.
    fn press_named<'a>(&'a self, _name: &'a str, _at: (i64, i64)) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    /// Find a listed thing again, check that it can be reached, and
    /// with `quiet` press it without the mouse if it lets us. The error
    /// says in plain words why it must not be clicked.
    fn press_item<'a>(
        &'a self,
        _item: &'a crate::elements::ScreenItem,
        _quiet: bool,
    ) -> BoxFuture<'a, Result<crate::elements::Pressed, String>> {
        Box::pin(async { Err("This PC cannot find things by number.".to_string()) })
    }

    /// Put text into a listed box and check that it arrived. `mouse`
    /// are the parameters of the click into it (speed, guard).
    fn fill_item<'a>(
        &'a self,
        _item: &'a crate::elements::ScreenItem,
        _fill: &'a FillText,
        _mouse: &'a Map<String, Value>,
    ) -> BoxFuture<'a, CmdResult> {
        Box::pin(async {
            Err(CmdError::new("not_supported", "This PC cannot fill boxes by number."))
        })
    }

    /// The user's own mouse/keyboard state right now (pause-on-input).
    fn input_snapshot(&self) -> InputSnapshot {
        InputSnapshot::default()
    }

    /// Speak `text` aloud on the PC (voice reply for brain/catalog
    /// results). Non-blocking where the platform allows it. Bangla
    /// text is passed through unchanged; whether it sounds right
    /// depends on a Bangla voice being installed (Windows SAPI).
    fn speak_text(&self, _text: &str) -> Result<(), String> {
        Err("voice reply only works on the Windows PC".to_string())
    }
}

pub fn default_platform() -> Arc<dyn Platform> {
    #[cfg(windows)]
    {
        Arc::new(crate::platform_windows::WindowsPlatform::new())
    }
    #[cfg(not(windows))]
    {
        Arc::new(StubPlatform)
    }
}

/// User-input snapshot without holding a platform handle (the brain
/// loop's default pause-on-input probe). Real on Windows
/// (GetCursorPos + GetAsyncKeyState), "cannot tell" elsewhere.
pub fn default_input_snapshot() -> InputSnapshot {
    #[cfg(windows)]
    {
        crate::platform_windows::input_snapshot()
    }
    #[cfg(not(windows))]
    {
        InputSnapshot::default()
    }
}

/// Speak aloud without holding a platform handle (brain voice reply).
pub fn default_speak_text(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::platform_windows::speak_text(text)
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Err("voice reply only works on the Windows PC".to_string())
    }
}

/// Displays without holding a platform handle (monitor picker data).
pub fn default_monitors() -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        crate::platform_windows::monitors()
    }
    #[cfg(not(windows))]
    {
        StubPlatform.monitors()
    }
}

/// Rect for a monitor selection string ("all"/"primary"/index).
pub fn default_monitor_rect(monitor: &str) -> Option<(i64, i64, i64, i64)> {
    #[cfg(windows)]
    {
        crate::platform_windows::WindowsPlatform.monitor_rect(monitor)
    }
    #[cfg(not(windows))]
    {
        StubPlatform.monitor_rect(monitor)
    }
}

pub fn windows_only(command: &str) -> CmdError {
    CmdError::new(
        "windows_only",
        format!("'{command}' only works on the Windows PC; this build is not running on Windows."),
    )
}

/// Non-Windows platform: shared pure-Rust commands work, Windows-only
/// actions fail honestly instead of pretending.
pub struct StubPlatform;

impl Platform for StubPlatform {
    fn execute<'a>(
        &'a self,
        command: &'a str,
        params: &'a Map<String, Value>,
        cancel: CancelToken,
    ) -> BoxFuture<'a, CmdResult> {
        Box::pin(async move {
            match command {
                "search_file" => shared::search_file(params, &cancel),
                "create_folder" => shared::create_folder(params),
                "create_file" => shared::create_file(params),
                "rename_path" => shared::rename_path(params),
                "zip_path" => shared::zip_path(params),
                "empty_temp_files" => shared::empty_temp_files(),
                "system_info" => Ok(shared::system_info()),
                "disk_space" => Ok(shared::disk_space()),
                "battery_status" => Ok(shared::battery_status()),
                "unlock_info" => Ok(unlock_info()),
                "open_url" => shared::validate_url(params)
                    .map(|url| HandlerOutput::with_data(
                        format!("Opened {}.", host_of(&url)),
                        json!({"url": url}),
                    ))
                    .and_then(|_| Err(windows_only(command))),
                _ => Err(windows_only(command)),
            }
        })
    }

    fn pc_state(&self) -> PcState {
        PcState::Awake
    }

    fn capture<'a>(
        &'a self,
        _monitor: &'a str,
        _format: &'a str,
        _quality: u8,
        _max_width: u32,
        _privacy: &'a CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async { Err(windows_only("screenshot")) })
    }
}

pub fn unlock_info() -> HandlerOutput {
    HandlerOutput::msg(
        "Windows does not let a phone unlock the PC. \
         You need to enter your PIN or password at the PC itself.",
    )
}

pub fn host_of(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url)
        .split(['/', '?', '#']).next().unwrap_or("")
        .to_string()
}

/// Apply a mask plan to encoded image bytes: full-frame discards pixels
/// (solid placeholder keeping bounds), rects are painted solid.
/// Returns (bytes, width, height).
pub fn apply_mask(
    bytes: &[u8],
    plan: &MaskPlan,
    format: &str,
    quality: u8,
) -> Result<(Vec<u8>, u32, u32), CmdError> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| CmdError::new("capture_failed", format!("image decode failed: {e}")))?;
    let mut rgb = img.to_rgb8();
    paint_mask(&mut rgb, plan);
    let encoded = encode_image(&rgb, format, quality)?;
    Ok((encoded, rgb.width(), rgb.height()))
}

/// Cover the private parts of a picture.
pub fn paint_mask(rgb: &mut image::RgbImage, plan: &MaskPlan) {
    let (w, h) = rgb.dimensions();
    if plan.full_frame.is_some() {
        for pixel in rgb.pixels_mut() {
            *pixel = image::Rgb(MASK_RGB);
        }
    } else {
        for (rect, _) in &plan.rects {
            let x0 = rect.x.max(0) as u32;
            let y0 = rect.y.max(0) as u32;
            let x1 = ((rect.x + rect.width).max(0) as u32).min(w);
            let y1 = ((rect.y + rect.height).max(0) as u32).min(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    rgb.put_pixel(x, y, image::Rgb(MASK_RGB));
                }
            }
        }
    }
}

/// Cover the private parts, shrink to `max_width` (0 = as it is) and
/// encode, in that order: nothing private survives in the small one.
pub fn finish_picture(
    mut rgb: image::RgbImage,
    plan: &MaskPlan,
    format: &str,
    quality: u8,
    max_width: u32,
) -> Result<(Vec<u8>, u32, u32), CmdError> {
    paint_mask(&mut rgb, plan);
    let (w, h) = rgb.dimensions();
    if max_width > 0 && w > max_width {
        let new_h = ((h as u64 * max_width as u64) / w as u64).max(1) as u32;
        rgb = image::imageops::thumbnail(&rgb, max_width, new_h);
    }
    let (w, h) = rgb.dimensions();
    Ok((encode_image(&rgb, format, quality)?, w, h))
}

/// Solid masked placeholder when capture itself failed (masking on).
pub fn masked_placeholder(
    width: u32,
    height: u32,
    format: &str,
    quality: u8,
) -> Result<Vec<u8>, CmdError> {
    let img = image::RgbImage::from_pixel(width.max(320), height.max(180), image::Rgb(MASK_RGB));
    encode_image(&img, format, quality)
}

pub fn encode_image(img: &image::RgbImage, format: &str, quality: u8) -> Result<Vec<u8>, CmdError> {
    let mut out = std::io::Cursor::new(Vec::new());
    if format == "png" {
        img.write_to(&mut out, image::ImageFormat::Png)
            .map_err(|e| CmdError::new("capture_failed", e.to_string()))?;
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
            &mut out,
            quality.clamp(10, 100),
        );
        img.write_with_encoder(encoder)
            .map_err(|e| CmdError::new("capture_failed", e.to_string()))?;
    }
    Ok(out.into_inner())
}

/// Downscale encoded image to max_width (0 = no downscale).
pub fn downscale(bytes: &[u8], format: &str, quality: u8, max_width: u32)
    -> Result<(Vec<u8>, u32, u32), CmdError>
{
    let img = image::load_from_memory(bytes)
        .map_err(|e| CmdError::new("capture_failed", e.to_string()))?;
    let (w, h) = (img.width(), img.height());
    if max_width == 0 || w <= max_width {
        return Ok((bytes.to_vec(), w, h));
    }
    let new_h = ((h as u64 * max_width as u64) / w as u64).max(1) as u32;
    let resized = img.resize_exact(max_width, new_h, image::imageops::FilterType::Triangle);
    let encoded = encode_image(&resized.to_rgb8(), format, quality)?;
    Ok((encoded, max_width, new_h))
}

pub fn home_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Known folder name -> path (EN + BN), incl. Recycle Bin marker.
/// A helper program that never opens a console window of its own.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn known_folder(name: &str) -> Option<PathBuf> {
    let home = home_dir();
    // OneDrive backup moves Desktop, Documents and Pictures.
    let place = |folder: &str| {
        let plain = home.join(folder);
        let moved = home.join("OneDrive").join(folder);
        if !plain.is_dir() && moved.is_dir() { moved } else { plain }
    };
    Some(match name.to_lowercase().as_str() {
        "downloads" | "ডাউনলোড" => home.join("Downloads"),
        "documents" | "ডকুমেন্ট" => place("Documents"),
        "desktop" | "ডেস্কটপ" => place("Desktop"),
        "pictures" | "ছবি" => place("Pictures"),
        "music" | "গান" => home.join("Music"),
        "videos" | "ভিডিও" => home.join("Videos"),
        "home" | "হোম" => home,
        _ => return None,
    })
}

pub fn is_recycle_bin(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "recycle bin" | "recyclebin" | "রিসাইকেল বিন" | "রিসাইকেল")
}

/// The drives inside this PC. No network drive: one that is switched
/// off holds up everything that asks for it.
fn drives() -> Vec<PathBuf> {
    #[cfg(windows)]
    return crate::platform_windows::fixed_drives();
    #[cfg(not(windows))]
    Vec::new()
}

/// Shared pure-Rust command implementations (also used on Windows).
pub mod shared {
    use super::*;

    pub fn validate_url(params: &Map<String, Value>) -> Result<String, CmdError> {
        let raw = require_string(params, "url", "URL")?;
        let url = if raw.starts_with("http://") || raw.starts_with("https://") {
            raw.clone()
        } else {
            format!("https://{raw}")
        };
        let host = host_of(&url);
        if host.is_empty()
            || !(host.contains('.') || host == "localhost")
            || url.chars().any(|c| c.is_whitespace())
        {
            return Err(CmdError::new("bad_url", format!("'{raw}' does not look like a web address.")));
        }
        Ok(url)
    }

    pub fn search_file(params: &Map<String, Value>, cancel: &CancelToken) -> CmdResult {
        let query = require_string(params, "query", "What to search for")?;
        let max_results = param_int(params, "maxResults", 20).clamp(1, 100) as usize;
        let home = home_dir();
        let mut roots: Vec<PathBuf> = ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"]
            .iter().map(|d| home.join(d)).collect();
        roots.push(home);
        let needle = query.to_lowercase();
        let mut found: Vec<(String, PathBuf, u64, std::time::SystemTime)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for root in roots {
            if found.len() >= 500 || cancel.cancelled() {
                break;
            }
            walk(&root, 0, &mut |path, meta| {
                if found.len() >= 500 {
                    return;
                }
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if name.to_lowercase().contains(&needle)
                        && seen.insert(path.to_path_buf())
                    {
                        found.push((
                            name.to_string(),
                            path.to_path_buf(),
                            meta.len(),
                            meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                        ));
                    }
                }
            }, cancel);
        }
        if cancel.cancelled() {
            return Err(CmdError::new("cancelled", "Stopped."));
        }
        found.sort_by(|a, b| b.3.cmp(&a.3));
        let truncated = found.len() > max_results;
        let results: Vec<Value> = found.iter().take(max_results).map(|(name, path, size, modified)| {
            let dt: chrono::DateTime<chrono::Local> = (*modified).into();
            json!({
                "name": name, "path": path.display().to_string(),
                "sizeBytes": size, "modified": dt.format("%Y-%m-%d %H:%M").to_string(),
            })
        }).collect();
        let count = results.len();
        let message = if count == 0 {
            format!("I found no file called '{query}'. To search the web, say: google {query}")
        } else {
            format!("Found {count} file{} for '{query}'.", if count == 1 { "" } else { "s" })
        };
        Ok(HandlerOutput::with_data(message, json!({
            "query": query, "count": count, "truncated": truncated, "results": results,
        })))
    }

    fn walk(
        dir: &Path,
        depth: usize,
        visit: &mut impl FnMut(&Path, &std::fs::Metadata),
        cancel: &CancelToken,
    ) {
        if depth > 12 || cancel.cancelled() {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            if cancel.cancelled() {
                return;
            }
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || name == "AppData" || name == "node_modules" {
                    continue;
                }
                walk(&path, depth + 1, visit, cancel);
            } else {
                visit(&path, &meta);
            }
        }
    }

    pub fn create_folder(params: &Map<String, Value>) -> CmdResult {
        let name = require_string(params, "name", "The folder name")?;
        if !name_can_be_used(&name) {
            return Err(CmdError::new("bad_name", "That folder name cannot be used."));
        }
        let target = inside(params, &name, home_dir())?;
        if target.exists() {
            return Ok(HandlerOutput::with_data(
                format!("That folder is already there: {}", target.display()),
                json!({"path": target.display().to_string(), "created": false}),
            ));
        }
        std::fs::create_dir_all(&target)
            .map_err(|e| CmdError::new("create_failed", format!("The folder could not be made: {e}")))?;
        Ok(HandlerOutput::with_data(
            format!("Folder made: {}", target.display()),
            json!({"path": target.display().to_string(), "created": true}),
        ))
    }

    /// A new file with the given text, or empty. Nothing is ever
    /// written over, and a file that runs as a program is not made.
    pub fn create_file(params: &Map<String, Value>) -> CmdResult {
        let name = require_string(params, "name", "The file name")?;
        let name = with_ending(name.trim());
        let text = params.get("text").and_then(Value::as_str).unwrap_or_default();
        if !name_can_be_used(&name) {
            return Err(CmdError::new("bad_name", "That file name cannot be used."));
        }
        let ending = ending_of(&name).unwrap_or_default();
        let only_empty = EMPTY_FILES.contains(&ending.as_str());
        if !only_empty && !TEXT_FILES.contains(&ending.as_str()) {
            return Err(CmdError::new(
                "bad_type",
                format!("SayDesk cannot make a .{ending} file by itself. Make it in the app that uses it."),
            ));
        }
        if only_empty && !text.is_empty() {
            return Err(CmdError::new(
                "bad_type",
                format!("A .{ending} file can only be made empty. Open it in its app, then write the text there."),
            ));
        }
        let documents = known_folder("documents").unwrap_or_else(home_dir);
        let target = inside(params, &name, documents)?;
        if let Some(folder) = target.parent().filter(|folder| !folder.is_dir()) {
            return Err(no_folder(&folder.display().to_string()));
        }
        // Excel reads Bangla in a .csv only with this mark in front.
        let mark = if ending == "csv" && !text.is_ascii() { "\u{feff}" } else { "" };
        // The last line ends too. Without that the next line, added by a
        // script, went on in the same one.
        let end = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
        let whole = format!("{mark}{text}{end}");
        // A file with nothing in it has nothing to lose: made first, and
        // now comes what belongs in it.
        let empty = !text.is_empty() && std::fs::metadata(&target).is_ok_and(|file| file.is_file() && file.len() == 0);
        let open = if empty { std::fs::File::options().write(true).open(&target) } else { std::fs::File::create_new(&target) };
        let made = open.and_then(|mut file| {
            use std::io::Write as _;
            file.write_all(whole.as_bytes())
        });
        let there = |created: bool| json!({"path": target.display().to_string(), "created": created});
        match made {
            // An AI that is not told so writes the text a second time.
            Ok(()) => Ok(HandlerOutput::with_data(
                if text.is_empty() {
                    format!("File made: {}", target.display())
                } else {
                    format!("File made, the text is in it: {}", target.display())
                },
                there(true),
            )),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let same = text.is_empty() || std::fs::read(&target).is_ok_and(|old| old == whole.as_bytes());
                let message = format!("That file is already there: {}", target.display());
                if same && !text.is_empty() {
                    let message = format!("That file is already there, with this text in it: {}", target.display());
                    Ok(HandlerOutput::with_data(message, there(false)))
                } else if same {
                    Ok(HandlerOutput::with_data(message, there(false)))
                } else {
                    // The text was not written, so this is no success.
                    Err(CmdError::with_data("already_exists", message, there(false)))
                }
            }
            Err(e) => Err(CmdError::new("create_failed", format!("The file could not be made: {e}"))),
        }
    }

    /// Text, tables and code. Left out on purpose: what Windows runs
    /// on a double-click (exe, bat, ps1, js, vbs, py, reg, lnk ...).
    const TEXT_FILES: &[&str] = &[
        "txt", "md", "csv", "tsv", "log", "json", "xml", "yaml", "yml", "toml", "html", "htm", "css",
        "svg", "srt", "vtt", "sql", "ts", "tsx", "jsx", "dart", "kt", "java", "c", "h", "cpp", "hpp",
        "cs", "go", "rs", "php", "tex",
    ];
    /// Windows itself makes these with nothing inside.
    const EMPTY_FILES: &[&str] = &["docx", "pptx", "bmp"];

    fn ending_of(name: &str) -> Option<String> {
        Path::new(name).extension().map(|end| end.to_string_lossy().to_lowercase())
    }

    /// "Notes" is "Notes.txt", and so is "Plan 1.5".
    fn with_ending(name: &str) -> String {
        let real = ending_of(name)
            .is_some_and(|end| end.chars().all(|c| c.is_ascii_alphanumeric()) && end.chars().any(|c| c.is_ascii_alphabetic()));
        if real { name.to_string() } else { format!("{}.txt", name.trim_end_matches('.')) }
    }

    /// Every part of the name is one Windows accepts, none goes up.
    fn name_can_be_used(name: &str) -> bool {
        // The colon of "D:" stands for a drive, any other is wrong.
        let bytes = name.as_bytes();
        let rest = if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'/' | b'\\') { &name[2..] } else { name };
        rest.split(['/', '\\']).filter(|part| !part.is_empty() && *part != "~").all(|part| {
            let stem = part.split('.').next().unwrap_or_default().trim_end().to_uppercase();
            let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
            !device
                && !part.ends_with(['.', ' '])
                && part.chars().count() <= 200
                && !part.contains(['<', '>', ':', '"', '|', '?', '*'])
                && !part.chars().any(char::is_control)
        })
    }

    fn no_folder(raw: &str) -> CmdError {
        CmdError::new("folder_not_found", format!("I found no folder called '{raw}'."))
    }

    /// Where `name` goes: in the folder the user named, else in `usual`.
    fn inside(params: &Map<String, Value>, name: &str, usual: PathBuf) -> Result<PathBuf, CmdError> {
        let path = resolve_user_path(name);
        if PathBuf::from(name).is_absolute() {
            return Ok(path);
        }
        match param_string(params, "parent").filter(|parent| !parent.trim().is_empty()) {
            Some(parent) => {
                let parent = parent.trim();
                let whole = resolve_user_path(parent);
                let folder = find_folder(parent)
                    .or_else(|| PathBuf::from(parent).is_absolute().then_some(whole))
                    .ok_or_else(|| no_folder(parent))?;
                Ok(folder.join(name))
            }
            None if name.contains(['/', '\\']) => Ok(path),
            None => Ok(usual.join(name)),
        }
    }

    /// The folder the user means: a known one, a path, or the nearest
    /// one with this name, first under the user's own folder, then on
    /// every drive of the PC.
    pub fn find_folder(raw: &str) -> Option<PathBuf> {
        let raw = raw.trim().trim_matches('"');
        let there = |path: PathBuf| path.is_dir().then_some(path);
        if let Some(found) = known_folder(raw).or_else(|| there(resolve_user_path(raw))) {
            return Some(found);
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(4);
        let mut names = vec![raw.to_lowercase()];
        // "the Work folder": its name is Work.
        for word in [" folder", " ফোল্ডার"] {
            if let Some(short) = names[0].strip_suffix(word) {
                names.push(short.trim().to_string());
                break;
            }
        }
        if let Some(known) = names.get(1).and_then(|name| known_folder(name)) {
            return Some(known);
        }
        let mut places = vec![home_dir()];
        places.extend(super::drives());
        places.iter().find_map(|place| names.iter().find_map(|name| nearest_folder(place, name, end)))
    }

    /// Looks level by level, four levels deep, so the nearest wins.
    /// A name in parts ("Work/Bills") has to end the whole path.
    pub fn nearest_folder(place: &Path, name: &str, end: std::time::Instant) -> Option<PathBuf> {
        let parts: Vec<&str> = name.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
        let (last, before) = parts.split_last()?;
        let mut queue = std::collections::VecDeque::from([(place.to_path_buf(), 0usize)]);
        while let Some((folder, depth)) = queue.pop_front() {
            if std::time::Instant::now() > end {
                return None;
            }
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                // A junction or link may lead round in a circle.
                if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                let here = entry.file_name().to_string_lossy().to_lowercase();
                if here.starts_with(['.', '$'])
                    || matches!(here.as_str(), "appdata" | "node_modules" | "windows" | "programdata" | "system volume information")
                {
                    continue;
                }
                let path = entry.path();
                let mut above = folder.iter().rev().map(|part| part.to_string_lossy().to_lowercase());
                if here == **last && before.iter().rev().all(|part| above.next().is_some_and(|name| name == **part)) {
                    return Some(path);
                }
                if depth < 3 {
                    queue.push_back((path, depth + 1));
                }
            }
        }
        None
    }

    pub fn rename_path(params: &Map<String, Value>) -> CmdResult {
        let path = require_string(params, "path", "The file or folder")?;
        let new_name = require_string(params, "newName", "The new name")?;
        if new_name.contains(['/', '\\']) || new_name == "." || new_name == ".." {
            return Err(CmdError::new("bad_name", "Give only the new name, not a path."));
        }
        let source = resolve_user_path(&path);
        if !source.exists() {
            return Err(CmdError::new("not_found", format!("I could not find '{path}'.")));
        }
        let target = source.with_file_name(&new_name);
        if target.exists() {
            return Err(CmdError::new("already_exists", format!("Something called '{new_name}' is already there.")));
        }
        std::fs::rename(&source, &target)
            .map_err(|e| CmdError::new("rename_failed", format!("The name could not be changed: {e}")))?;
        Ok(HandlerOutput::with_data(
            format!("Renamed to {new_name}."),
            json!({"from": source.display().to_string(), "to": target.display().to_string()}),
        ))
    }

    pub fn zip_path(params: &Map<String, Value>) -> CmdResult {
        let path = require_string(params, "path", "The file or folder")?;
        let source = resolve_user_path(&path);
        if !source.exists() {
            return Err(CmdError::new("not_found", format!("I could not find '{path}'.")));
        }
        let zip_target = source.with_extension("zip");
        if zip_target.exists() {
            return Err(CmdError::new("already_exists", "A ZIP with this name already exists. Rename it first."));
        }
        #[cfg(windows)]
        {
            // Windows PowerShell can inherit a module path without Compress-Archive.
            // Use the framework directly. Pass literal Unicode paths as data and
            // publish only a completed archive, without replacing a racing writer.
            let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$source = $env:SAYDESK_ZIP_SOURCE
$target = $env:SAYDESK_ZIP_TARGET
function Add-ZipItem($item, $entry) {
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Linked files and folders cannot be archived.'
    }
    if ($item -is [IO.DirectoryInfo]) {
        [void]$zip.CreateEntry($entry + '/')
        foreach ($child in $item.EnumerateFileSystemInfos()) {
            if ($child.Attributes -band [IO.FileAttributes]::Hidden) { continue }
            Add-ZipItem $child ($entry + '/' + $child.Name)
        }
    } else {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $item.FullName, $entry)
    }
}
$item = Get-Item -LiteralPath $source -Force
$temp = [IO.Path]::Combine([IO.Path]::GetDirectoryName($target), [IO.Path]::GetRandomFileName())
$zip = [IO.Compression.ZipFile]::Open($temp, [IO.Compression.ZipArchiveMode]::Create)
try {
    try { Add-ZipItem $item $item.Name } finally { $zip.Dispose() }
    [IO.File]::Move($temp, $target)
} catch {
    [IO.File]::Delete($temp)
    throw
}
"#;
            let status = crate::platform::quiet_command("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .env("SAYDESK_ZIP_SOURCE", &source)
                .env("SAYDESK_ZIP_TARGET", &zip_target)
                .status()
                .map_err(|e| CmdError::new("zip_failed", e.to_string()))?;
            if !status.success() {
                return Err(CmdError::new("zip_failed", "The zip file could not be made."));
            }
        }
        #[cfg(not(windows))]
        {
            // Stored (no compression) ZIP written by hand: enough for
            // tests/dev; Windows uses the framework above.
            write_stored_zip(&source, &zip_target)
                .map_err(|e| CmdError::new("zip_failed", e.to_string()))?;
        }
        let size = std::fs::metadata(&zip_target).map(|m| m.len()).unwrap_or(0);
        Ok(HandlerOutput::with_data(
            format!("Zip file made: {}", zip_target.display()),
            json!({"path": zip_target.display().to_string(), "sizeBytes": size}),
        ))
    }

    #[cfg(not(windows))]
    fn write_stored_zip(source: &Path, target: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        if source.is_dir() {
            collect_files(source, source, &mut files);
        } else {
            files.push((
                source.file_name().unwrap_or_default().to_string_lossy().to_string(),
                source.to_path_buf(),
            ));
        }
        let mut out = std::fs::OpenOptions::new().create_new(true).write(true).open(target)?;
        let mut central: Vec<(String, u32, u32, u32)> = Vec::new(); // name, crc, size, offset
        let mut offset: u32 = 0;
        for (name, path) in &files {
            let data = std::fs::read(path)?;
            let crc = crc32(&data);
            let name_bytes = name.as_bytes();
            let mut header = Vec::new();
            header.extend_from_slice(&0x04034b50u32.to_le_bytes());
            header.extend_from_slice(&20u16.to_le_bytes()); // version
            header.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
            header.extend_from_slice(&0u16.to_le_bytes()); // stored
            header.extend_from_slice(&0u16.to_le_bytes()); // time
            header.extend_from_slice(&0x21u16.to_le_bytes()); // date 1980-01-01
            header.extend_from_slice(&crc.to_le_bytes());
            header.extend_from_slice(&(data.len() as u32).to_le_bytes());
            header.extend_from_slice(&(data.len() as u32).to_le_bytes());
            header.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            header.extend_from_slice(&0u16.to_le_bytes());
            out.write_all(&header)?;
            out.write_all(name_bytes)?;
            out.write_all(&data)?;
            central.push((name.clone(), crc, data.len() as u32, offset));
            offset += (header.len() + name_bytes.len() + data.len()) as u32;
        }
        let central_start = offset;
        for (name, crc, size, local_offset) in &central {
            let name_bytes = name.as_bytes();
            let mut rec = Vec::new();
            rec.extend_from_slice(&0x02014b50u32.to_le_bytes());
            rec.extend_from_slice(&20u16.to_le_bytes());
            rec.extend_from_slice(&20u16.to_le_bytes());
            rec.extend_from_slice(&0x0800u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0x21u16.to_le_bytes());
            rec.extend_from_slice(&crc.to_le_bytes());
            rec.extend_from_slice(&size.to_le_bytes());
            rec.extend_from_slice(&size.to_le_bytes());
            rec.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            rec.extend_from_slice(&[0u8; 12]); // extra/comment/disk/attrs
            rec.extend_from_slice(&local_offset.to_le_bytes());
            out.write_all(&rec)?;
            out.write_all(name_bytes)?;
            offset += (rec.len() + name_bytes.len()) as u32;
        }
        let mut end = Vec::new();
        end.extend_from_slice(&0x06054b50u32.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        end.extend_from_slice(&(central.len() as u16).to_le_bytes());
        end.extend_from_slice(&(central.len() as u16).to_le_bytes());
        end.extend_from_slice(&(offset - central_start).to_le_bytes());
        end.extend_from_slice(&central_start.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        out.write_all(&end)?;
        Ok(())
    }

    #[cfg(not(windows))]
    fn collect_files(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    collect_files(base, &path, out);
                } else if let Ok(rel) = path.strip_prefix(base) {
                    out.push((rel.display().to_string(), path));
                }
            }
        }
    }

    #[cfg(not(windows))]
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    /// Delete contents of the user's own temp dir only; report freed size.
    pub fn empty_temp_files() -> CmdResult {
        let temp = std::env::temp_dir();
        let mut freed: u64 = 0;
        let mut removed: u64 = 0;
        let mut skipped: u64 = 0;
        if let Ok(entries) = std::fs::read_dir(&temp) {
            for entry in entries.flatten() {
                let path = entry.path();
                let size = dir_size(&path);
                let result = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                match result {
                    Ok(()) => { freed += size; removed += 1; }
                    Err(_) => { skipped += 1; }
                }
            }
        }
        let mb = freed as f64 / (1024.0 * 1024.0);
        Ok(HandlerOutput::with_data(
            format!("Temp files cleared: {mb:.1} MB freed ({removed} items removed, {skipped} in use and skipped)."),
            json!({"freedBytes": freed, "removed": removed, "skipped": skipped,
                   "tempDir": temp.display().to_string()}),
        ))
    }

    fn dir_size(path: &Path) -> u64 {
        let Ok(meta) = std::fs::metadata(path) else { return 0 };
        if !meta.is_dir() {
            return meta.len();
        }
        std::fs::read_dir(path)
            .map(|entries| entries.flatten().map(|e| dir_size(&e.path())).sum())
            .unwrap_or(0)
    }

    pub fn resolve_user_path(raw: &str) -> PathBuf {
        let expanded = expand_env(raw);
        if let Some(rest) = expanded.strip_prefix("~/") {
            return home_dir().join(rest);
        }
        let p = PathBuf::from(&expanded);
        if p.is_absolute() {
            p
        } else if let Some(known) = known_folder(&expanded) {
            known
        } else if let Some((known, rest)) = expanded
            // "Documents/Bills": Documents may be in OneDrive.
            .split_once(['/', '\\'])
            .and_then(|(first, rest)| Some((known_folder(first)?, rest)))
        {
            known.join(rest)
        } else {
            home_dir().join(p)
        }
    }

    fn expand_env(raw: &str) -> String {
        let mut out = String::new();
        let mut rest = raw;
        while let Some(start) = rest.find('%') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            if let Some(end) = after.find('%') {
                let name = &after[..end];
                out.push_str(&std::env::var(name).unwrap_or_default());
                rest = &after[end + 1..];
            } else {
                out.push('%');
                rest = after;
                break;
            }
        }
        out.push_str(rest);
        out
    }

    pub fn system_info() -> HandlerOutput {
        let uptime = uptime_seconds();
        let battery = battery_json();
        let disks = disks_json();
        let memory = memory_json();
        let mut message = format!(
            "Your PC has been on for {} hours {} minutes",
            uptime / 3600, (uptime % 3600) / 60
        );
        if let Some(pct) = battery.get("percent").and_then(|v| v.as_i64()) {
            message.push_str(&format!(", battery {pct}%"));
        }
        if let Some(first) = disks.first() {
            if let (Some(name), Some(free)) = (
                first.get("name").and_then(|v| v.as_str()),
                first.get("freeGB").and_then(|v| v.as_f64()),
            ) {
                message.push_str(&format!(", {free:.0} GB free on {name}"));
            }
        }
        HandlerOutput::with_data(message, json!({
            "machineName": machine_name(),
            "userName": std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default(),
            "os": std::env::consts::OS,
            "architecture": std::env::consts::ARCH,
            "processorCount": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
            "uptimeSeconds": uptime,
            "uptime": format!("{} days {} hours {} minutes", uptime / 86400, (uptime % 86400) / 3600, (uptime % 3600) / 60),
            "localTime": now_iso8601(),
            "battery": battery,
            "memory": memory,
            "disks": disks,
            "agentVersion": AGENT_VERSION,
        }))
    }

    pub fn disk_space() -> HandlerOutput {
        let disks = disks_json();
        let message = if disks.is_empty() {
            "Windows gave no disk details.".to_string()
        } else {
            disks.iter().map(|d| {
                format!("{} drive: {:.0} GB free of {:.0} GB",
                    d["name"].as_str().unwrap_or("?"),
                    d["freeGB"].as_f64().unwrap_or(0.0),
                    d["totalGB"].as_f64().unwrap_or(0.0))
            }).collect::<Vec<_>>().join("; ")
        };
        HandlerOutput::with_data(message, json!({"disks": disks}))
    }

    pub fn battery_status() -> HandlerOutput {
        let battery = battery_json();
        let message = match battery.get("percent").and_then(|v| v.as_i64()) {
            Some(pct) => {
                let charging = battery.get("charging").and_then(|v| v.as_bool()).unwrap_or(false);
                if charging {
                    format!("Battery {pct}%, charging")
                } else {
                    format!("Battery {pct}%")
                }
            }
            None => "no battery (desktop PC)".to_string(),
        };
        HandlerOutput::with_data(message, json!({"battery": battery}))
    }

    fn uptime_seconds() -> u64 {
        #[cfg(target_os = "linux")]
        {
            if let Ok(s) = std::fs::read_to_string("/proc/uptime") {
                if let Some(first) = s.split_whitespace().next() {
                    if let Ok(v) = first.parse::<f64>() {
                        return v as u64;
                    }
                }
            }
        }
        0
    }

    fn battery_json() -> Value {
        #[cfg(target_os = "linux")]
        {
            if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
                    if kind.trim() == "Battery" {
                        let percent = std::fs::read_to_string(path.join("capacity"))
                            .ok().and_then(|s| s.trim().parse::<i64>().ok());
                        let status = std::fs::read_to_string(path.join("status")).unwrap_or_default();
                        return json!({
                            "hasBattery": true, "percent": percent,
                            "charging": status.trim() == "Charging",
                            "pluggedIn": status.trim() != "Discharging",
                        });
                    }
                }
            }
        }
        json!({"hasBattery": false, "percent": null, "charging": false, "pluggedIn": true})
    }

    fn memory_json() -> Value {
        #[cfg(target_os = "linux")]
        {
            if let Ok(s) = std::fs::read_to_string("/proc/meminfo") {
                let get = |key: &str| -> Option<f64> {
                    s.lines().find(|l| l.starts_with(key))
                        .and_then(|l| l.split_whitespace().nth(1))
                        .and_then(|v| v.parse::<f64>().ok())
                        .map(|kb| kb / 1024.0 / 1024.0)
                };
                if let (Some(total), Some(avail)) = (get("MemTotal"), get("MemAvailable")) {
                    return json!({
                        "totalGB": total, "availableGB": avail,
                        "usedPercent": if total > 0.0 { (1.0 - avail / total) * 100.0 } else { 0.0 },
                    });
                }
            }
        }
        json!({})
    }

    fn disks_json() -> Vec<Value> {
        // Windows fills real per-drive numbers via PowerShell in
        // platform_windows; here we report the home filesystem on Unix.
        #[cfg(not(windows))]
        {
            if let Ok(out) = std::process::Command::new("df")
                .args(["-k", &home_dir().display().to_string()])
                .output()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(line) = text.lines().nth(1) {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() >= 4 {
                        let total_kb: f64 = cols[1].parse().unwrap_or(0.0);
                        let avail_kb: f64 = cols[3].parse().unwrap_or(0.0);
                        let total_gb = total_kb / 1024.0 / 1024.0;
                        let free_gb = avail_kb / 1024.0 / 1024.0;
                        return vec![json!({
                            "name": cols[0], "totalGB": total_gb, "freeGB": free_gb,
                            "freePercent": if total_gb > 0.0 { free_gb / total_gb * 100.0 } else { 0.0 },
                        })];
                    }
                }
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_apply_full_and_rect() {
        let img = image::RgbImage::from_pixel(100, 80, image::Rgb([200, 200, 200]));
        let bytes = encode_image(&img, "jpeg", 80).unwrap();
        let plan = MaskPlan {
            full_frame: Some(MaskReason::LockScreen),
            rects: vec![],
        };
        let (out, w, h) = apply_mask(&bytes, &plan, "jpeg", 80).unwrap();
        assert_eq!((w, h), (100, 80));
        let decoded = image::load_from_memory(&out).unwrap().to_rgb8();
        let p = decoded.get_pixel(50, 40);
        assert!(p[0] < 60 && p[1] < 60, "masked pixel dark: {p:?}");
    }

    #[test]
    fn mouse_animation_glides_and_lands_on_target() {
        assert!(mouse_animation_points((0, 0), (900, 500), MouseSpeed::Instant).is_empty());
        assert!(mouse_animation_points((10, 10), (11, 10), MouseSpeed::Fast).is_empty());
        let fast = mouse_animation_points((0, 0), (900, 500), MouseSpeed::Fast);
        let slow = mouse_animation_points((0, 0), (900, 500), MouseSpeed::Slow);
        assert_eq!(fast.last(), Some(&(900, 500)));
        assert_eq!(slow.last(), Some(&(900, 500)));
        assert!(slow.len() > fast.len(), "slow glide has more frames");
        // Monotonic travel, no jumps backwards.
        assert!(fast.windows(2).all(|w| w[1].0 >= w[0].0 && w[1].1 >= w[0].1));
        assert_eq!(MouseSpeed::parse("slow"), Some(MouseSpeed::Slow));
        assert_eq!(MouseSpeed::default(), MouseSpeed::Fast);
    }

    #[test]
    fn stub_monitor_rect_and_honest_speech() {
        let platform = StubPlatform;
        assert_eq!(platform.monitor_rect("all"), Some((0, 0, 1920, 1080)));
        assert_eq!(platform.monitor_rect("primary"), Some((0, 0, 1920, 1080)));
        assert_eq!(platform.monitor_rect("0"), Some((0, 0, 1920, 1080)));
        assert_eq!(platform.monitor_rect("3"), None);
        assert!(platform.speak_text("hello").is_err());
        assert_eq!(platform.input_snapshot(), InputSnapshot::default());
    }

    #[test]
    fn a_folder_is_found_by_its_name() {
        let top = std::env::temp_dir().join(format!("saydesk-find-{}", std::process::id()));
        for folder in ["A/Deep/Bills", "B/Work/Bills", "Bills2", "node_modules/Hidden", "A/Notes"] {
            std::fs::create_dir_all(top.join(folder)).unwrap();
        }
        let find = |name: &str| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
            shared::nearest_folder(&top, name, end)
        };
        assert_eq!(find("notes"), Some(top.join("A").join("Notes")));
        assert_eq!(find("work/bills"), Some(top.join("B").join("Work").join("Bills")));
        assert!(find("bills").is_some_and(|path| path.ends_with("Bills")));
        assert_eq!(find("hidden"), None);
        assert_eq!(find("nowhere/bills"), None);
        // The time is up: no answer, and no endless search.
        assert_eq!(shared::nearest_folder(&top, "notes", std::time::Instant::now() - std::time::Duration::from_millis(1)), None);
        let _ = std::fs::remove_dir_all(&top);
    }

    #[tokio::test]
    async fn stub_honest_errors_and_shared_ops() {
        let platform = StubPlatform;
        let err = platform
            .execute("lock", &Map::new(), CancelToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.code, "windows_only");
        let ok = platform
            .execute("system_info", &Map::new(), CancelToken::new())
            .await
            .unwrap();
        assert!(ok.data.is_some());
    }
}
