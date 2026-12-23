//! Screen recording (`screen_record`): a short MP4 of the whole
//! desktop, saved on the PC itself (Videos, else Desktop).
//!
//! Honest scope: recording uses `ffmpeg`'s Windows `gdigrab`
//! input, so it needs ffmpeg installed on the PC; without it the
//! command says exactly that and how to install it, and records
//! nothing. The file never leaves the PC. Before starting, the
//! foreground window is checked against the never-capture list
//! and the sensitive-screen rules and recording refuses to start
//! on a private screen; ffmpeg captures raw frames after that,
//! so switching to a banking app mid-recording would record it —
//! the start message says so. Maximum 60 seconds; `stop` (or
//! "stop recording") ends it early and keeps the file.

use std::path::{Path, PathBuf};

/// Longest single recording, seconds.
pub const MAX_RECORD_SECONDS: u64 = 60;
/// Length when the user just says "record".
pub const DEFAULT_RECORD_SECONDS: u64 = 5;
/// Capture rate: enough to follow clicks, small files.
pub const RECORD_FPS: u32 = 15;

/// Clamp a requested length into the allowed range.
pub fn clamp_seconds(requested: i64) -> u64 {
    if requested <= 0 {
        DEFAULT_RECORD_SECONDS
    } else {
        (requested as u64).min(MAX_RECORD_SECONDS)
    }
}

/// ffmpeg arguments for one recording. Pure, so the exact
/// command is unit-tested off Windows.
pub fn ffmpeg_args(seconds: u64, out_path: &Path) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "gdigrab".into(),
        "-framerate".into(),
        RECORD_FPS.to_string(),
        "-i".into(),
        "desktop".into(),
        "-t".into(),
        seconds.to_string(),
        "-c:v".into(),
        "libx264".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        out_path.to_string_lossy().to_string(),
    ]
}

/// Find `ffmpeg` on a PATH string. `exists` is injected so the
/// search is testable without touching the real filesystem.
/// Windows PATH entries are `;`-separated, elsewhere `:`.
pub fn find_ffmpeg_in_path(
    path_var: &str,
    windows: bool,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let separator = if windows { ';' } else { ':' };
    let names: &[&str] = if windows {
        &["ffmpeg.exe", "ffmpeg"]
    } else {
        &["ffmpeg"]
    };
    for dir in path_var.split(separator) {
        let dir = dir.trim().trim_matches('"');
        if dir.is_empty() {
            continue;
        }
        for name in names {
            let candidate = Path::new(dir).join(name);
            if exists(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// ffmpeg on this machine's PATH, if installed.
pub fn find_ffmpeg() -> Option<PathBuf> {
    let path_var = std::env::var("PATH").unwrap_or_default();
    find_ffmpeg_in_path(&path_var, cfg!(windows), |p| p.is_file())
}

/// The honest missing-ffmpeg error: names what is missing and
/// the one-line install, records nothing.
pub fn ffmpeg_missing_message() -> String {
    "Screen recording needs ffmpeg, which is not installed on this PC, \
     so nothing was recorded. Install it once (in Windows Terminal: \
     winget install Gyan.FFmpeg), then say \"record 5\" again."
        .to_string()
}

/// Where recordings go: the first existing candidate
/// (Videos, then Desktop, then home), created if needed by
/// the caller. `exists` injected for tests.
pub fn pick_output_dir(
    candidates: &[PathBuf],
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    candidates.iter().find(|dir| exists(dir)).cloned()
}

/// Candidate folders under the user's home, best first.
pub fn output_dir_candidates(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join("Videos"),
        home.join("Desktop"),
        home.to_path_buf(),
    ]
}

/// `saydesk-record-20261220-153045.mp4` from a timestamp string
/// (`YYYYMMDD-HHMMSS`, local time at the call site).
pub fn record_file_name(timestamp: &str) -> String {
    format!("saydesk-record-{timestamp}.mp4")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_are_gdigrab_desktop_capped_and_mp4() {
        let args = ffmpeg_args(5, Path::new(r"C:\Users\me\Videos\saydesk-record-x.mp4"));
        let joined = args.join(" ");
        assert!(joined.contains("-f gdigrab"), "{joined}");
        assert!(joined.contains("-i desktop"), "{joined}");
        assert!(joined.contains("-t 5"), "{joined}");
        assert!(joined.contains("-framerate 15"), "{joined}");
        assert!(args.last().unwrap().ends_with(".mp4"));
        // No shell, no extra inputs: audio is not recorded.
        assert!(!joined.contains("dshow"), "{joined}");
    }

    #[test]
    fn seconds_clamp_to_sixty_with_default() {
        assert_eq!(clamp_seconds(0), DEFAULT_RECORD_SECONDS);
        assert_eq!(clamp_seconds(-3), DEFAULT_RECORD_SECONDS);
        assert_eq!(clamp_seconds(5), 5);
        assert_eq!(clamp_seconds(60), 60);
        assert_eq!(clamp_seconds(600), MAX_RECORD_SECONDS);
    }

    #[test]
    fn ffmpeg_search_uses_path_and_windows_names() {
        let found = find_ffmpeg_in_path(
            r"C:\Windows;C:\tools\bin",
            true,
            |p| p == Path::new(r"C:\tools\bin").join("ffmpeg.exe"),
        );
        assert_eq!(found, Some(Path::new(r"C:\tools\bin").join("ffmpeg.exe")));
        assert_eq!(find_ffmpeg_in_path("/usr/bin:/bin", false, |_| false), None);
        assert_eq!(find_ffmpeg_in_path("", true, |_| true), None);
    }

    #[test]
    fn output_dir_prefers_videos_then_desktop() {
        let home = Path::new("/home/me");
        let candidates = output_dir_candidates(home);
        let picked = pick_output_dir(&candidates, |p| p.ends_with("Desktop"));
        assert_eq!(picked, Some(home.join("Desktop")));
        let picked = pick_output_dir(&candidates, |_| true);
        assert_eq!(picked, Some(home.join("Videos")));
        assert_eq!(pick_output_dir(&candidates, |_| false), None);
        assert_eq!(
            record_file_name("20261220-153045"),
            "saydesk-record-20261220-153045.mp4"
        );
    }

    #[test]
    fn missing_message_names_ffmpeg_and_install() {
        let message = ffmpeg_missing_message();
        assert!(message.contains("ffmpeg"));
        assert!(message.contains("winget install"));
        assert!(message.contains("nothing was recorded"));
    }
}
