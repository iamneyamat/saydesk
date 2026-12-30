//! Windows platform implementation. Win32 via the `windows` crate;
//! only brightness, Wi-Fi and the spoken reply still use a short
//! PowerShell helper, each with an honest error when it fails.
//! Pictures of the screen are masked in Rust before they leave the PC.
//!
//! NOTE: compiled for `x86_64-pc-windows-gnu` with `cargo check` on the
//! dev VM (no mingw linker there); runtime behavior needs verification
//! on a real Windows PC — see crate README checklist.

use crate::app_launch::{
    app_paths_registry_keys, apps_folder_target, classify_start_app_id, close_known_matches,
    close_shortcut_names, compact_key, exe_candidate_names, expand_env_vars,
    is_safe_shell_target, normalize_app_name, parse_app_paths_reg_output, parse_start_apps_json,
    parse_where_output, resolve_known_app, shortcut_match_score,
    ResolvedApp, StartApp, StartAppLaunch,
};
use crate::masking::{classify_privacy, CapturePrivacy, ForegroundInfo, MaskPlan, MaskReason, Rect};
use crate::platform::{downscale, finish_picture, home_dir, is_recycle_bin, known_folder,
                      masked_placeholder, mouse_animation_points, shared, BoxFuture,
                      CancelToken, Capture, InputSnapshot, MonitorInfo, MouseSpeed, Platform};
use crate::protocol::*;
use crate::{win_apps, win_sound};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub struct WindowsPlatform;

impl WindowsPlatform {
    pub fn new() -> Self {
        Self
    }
}

/// A helper program that must never flash a console window over what
/// the user is doing (it would also take the keyboard away from it).
fn hidden(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

fn ps(script: &str) -> Result<String, CmdError> {
    let output = hidden("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .output()
        .map_err(|e| CmdError::new("powershell_failed", e.to_string()))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(CmdError::new(
            "powershell_failed",
            String::from_utf8_lossy(&output.stderr).trim().chars().take(300).collect::<String>(),
        ))
    }
}

fn ps_quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn shell_open(target: &str) -> Result<(), CmdError> {
    shell_run(target, None)
}

/// Open an app, a protocol (ms-settings:), a web address, a shortcut
/// or a folder the way a double click does. Asks Windows directly, so
/// an address with "&" in it arrives whole, and a missing target is
/// an error instead of a pop-up.
fn shell_run(target: &str, args: Option<&str>) -> Result<(), CmdError> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file = HSTRING::from(target);
    let args = args.map(HSTRING::from);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let opened = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let opened = ShellExecuteExW(&mut info);
        if com {
            CoUninitialize();
        }
        opened
    };
    opened.map_err(|e| {
        CmdError::new("open_failed", format!("Windows could not open {target}: {}", e.message()))
    })
}

/// Open something and bring its window to the front.
fn open_in_front(
    wanted: impl Fn(&win_apps::AppWindow) -> bool,
    open: impl FnOnce() -> CmdResult,
) -> CmdResult {
    let before = win_apps::app_windows();
    let mut output = open()?;
    if win_apps::follow(&before, wanted, Duration::from_secs(6)).is_none() {
        output.message.push_str(" Its window is not up yet.");
    }
    Ok(output)
}

/// The program that opens web addresses, like "brave".
fn default_browser() -> Option<String> {
    use windows::core::{w, PCWSTR, PWSTR};
    use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE};
    let mut path = [0u16; 520];
    let mut length = path.len() as u32;
    // SAFETY: `length` tells how long `path` is; both outlive the call.
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            w!("https"),
            PCWSTR::null(),
            Some(PWSTR(path.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()
    .ok()?;
    let path = String::from_utf16_lossy(&path[..(length as usize).saturating_sub(1)]);
    Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_lowercase())
}

fn collect_lnk(dir: &std::path::Path, depth: usize, visit: &mut impl FnMut(&std::path::Path)) {
    if depth > 4 {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_lnk(&path, depth + 1, visit);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                visit(&path);
            }
        }
    }
}

impl Platform for WindowsPlatform {
    fn execute<'a>(
        &'a self,
        command: &'a str,
        params: &'a Map<String, Value>,
        cancel: CancelToken,
    ) -> BoxFuture<'a, CmdResult> {
        Box::pin(async move {
            // Blocking OS calls run on a worker thread.
            let command = command.to_string();
            let params = params.clone();
            tokio::task::spawn_blocking(move || execute_blocking(&command, &params, &cancel))
                .await
                .map_err(|e| CmdError::new("internal_error", e.to_string()))?
        })
    }

    fn pc_state(&self) -> PcState {
        match input_desktop_name() {
            Some(name) if name == "Default" => PcState::Awake,
            _ => PcState::Locked,
        }
    }

    fn virtual_screen(&self) -> (i64, i64, i64, i64) {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN) as i64,
                GetSystemMetrics(SM_YVIRTUALSCREEN) as i64,
                GetSystemMetrics(SM_CXVIRTUALSCREEN) as i64,
                GetSystemMetrics(SM_CYVIRTUALSCREEN) as i64,
            )
        }
    }

    fn capture<'a>(
        &'a self,
        monitor: &'a str,
        format: &'a str,
        quality: u8,
        max_width: u32,
        privacy: &'a CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        let monitor = monitor.to_string();
        let format = format.to_string();
        let privacy = privacy.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                capture_blocking(&monitor, &format, quality, max_width, &privacy)
            })
            .await
            .map_err(|e| CmdError::new("capture_failed", e.to_string()))?
        })
    }

    fn glance<'a>(&'a self, monitor: &'a str) -> BoxFuture<'a, Option<image::GrayImage>> {
        let monitor = monitor.to_string();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                crate::win_screen::glance(part_of_screen(&monitor)?).ok()
            })
            .await
            .ok()?
        })
    }

    fn open_video(
        &self,
        wanted: crate::video::VideoWanted,
    ) -> Result<Box<dyn crate::video::ScreenVideo>, CmdError> {
        crate::win_video::open(self.virtual_screen(), wanted)
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        monitors()
    }

    fn foreground_info(&self) -> Option<ForegroundInfo> {
        Some(foreground_info())
    }

    fn input_snapshot(&self) -> InputSnapshot {
        input_snapshot()
    }

    fn copied(&self, seen: Option<u32>) -> Option<(u32, Option<String>)> {
        use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
        // SAFETY: only reads a number.
        let number = unsafe { GetClipboardSequenceNumber() };
        if seen == Some(number) {
            return None;
        }
        match copy_is_private() {
            true => Some((number, None)),
            // Another program holds it: look again next time.
            false => get_clipboard_text().ok().map(|text| (number, text)),
        }
    }

    fn find_element<'a>(
        &'a self,
        target: &'a str,
        near: Option<(i64, i64)>,
    ) -> BoxFuture<'a, Option<crate::elements::Found>> {
        let target = target.to_string();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                // SayDesk's own window may lie over the app.
                let _ = win_apps::give_keys_to_user_app();
                crate::win_elements::find(&target, near)
            })
            .await
            .ok()
            .flatten()
        })
    }

    fn seek_element<'a>(&'a self, target: &'a str) -> BoxFuture<'a, Option<crate::elements::Found>> {
        let target = target.to_string();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::win_elements::seek(&target)).await.ok().flatten()
        })
    }

    fn canvas<'a>(&'a self) -> BoxFuture<'a, Option<((i64, i64, i64, i64), bool)>> {
        Box::pin(async {
            tokio::task::spawn_blocking(|| {
                let _ = win_apps::give_keys_to_user_app();
                crate::win_elements::canvas()
            })
            .await
            .ok()
            .flatten()
        })
    }

    fn draw_strokes<'a>(
        &'a self,
        strokes: &'a [Vec<(i64, i64)>],
        cancel: CancelToken,
    ) -> BoxFuture<'a, Result<(), CmdError>> {
        let strokes = strokes.to_vec();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || draw_strokes(&strokes, &cancel))
                .await
                .map_err(|e| CmdError::new("internal_error", e.to_string()))?
        })
    }

    fn bring_box<'a>(&'a self, into: &'a str) -> BoxFuture<'a, bool> {
        let into = into.to_string();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::win_elements::bring_box(&into))
                .await
                .unwrap_or(false)
        })
    }

    fn press_named<'a>(&'a self, name: &'a str, at: (i64, i64)) -> BoxFuture<'a, bool> {
        let name = name.to_string();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::win_elements::press_named(&name, at))
                .await
                .unwrap_or(false)
        })
    }

    fn element_at<'a>(&'a self, x: i64, y: i64) -> BoxFuture<'a, Option<crate::elements::Found>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::win_elements::name_at(x, y))
                .await
                .ok()
                .flatten()
        })
    }

    fn front_window(&self) -> Option<(i64, String)> {
        let window = win_apps::current_window()?;
        Some((window.id() as i64, window.program))
    }

    fn screen_items<'a>(
        &'a self,
        with_words: bool,
    ) -> BoxFuture<'a, (Vec<crate::elements::ScreenItem>, Vec<String>)> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::win_elements::usable(with_words))
                .await
                .unwrap_or_default()
        })
    }

    fn press_item<'a>(
        &'a self,
        item: &'a crate::elements::ScreenItem,
        quiet: bool,
    ) -> BoxFuture<'a, Result<crate::elements::Pressed, String>> {
        let item = item.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let _ = win_apps::give_keys_to_user_app();
                match quiet {
                    true => crate::win_elements::press(&item),
                    false => crate::win_elements::locate(&item).map(crate::elements::Pressed::NeedsMouse),
                }
            })
            .await
            .unwrap_or_else(|_| Err("The window did not answer. Try again.".into()))
        })
    }

    fn fill_item<'a>(
        &'a self,
        item: &'a crate::elements::ScreenItem,
        fill: &'a crate::platform::FillText,
        mouse: &'a Map<String, Value>,
    ) -> BoxFuture<'a, CmdResult> {
        let (item, fill, mouse) = (item.clone(), fill.clone(), mouse.clone());
        Box::pin(async move {
            tokio::task::spawn_blocking(move || fill_item(&item, &fill, &mouse))
                .await
                .unwrap_or_else(|_| Err(CmdError::new("failed", "The window did not answer. Try again.")))
        })
    }

    fn speak_text(&self, text: &str) -> Result<(), String> {
        speak_text(text)
    }
}

/// The user's own hands right now: cursor position (GetCursorPos),
/// any typing key or mouse button physically down
/// (GetAsyncKeyState high bit). Synthetic agent input also registers
/// while it is down, so callers poll at step boundaries, when the
/// agent's own keys/buttons are already released.
pub fn input_snapshot() -> InputSnapshot {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut point = POINT { x: 0, y: 0 };
    let cursor = unsafe { GetCursorPos(&mut point) }
        .ok()
        .map(|_| (point.x as i64, point.y as i64));
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0;
    // Backspace, Enter, Space, digits, letters, numpad, punctuation.
    // Modifiers alone (Shift/Ctrl/Alt/Win) do not count as typing.
    let typing = [0x08, 0x0D, 0x20]
        .into_iter()
        .chain(0x30..=0x39)
        .chain(0x41..=0x5A)
        .chain(0x60..=0x6F)
        .chain(0xBA..=0xDE)
        .any(down);
    InputSnapshot {
        cursor,
        typing,
        mouse_button_down: down(0x01) || down(0x02) || down(0x04),
    }
}

/// The displays with their places on the desktop. Falls back to one
/// primary display covering everything.
pub fn monitors() -> Vec<MonitorInfo> {
    let found = crate::win_screen::monitors();
    if !found.is_empty() {
        return found;
    }
    vec![MonitorInfo {
        index: 0,
        name: "Primary display".to_string(),
        rect: WindowsPlatform.virtual_screen(),
        primary: true,
    }]
}

/// Speak text aloud with Windows SAPI (System.Speech) in a detached
/// PowerShell helper — no new dependency. The text travels in an
/// environment variable, never interpolated into the script, so
/// quotes/Bangla in the reply cannot break or inject into it. When
/// the text contains Bangla, a bn-BD/bn-IN voice is selected if one
/// is installed; otherwise the default voice speaks it as-is (which
/// may sound wrong — that limit is reported to the user in docs/UI,
/// the text itself is never transliterated or dropped).
pub fn speak_text(text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(());
    }
    // Cap: a voice reply is a sentence or two, not a document.
    let text: String = text.chars().take(600).collect();
    let script = "Add-Type -AssemblyName System.Speech; \
        $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        $t = $env:SAYDESK_TTS_TEXT; \
        if ($t -match '[\\u0980-\\u09FF]') { \
          $v = $s.GetInstalledVoices() | Where-Object { \
            $_.VoiceInfo.Culture.Name -like 'bn-*' } | Select-Object -First 1; \
          if ($v) { $s.SelectVoice($v.VoiceInfo.Name) } \
        }; \
        $s.Rate = 0; $s.Speak($t)";
    hidden("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("SAYDESK_TTS_TEXT", &text)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("voice reply could not start: {e}"))
}

fn execute_blocking(command: &str, params: &Map<String, Value>, cancel: &CancelToken) -> CmdResult {
    match command {
        "open_app" => open_app(params),
        "close_app" => close_app(params),
        "open_folder" => open_in_front(
            |w| w.program.eq_ignore_ascii_case("explorer"),
            || open_folder(params),
        ),
        "open_url" => open_url(params),
        "minimize_window" => resize_window(params, false),
        "maximize_window" => resize_window(params, true),
        "search_file" => shared::search_file(params, cancel),
        "volume" => volume(params),
        "brightness" => brightness(params),
        "media_control" => media_control(params),
        "sleep" => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(700));
                unsafe {
                    let _ = windows::Win32::System::Power::SetSuspendState(false, false, false);
                }
            });
            Ok(HandlerOutput::msg("The PC is going to sleep."))
        }
        "lock" => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(400));
                unsafe {
                    let _ = windows::Win32::System::Shutdown::LockWorkStation();
                }
            });
            Ok(HandlerOutput::msg(
                "Locking the PC. You will need your PIN at the PC to open it again.",
            ))
        }
        "restart_pc" => {
            let _ = hidden("shutdown").args(["/r", "/t", "5"]).spawn();
            Ok(HandlerOutput::msg("PC will restart in 5 seconds."))
        }
        "shutdown_pc" => {
            let _ = hidden("shutdown").args(["/s", "/t", "5"]).spawn();
            Ok(HandlerOutput::msg("PC will shut down in 5 seconds."))
        }
        "unlock_info" => Ok(crate::platform::unlock_info()),
        "clipboard_set" => clipboard_set(params),
        "clipboard_get" => clipboard_get(),
        "system_info" => Ok(system_info_windows()),
        "disk_space" => Ok(disk_space_windows()),
        "battery_status" => Ok(battery_windows()),
        "mouse_move" => {
            let x = params.get("x").and_then(|v| v.as_i64());
            let y = params.get("y").and_then(|v| v.as_i64());
            match (x, y) {
                (Some(x), Some(y)) => {
                    mouse_move_guarded(
                        x,
                        y,
                        mouse_speed_param(params),
                        param_bool(params, "guardUserInput", true),
                    )?;
                    Ok(HandlerOutput::with_data(
                        format!("Mouse moved to {x},{y}."),
                        json!({"x": x, "y": y}),
                    ))
                }
                _ => Err(CmdError::new("missing_param", "Moving the mouse needs an x and a y.")),
            }
        }
        "mouse_click" => mouse_click(params),
        "mouse_scroll" => mouse_scroll(params),
        "type_text" => type_text(params),
        "key_press" => key_press(params),
        "show_desktop" => {
            key_combo(&["win", "d"])?;
            Ok(HandlerOutput::msg("Desktop shown; all windows minimized."))
        }
        "open_task_manager" => {
            open_in_front(
                |w| w.program.eq_ignore_ascii_case("taskmgr"),
                || {
                    shell_open("taskmgr.exe")?;
                    Ok(HandlerOutput::msg("Task Manager opened."))
                },
            )
        }
        "open_settings" => {
            open_in_front(
                |w| win_apps::window_matches("settings", &w.program, &w.title),
                || {
                    shell_open("ms-settings:")?;
                    Ok(HandlerOutput::msg("Windows Settings opened."))
                },
            )
        }
        "empty_recycle_bin" => empty_recycle_bin(),
        "create_folder" => shared::create_folder(params),
        "empty_temp_files" => shared::empty_temp_files(),
        "wifi_status" => wifi_status(),
        "wifi_control" => wifi_control(params),
        "dark_mode" => dark_mode(params),
        "zip_path" => shared::zip_path(params),
        "rename_path" => shared::rename_path(params),
        other => Err(CmdError::new("unknown_command", format!("There is no command called '{other}'."))),
    }
}

/// A launch that did not instantly fail: how it was launched and
/// what target was used, for the result data / debugging.
struct LaunchOk {
    via: &'static str,
    target: String,
}

/// Spawn a GUI program directly and verify it did not die on the
/// spot: after a short grace period a non-zero exit means the
/// launch failed (missing alias stub, broken install) and the
/// caller should try the next route. Still running, or exited 0
/// (single-instance / alias stubs hand off and exit), is success.
/// Dropping the child handle does not kill the app.
fn spawn_and_verify(program: &str, args: &[&str], cwd: Option<&Path>) -> Result<(), String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(dir) = cwd {
        if dir.is_dir() {
            command.current_dir(dir);
        }
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(350));
    match child.try_wait() {
        Ok(Some(status)) if !status.success() => {
            Err(format!("exited immediately with {status}"))
        }
        Ok(_) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Launch a concrete file path: direct spawn for executables
/// (verified), shell for shortcuts/scripts/folders, shell as the
/// fallback when a direct spawn fails.
fn launch_path(path: &Path, via: &'static str) -> Result<LaunchOk, String> {
    let target = path.display().to_string();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if path.is_dir() || matches!(ext.as_str(), "lnk" | "bat" | "cmd" | "url") {
        return shell_open(&target)
            .map(|()| LaunchOk { via, target })
            .map_err(|e| e.message);
    }
    match spawn_and_verify(&target, &[], path.parent()) {
        Ok(()) => Ok(LaunchOk { via, target }),
        Err(spawn_error) => shell_open(&target)
            .map(|()| LaunchOk { via, target: target.clone() })
            .map_err(|e| format!("{spawn_error}; shell: {}", e.message)),
    }
}

/// App Paths registry lookup — the same table `cmd start` consults
/// for `start chrome.exe`, read directly so a hit gives a real
/// path to spawn and verify instead of a blind shell launch.
/// Stale entries whose file is gone are skipped.
fn app_paths_lookup(exe: &str) -> Option<PathBuf> {
    for key in app_paths_registry_keys(exe) {
        let Ok(output) = hidden("reg").args(["query", &key, "/ve"]).output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(raw) = parse_app_paths_reg_output(&text) {
            let expanded = expand_env_vars(raw.trim().trim_matches('"'), |name| {
                std::env::var(name).ok()
            });
            let path = PathBuf::from(expanded);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// `where <candidate>` PATH/PATHEXT probe. Only a path that exists
/// counts (`where` also reports its "could not find" line on
/// stdout in some locales, with a failing exit code).
fn where_lookup(candidate: &str) -> Option<PathBuf> {
    let output = hidden("where").arg(candidate).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let path = PathBuf::from(parse_where_output(&String::from_utf8_lossy(&output.stdout))?);
    path.is_file().then_some(path)
}

/// All Start Menu / Desktop shortcuts as (stem, path), collected
/// once per open_app call and ranked by the pure scorer in
/// `app_launch` (exact > prefix > contains > fuzzy, uninstall and
/// help entries penalized out of contention).
fn collect_shortcuts() -> Vec<(String, PathBuf)> {
    let mut roots = vec![
        home_dir().join("AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs"),
        PathBuf::from("C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs"),
        home_dir().join("Desktop"),
    ];
    if let Ok(public) = std::env::var("PUBLIC") {
        roots.push(PathBuf::from(public).join("Desktop"));
    }
    let mut found = Vec::new();
    for root in roots {
        collect_lnk(&root, 0, &mut |path| {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            if !stem.is_empty() {
                found.push((stem, path.to_path_buf()));
            }
        });
    }
    found
}

/// Best shortcut for any of `queries` scoring at most `max_score`
/// (lower is better; 200 is the penalized-uninstall ceiling).
fn best_shortcut(
    queries: &[&str],
    shortcuts: &[(String, PathBuf)],
    max_score: i64,
) -> Option<PathBuf> {
    let mut best: Option<(i64, usize, PathBuf)> = None;
    for (stem, path) in shortcuts {
        for query in queries {
            if let Some(score) = shortcut_match_score(query, stem) {
                let stem_len = stem.chars().count();
                let better = best
                    .as_ref()
                    .map_or(true, |(s, l, _)| score < *s || (score == *s && stem_len < *l));
                if score <= max_score && better {
                    best = Some((score, stem_len, path.clone()));
                }
            }
        }
    }
    best.map(|(_, _, path)| path)
}

/// `Get-StartApps` entries, fetched at most once per open_app call
/// (PowerShell startup is not free). This is the only enumeration
/// that sees Store/UWP apps with no .lnk and no exe alias.
fn start_apps<'a>(cache: &'a mut Option<Vec<StartApp>>) -> &'a [StartApp] {
    cache.get_or_insert_with(|| {
        ps("Get-StartApps | Select-Object Name,AppID | ConvertTo-Json -Compress")
            .map(|out| parse_start_apps_json(&out))
            .unwrap_or_default()
    })
}

fn best_start_app_for<'a>(
    queries: &[&str],
    apps: &'a [StartApp],
    max_score: i64,
) -> Option<&'a StartApp> {
    let mut best: Option<(i64, &StartApp)> = None;
    for app in apps {
        for query in queries {
            if let Some(score) = shortcut_match_score(query, &app.name) {
                if score <= max_score && best.map_or(true, |(s, _)| score < s) {
                    best = Some((score, app));
                }
            }
        }
    }
    best.map(|(_, app)| app)
}

/// Launch a Store/UWP app through Explorer's AppsFolder. Explorer
/// forwards to the shell and exits; a spawn error or instant
/// non-zero exit is a real failure, anything else is a handoff.
fn launch_uwp(aumid: &str) -> Result<LaunchOk, String> {
    let target = apps_folder_target(aumid);
    spawn_and_verify("explorer.exe", &[&target], None)
        .map(|()| LaunchOk { via: "uwp-appsfolder", target })
}

fn launch_start_app(app: &StartApp) -> Result<LaunchOk, String> {
    match classify_start_app_id(&app.app_id) {
        StartAppLaunch::Path(path) => launch_path(Path::new(&path), "start-apps"),
        StartAppLaunch::AppsFolder(target) => {
            spawn_and_verify("explorer.exe", &[&target], None)
                .map(|()| LaunchOk { via: "start-apps-uwp", target })
        }
    }
}

/// Names worth matching shortcuts / Start-apps against for a known
/// app: canonical plus aliases long enough to be unambiguous
/// (short aliases like "code"/"calc" would match other apps'
/// shortcuts; their canonical names match the real ones).
fn known_app_queries(resolved: &ResolvedApp) -> Vec<&'static str> {
    let mut queries = vec![resolved.app.canonical];
    for alias in resolved.app.aliases {
        if compact_key(alias).chars().count() >= 5 {
            queries.push(alias);
        }
    }
    queries
}

/// Shortcut / Start-apps launch for a known app, if either exists.
/// Returns the launch, or the attempts that failed (empty when
/// neither a shortcut nor a Start-apps entry matched at all).
fn launch_shortcut_or_start_app(
    queries: &[&str],
    shortcuts: &[(String, PathBuf)],
    start_apps_cache: &mut Option<Vec<StartApp>>,
) -> Result<LaunchOk, Vec<String>> {
    let mut attempts = Vec::new();
    if let Some(lnk) = best_shortcut(queries, shortcuts, 199) {
        match shell_open(&lnk.display().to_string()) {
            Ok(()) => {
                return Ok(LaunchOk { via: "shortcut", target: lnk.display().to_string() });
            }
            Err(e) => attempts.push(format!("shortcut {}: {}", lnk.display(), e.message)),
        }
    }
    if let Some(start_app) = best_start_app_for(queries, start_apps(start_apps_cache), 199) {
        let start_app = start_app.clone();
        match launch_start_app(&start_app) {
            Ok(ok) => return Ok(ok),
            Err(e) => attempts.push(format!("start-apps {}: {e}", start_app.name)),
        }
    }
    Err(attempts)
}

/// Try every launch route for a known app, in an order that avoids
/// error dialogs and double launches: a route is only tried after
/// the previous one *failed* (spawn error, instant non-zero exit,
/// or shell refusal). `cmd start <exe>` runs last for GUI apps —
/// it is the route most likely to pop a "cannot find" dialog when
/// the app is missing — but first for console apps, which need it
/// for a visible window.
fn launch_known(
    resolved: &ResolvedApp,
    shortcuts: &[(String, PathBuf)],
    start_apps_cache: &mut Option<Vec<StartApp>>,
) -> Result<LaunchOk, Vec<String>> {
    let app = resolved.app;
    let queries = known_app_queries(resolved);
    let mut attempts: Vec<String> = Vec::new();
    let mut tried_paths: Vec<String> = Vec::new();

    // Teams/WhatsApp protocols report success even when the app is
    // not installed (Windows shows a "get an app" prompt instead),
    // so a real shortcut/Start-apps entry — positive evidence the
    // app exists — goes first for those two. Built-in protocols
    // (Settings/Camera/Photos/Store/Clock) always exist.
    let mut tried_shortcut_start = false;
    if app.protocol.is_some() && matches!(app.canonical, "Microsoft Teams" | "WhatsApp") {
        tried_shortcut_start = true;
        match launch_shortcut_or_start_app(&queries, shortcuts, start_apps_cache) {
            Ok(ok) => return Ok(ok),
            Err(failed) => attempts.extend(failed),
        }
    }

    if let Some(protocol) = app.protocol {
        match shell_open(protocol) {
            Ok(()) => {
                return Ok(LaunchOk { via: "protocol", target: protocol.to_string() });
            }
            Err(e) => attempts.push(format!("protocol {protocol}: {}", e.message)),
        }
    }

    if let Some(exe) = app.exe {
        if app.console {
            match shell_open(exe) {
                Ok(()) => return Ok(LaunchOk { via: "cmd-start", target: exe.to_string() }),
                Err(e) => attempts.push(format!("cmd-start {exe}: {}", e.message)),
            }
        } else {
            // App Paths registry -> real path -> verified spawn.
            if let Some(path) = app_paths_lookup(exe) {
                tried_paths.push(path.display().to_string().to_lowercase());
                match launch_path(&path, "app-paths") {
                    Ok(ok) => return Ok(ok),
                    Err(e) => attempts.push(format!("app-paths {}: {e}", path.display())),
                }
            }
            // Direct spawn of the exe name (System32 / WindowsApps
            // alias / PATH resolution by CreateProcess).
            match spawn_and_verify(exe, &[], None) {
                Ok(()) => return Ok(LaunchOk { via: "direct-exe", target: exe.to_string() }),
                Err(e) => attempts.push(format!("direct-exe {exe}: {e}")),
            }
            // where/PATH probe, with and without the extension.
            let stem = exe.trim_end_matches(".exe").trim_end_matches(".EXE");
            for candidate in [exe, stem] {
                if let Some(path) = where_lookup(candidate) {
                    let key = path.display().to_string().to_lowercase();
                    if tried_paths.contains(&key) {
                        continue;
                    }
                    tried_paths.push(key);
                    match launch_path(&path, "where") {
                        Ok(ok) => return Ok(ok),
                        Err(e) => attempts.push(format!("where {}: {e}", path.display())),
                    }
                }
            }
        }
    }

    // Store/UWP fallback (Win11 Notepad/Calculator/Paint when the
    // exe alias is disabled or missing).
    if let Some(aumid) = app.uwp_aumid {
        match launch_uwp(aumid) {
            Ok(ok) => return Ok(ok),
            Err(e) => attempts.push(format!("uwp {aumid}: {e}")),
        }
    }

    if !tried_shortcut_start {
        match launch_shortcut_or_start_app(&queries, shortcuts, start_apps_cache) {
            Ok(ok) => return Ok(ok),
            Err(failed) => attempts.extend(failed),
        }
    }

    // Last resort for GUI exes: `cmd start` (shell App Paths /
    // protocol resolution we may have missed).
    if let Some(exe) = app.exe {
        if !app.console {
            match shell_open(exe) {
                Ok(()) => return Ok(LaunchOk { via: "cmd-start", target: exe.to_string() }),
                Err(e) => attempts.push(format!("cmd-start {exe}: {}", e.message)),
            }
        }
    }

    Err(attempts)
}

/// Launch routes for a name that is not a known app. Every route
/// needs positive evidence the app exists (a matching shortcut, a
/// registry/PATH hit, a Start-apps entry, a spawnable exe) — there
/// is deliberately no blind `cmd start <raw name>` at the end,
/// which pops a Windows error dialog and can still report success.
fn launch_unknown(
    normalized: &str,
    shortcuts: &[(String, PathBuf)],
    start_apps_cache: &mut Option<Vec<StartApp>>,
) -> Result<LaunchOk, Vec<String>> {
    let mut attempts: Vec<String> = Vec::new();
    let mut tried_paths: Vec<String> = Vec::new();

    if let Some(lnk) = best_shortcut(&[normalized], shortcuts, 199) {
        match shell_open(&lnk.display().to_string()) {
            Ok(()) => {
                return Ok(LaunchOk { via: "shortcut", target: lnk.display().to_string() });
            }
            Err(e) => attempts.push(format!("shortcut {}: {}", lnk.display(), e.message)),
        }
    }

    for exe in exe_candidate_names(normalized) {
        if let Some(path) = app_paths_lookup(&exe) {
            tried_paths.push(path.display().to_string().to_lowercase());
            match launch_path(&path, "app-paths") {
                Ok(ok) => return Ok(ok),
                Err(e) => attempts.push(format!("app-paths {}: {e}", path.display())),
            }
        }
        let stem = exe.trim_end_matches(".exe").to_string();
        for candidate in [exe.as_str(), stem.as_str()] {
            if let Some(path) = where_lookup(candidate) {
                let key = path.display().to_string().to_lowercase();
                if tried_paths.contains(&key) {
                    continue;
                }
                tried_paths.push(key);
                match launch_path(&path, "where") {
                    Ok(ok) => return Ok(ok),
                    Err(e) => attempts.push(format!("where {}: {e}", path.display())),
                }
            }
        }
        match spawn_and_verify(&exe, &[], None) {
            Ok(()) => return Ok(LaunchOk { via: "direct-exe", target: exe }),
            Err(e) => attempts.push(format!("direct-exe {exe}: {e}")),
        }
    }

    if let Some(start_app) = best_start_app_for(&[normalized], start_apps(start_apps_cache), 199) {
        let start_app = start_app.clone();
        match launch_start_app(&start_app) {
            Ok(ok) => return Ok(ok),
            Err(e) => attempts.push(format!("start-apps {}: {e}", start_app.name)),
        }
    }

    Err(attempts)
}

/// Strong full-name shortcut/Start-apps match only (exact, prefix
/// or phrase-contains; score <= 35). Used when a phrase resolved
/// to a known app by its leading words: "Chrome Remote Desktop"
/// must open that app, not Chrome — but "notepad write ..." must
/// not let the Notepad shortcut swallow the suffix silently.
fn launch_strong_full_name(
    normalized: &str,
    shortcuts: &[(String, PathBuf)],
    start_apps_cache: &mut Option<Vec<StartApp>>,
) -> Option<LaunchOk> {
    if let Some(lnk) = best_shortcut(&[normalized], shortcuts, 35) {
        if shell_open(&lnk.display().to_string()).is_ok() {
            return Some(LaunchOk { via: "shortcut", target: lnk.display().to_string() });
        }
    }
    if let Some(start_app) = best_start_app_for(&[normalized], start_apps(start_apps_cache), 35) {
        let start_app = start_app.clone();
        if let Ok(ok) = launch_start_app(&start_app) {
            return Some(ok);
        }
    }
    None
}

fn open_app_output(
    name: &str,
    display: &str,
    resolved: Option<&ResolvedApp>,
    ok: &LaunchOk,
) -> HandlerOutput {
    let mut message = format!("{display} opened.");
    let mut data = json!({
        "name": name,
        "launchedVia": ok.via,
        "target": ok.target,
    });
    if let Some(resolved) = resolved {
        data["resolvedName"] = json!(resolved.app.canonical);
        data["matchedVia"] = json!(resolved.kind.as_str());
        data["matched"] = json!(resolved.matched);
        if let Some(distance) = resolved.distance {
            data["matchDistance"] = json!(distance);
        }
        if let Some(suffix) = &resolved.suffix {
            // Honest about the part opening the app did not do, so
            // the planner/user can follow through ("write ...").
            message.push_str(&format!(" The rest ('{suffix}') is not done yet."));
            data["unhandledSuffix"] = json!(suffix);
        }
    }
    HandlerOutput::with_data(message, data)
}

/// Web address, in the default browser or in the one the user named.
fn open_url(params: &Map<String, Value>) -> CmdResult {
    let used = std::cell::RefCell::new(None::<String>);
    open_in_front(
        |w| match &*used.borrow() {
            Some(program) => w.program.eq_ignore_ascii_case(program),
            None => BROWSERS.contains(&w.program.to_lowercase().as_str()),
        },
        || {
            let (output, program) = open_page(params)?;
            *used.borrow_mut() = program;
            Ok(output)
        },
    )
}

const BROWSERS: [&str; 6] = ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi"];

/// Also tells which program got the address.
fn open_page(params: &Map<String, Value>) -> Result<(HandlerOutput, Option<String>), CmdError> {
    let url = shared::validate_url(params)?;
    let host = crate::platform::host_of(&url).trim_start_matches("www.").to_string();
    if let Some(browser) = param_string(params, "browser") {
        let known = resolve_known_app(&browser).map(|r| r.app);
        let path = known.and_then(|app| app.exe).and_then(app_paths_lookup);
        if let (Some(app), Some(path)) = (known, path) {
            let address = format!("\"{}\"", url.replace('"', "%22"));
            shell_run(&path.display().to_string(), Some(&address))?;
            let program = path.file_stem().map(|s| s.to_string_lossy().to_string());
            return Ok((
                HandlerOutput::with_data(
                    format!("Opened {host} in {}.", app.canonical),
                    json!({"url": url, "browser": app.canonical}),
                ),
                program,
            ));
        }
        shell_open(&url)?;
        return Ok((
            HandlerOutput::with_data(
                format!("I could not find {browser} on this PC, so I opened {host} in your default browser."),
                json!({"url": url}),
            ),
            default_browser(),
        ));
    }
    // The user is in a browser already: the new tab belongs there, not
    // in another one that happens to be the default.
    let here = win_apps::current_window()
        .map(|w| w.program.to_lowercase())
        .filter(|p| BROWSERS.contains(&p.as_str()))
        .and_then(|p| app_paths_lookup(&format!("{p}.exe")).map(|path| (p, path)));
    let address = format!("\"{}\"", url.replace('"', "%22"));
    let program = here
        .filter(|(_, path)| shell_run(&path.display().to_string(), Some(&address)).is_ok())
        .map(|(program, _)| program);
    let program = match program {
        Some(program) => Some(program),
        None => {
            shell_open(&url)?;
            default_browser()
        }
    };
    Ok((HandlerOutput::with_data(format!("Opened {host}."), json!({"url": url})), program))
}

fn target_window(params: &Map<String, Value>) -> Result<win_apps::AppWindow, CmdError> {
    match param_string(params, "name") {
        Some(name) => win_apps::windows_of(&name).into_iter().next().ok_or_else(|| {
            CmdError::new("app_not_running", format!("{name} is not open."))
        }),
        None => win_apps::current_window()
            .ok_or_else(|| CmdError::new("app_not_running", "No app window is open.")),
    }
}

fn resize_window(params: &Map<String, Value>, bigger: bool) -> CmdResult {
    let window = target_window(params)?;
    let label = window.label();
    let done = if bigger { win_apps::maximize(&window) } else { win_apps::minimize(&window) };
    let word = if bigger { "maximized" } else { "minimized" };
    if done {
        Ok(HandlerOutput::msg(format!("{label} {word}.")))
    } else {
        Err(CmdError::new("window_failed", format!("{label} could not be {word}.")))
    }
}

/// Open an app, or go to its window when it is already open and the
/// user asked to switch to it. Says "opened" once its window is there.
fn open_app(params: &Map<String, Value>) -> CmdResult {
    let name = require_string(params, "name", "The app name")?;
    if param_bool(params, "switch", false) {
        if let Some(window) = win_apps::windows_of(&name).first() {
            if win_apps::bring_to_front(window) {
                return Ok(HandlerOutput::with_data(
                    format!("Switched to {}.", window.label()),
                    json!({"name": name, "window": window.title}),
                ));
            }
        }
    }
    if matches!(normalize_app_name(&name).as_str(), "browser" | "ব্রাউজার") {
        let mut page = Map::new();
        page.insert("url".into(), json!("https://www.google.com"));
        let mut output = open_url(&page)?;
        output.message = output.message.replacen("Opened google.com.", "Browser opened.", 1);
        return Ok(output);
    }
    let before = win_apps::app_windows();
    let mut output = launch_app(params)?;
    match win_apps::wait_for_app(&name, &before, Duration::from_secs(8)) {
        Some(window) => {
            if let Some(data) = output.data.as_mut() {
                data["window"] = json!(window.title);
            }
        }
        None => output.message.push_str(" Its window is not up yet."),
    }
    Ok(output)
}

fn launch_app(params: &Map<String, Value>) -> CmdResult {
    let name = require_string(params, "name", "The app name")?;
    let normalized = normalize_app_name(&name);

    // Explicit path: spawn/shell it if it exists, honest error if not.
    let trimmed = name.trim().trim_matches('"');
    if trimmed.contains('\\') || trimmed.contains('/') {
        let path = Path::new(trimmed);
        if path.exists() {
            let ok = launch_path(path, "path").map_err(|e| {
                CmdError::new("open_failed", format!("'{name}' could not be opened: {e}"))
            })?;
            return Ok(open_app_output(&name, trimmed, None, &ok));
        }
        return Err(CmdError::new(
            "app_not_found",
            format!("There is no app or file at '{name}'."),
        ));
    }
    // Explicit protocol ("ms-settings:", "steam:").
    if trimmed.ends_with(':') && trimmed.len() > 2 && is_safe_shell_target(trimmed) {
        shell_open(trimmed)?;
        return Ok(open_app_output(
            &name,
            trimmed,
            None,
            &LaunchOk { via: "protocol", target: trimmed.to_string() },
        ));
    }

    let shortcuts = collect_shortcuts();
    let mut start_apps_cache: Option<Vec<StartApp>> = None;
    let resolved = resolve_known_app(&name);

    if let Some(resolved) = &resolved {
        if resolved.kind.is_phrase() {
            // A longer real app name wins over the known prefix.
            if let Some(ok) =
                launch_strong_full_name(&normalized, &shortcuts, &mut start_apps_cache)
            {
                return Ok(open_app_output(&name, &name, None, &ok));
            }
        }
        return match launch_known(resolved, &shortcuts, &mut start_apps_cache) {
            Ok(ok) => Ok(open_app_output(&name, resolved.app.canonical, Some(resolved), &ok)),
            Err(attempts) => Err(CmdError::with_data(
                "open_failed",
                format!(
                    "{} did not open. It may not be installed on this PC.",
                    resolved.app.canonical
                ),
                json!({
                    "name": name,
                    "resolvedName": resolved.app.canonical,
                    "matchedVia": resolved.kind.as_str(),
                    "attempts": attempts,
                }),
            )),
        };
    }

    match launch_unknown(&normalized, &shortcuts, &mut start_apps_cache) {
        Ok(ok) => Ok(open_app_output(&name, &name, None, &ok)),
        Err(attempts) => {
            // "Did you mean" from every source we probed: known
            // apps, shortcut names, Start-apps names.
            let mut suggestions: Vec<String> = Vec::new();
            let mut push = |candidate: String| {
                if !candidate.eq_ignore_ascii_case(&normalized)
                    && !suggestions.iter().any(|s| s.eq_ignore_ascii_case(&candidate))
                    && suggestions.len() < 5
                {
                    suggestions.push(candidate);
                }
            };
            for candidate in close_known_matches(&name, 5) {
                push(candidate.to_string());
            }
            let stems: Vec<&str> = shortcuts.iter().map(|(stem, _)| stem.as_str()).collect();
            for candidate in close_shortcut_names(&normalized, &stems, 5) {
                push(candidate);
            }
            let start_names: Vec<&str> =
                start_apps(&mut start_apps_cache).iter().map(|a| a.name.as_str()).collect();
            for candidate in close_shortcut_names(&normalized, &start_names, 5) {
                push(candidate);
            }
            let mut message = format!(
                "I found no app called '{name}' on this PC."
            );
            if !suggestions.is_empty() {
                message.push_str(&format!(
                    " Did you mean: {}?",
                    suggestions.join(", ")
                ));
            }
            Err(CmdError::with_data(
                "app_not_found",
                message,
                json!({"name": name, "suggestions": suggestions, "attempts": attempts}),
            ))
        }
    }
}

fn close_app(params: &Map<String, Value>) -> CmdResult {
    let name = require_string(params, "name", "The app name")?;
    let this = matches!(name.to_lowercase().as_str(), "this window" | "this" | "window");
    let windows = if this {
        win_apps::current_window().into_iter().collect()
    } else {
        win_apps::windows_of(&name)
    };
    let Some(first) = windows.first() else {
        return Err(CmdError::new(
            "app_not_running",
            if this { "No app window is open.".to_string() } else { format!("{name} is not open.") },
        ));
    };
    let label = first.label();
    match win_apps::close(&windows) {
        win_apps::Closed::All(count) => Ok(HandlerOutput::with_data(
            if count > 1 { format!("{label} closed ({count} windows).") } else { format!("{label} closed.") },
            json!({"name": name, "windows": count}),
        )),
        win_apps::Closed::StillOpen(window) => Err(CmdError::with_data(
            "still_open",
            format!("{label} is asking something before it closes, usually whether to save your work. Answer it on the PC."),
            json!({"name": name, "window": window.title}),
        )),
    }
}

fn open_folder(params: &Map<String, Value>) -> CmdResult {
    let raw = require_string(params, "path", "The folder name")?;
    if is_recycle_bin(&raw) {
        shell_open("shell:RecycleBinFolder")?;
        return Ok(HandlerOutput::with_data(
            "Recycle Bin opened.",
            json!({"path": "shell:RecycleBinFolder"}),
        ));
    }
    let resolved = if let Some(known) = known_folder(&raw) {
        Some(known)
    } else {
        let candidate = shared::resolve_user_path(&raw);
        if candidate.exists() {
            Some(candidate)
        } else {
            find_folder_bfs(&raw)
        }
    };
    match resolved {
        Some(path) if path.is_dir() => {
            shell_open(&path.display().to_string())?;
            Ok(HandlerOutput::with_data(
                format!("Folder opened: {}", path.display()),
                json!({"path": path.display().to_string()}),
            ))
        }
        Some(path) => {
            // File -> Explorer /select
            let _ = Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
            Ok(HandlerOutput::with_data(
                format!("Folder opened: {}", path.display()),
                json!({"path": path.display().to_string()}),
            ))
        }
        None => Err(CmdError::new(
            "folder_not_found",
            format!("I found no folder called '{raw}'."),
        )),
    }
}

/// BFS under home, depth <=3, exact dir name, skips dot-dirs (v1).
fn find_folder_bfs(name: &str) -> Option<PathBuf> {
    let needle = name.to_lowercase();
    let mut queue = vec![(home_dir(), 0usize)];
    while let Some((dir, depth)) = queue.first().cloned() {
        queue.remove(0);
        if depth > 3 {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let dir_name = entry.file_name().to_string_lossy().to_string();
                if dir_name.starts_with('.') {
                    continue;
                }
                if dir_name.to_lowercase() == needle {
                    return Some(path);
                }
                queue.push((path, depth + 1));
            }
        }
    }
    None
}

// ---- volume / brightness / media -----------------------------------------

fn media_key(vk: u16, presses: usize) {
    for _ in 0..presses {
        send_key(vk, false);
        send_key(vk, true);
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn volume(params: &Map<String, Value>) -> CmdResult {
    let action = param_string(params, "action").unwrap_or_else(|| "get".into()).to_lowercase();
    let amount = param_int(params, "amount", 10).clamp(1, 100);
    let level_param = param_int(params, "level", 50).clamp(0, 100);
    const VK_VOLUME_MUTE: u16 = 0xAD;
    const VK_VOLUME_DOWN: u16 = 0xAE;
    const VK_VOLUME_UP: u16 = 0xAF;

    // Try Core Audio first; media-key fallback for up/down/mute/toggle.
    let state = win_sound::get().ok_or_else(|| {
        CmdError::new("volume_failed", "This PC has no speakers turned on, so there is no volume to change.")
    });
    match action.as_str() {
        "get" => {
            let (level, muted) = state?;
            Ok(HandlerOutput::with_data(
                format!("Volume is {level}%{}.", if muted { " (mute)" } else { "" }),
                json!({"levelPercent": level, "muted": muted}),
            ))
        }
        "set" => {
            let (_, was_muted) = state?;
            let muted = was_muted && level_param == 0;
            let (level, muted) = win_sound::set(level_param, muted).ok_or_else(|| {
                CmdError::new("volume_failed", "The volume could not be changed.")
            })?;
            Ok(HandlerOutput::with_data(
                format!("Volume set to {level}%."),
                json!({"levelPercent": level, "muted": muted}),
            ))
        }
        "up" | "down" | "mute" | "unmute" | "toggle" => {
            if let Ok((level, muted)) = state {
                let (new_level, new_muted, message) = match action.as_str() {
                    "up" => ((level + amount).min(100), false, "Volume up"),
                    "down" => ((level - amount).max(0), muted, "Volume down"),
                    "mute" => (level, true, "Sound off"),
                    "unmute" => (level, false, "Sound on"),
                    _ => (level, !muted, if muted { "Sound on" } else { "Sound off" }),
                };
                let (new_level, new_muted) = win_sound::set(new_level, new_muted)
                    .ok_or_else(|| {
                        CmdError::new("volume_failed", "The volume could not be changed.")
                    })?;
                Ok(HandlerOutput::with_data(
                    format!("{message}, now {new_level}%{}.", if new_muted { " (mute)" } else { "" }),
                    json!({"levelPercent": new_level, "muted": new_muted}),
                ))
            } else {
                // Media-key fallback (~2% per press).
                let presses = ((amount / 2).max(1)) as usize;
                match action.as_str() {
                    "up" => media_key(VK_VOLUME_UP, presses),
                    "down" => media_key(VK_VOLUME_DOWN, presses),
                    _ => media_key(VK_VOLUME_MUTE, 1),
                }
                let message = match action.as_str() {
                    "up" => "Volume up",
                    "down" => "Volume down",
                    _ => "Mute changed",
                };
                Ok(HandlerOutput::with_data(
                    message,
                    json!({"levelPercent": null, "muted": null, "via": "media-key"}),
                ))
            }
        }
        other => Err(CmdError::new(
            "bad_action",
            format!("Volume can go up, down, to a number, mute or unmute. I did not understand '{other}'."),
        )),
    }
}

fn brightness(params: &Map<String, Value>) -> CmdResult {
    let action = param_string(params, "action").unwrap_or_else(|| "get".into()).to_lowercase();
    let amount = param_int(params, "amount", 10).clamp(1, 100);
    let current = ps(
        "(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightness).CurrentBrightness",
    )
    .ok()
    .and_then(|s| s.trim().parse::<i64>().ok());
    let Some(current) = current else {
        return Err(CmdError::new(
            "brightness_failed",
            "Brightness could not be read on this PC (external monitors often do not support it).",
        ));
    };
    let target = match action.as_str() {
        "get" => {
            return Ok(HandlerOutput::with_data(
                format!("Brightness is {current}%."),
                json!({"levelPercent": current}),
            ));
        }
        "up" => (current + amount).min(100),
        "down" => (current - amount).max(0),
        "set" => param_int(params, "level", 50).clamp(0, 100),
        other => {
            return Err(CmdError::new("bad_action", format!("Unknown brightness action '{other}'.")));
        }
    };
    ps(&format!(
        "(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightnessMethods).WmiSetBrightness(1,{target})"
    ))?;
    Ok(HandlerOutput::with_data(
        format!("Brightness set to {target}%."),
        json!({"levelPercent": target}),
    ))
}

fn media_control(params: &Map<String, Value>) -> CmdResult {
    let action = param_string(params, "action").unwrap_or_else(|| "play_pause".into());
    let (vk, message) = match action.as_str() {
        "play_pause" => (0xB3u16, "Play/pause pressed."),
        "next" => (0xB0, "Next track."),
        "previous" => (0xB1, "Previous track."),
        other => return Err(CmdError::new("bad_action", format!("Unknown media action '{other}'."))),
    };
    media_key(vk, 1);
    Ok(HandlerOutput::with_data(message, json!({"action": action})))
}

// ---- clipboard ------------------------------------------------------------

fn clipboard_set(params: &Map<String, Value>) -> CmdResult {
    let text = require_string(params, "text", "The text to copy")?;
    let length = text.chars().count();
    set_clipboard_text(&text)?;
    Ok(HandlerOutput::with_data(
        format!("Copied {length} letters."),
        json!({"length": length}),
    ))
}

fn clipboard_get() -> CmdResult {
    match get_clipboard_text()? {
        Some(text) if !text.is_empty() => Ok(HandlerOutput::with_data(
            "Here is the copied text.",
            json!({"text": text, "length": text.chars().count()}),
        )),
        _ => Ok(HandlerOutput::with_data(
            "Nothing is copied right now.",
            json!({"text": "", "length": 0}),
        )),
    }
}

/// Only one program can hold the clipboard at a time (clipboard
/// history, a browser, Office). They let go within milliseconds, so
/// wait a moment instead of failing the command.
fn open_clipboard() -> Result<(), CmdError> {
    let mut tries = 0;
    loop {
        // SAFETY: closed again by the caller on every path.
        match unsafe { windows::Win32::System::DataExchange::OpenClipboard(None) } {
            Ok(()) => return Ok(()),
            Err(_) if tries < 20 => tries += 1,
            Err(_) => {
                return Err(CmdError::new(
                    "clipboard_failed",
                    "Another program is using the clipboard. Try again.",
                ))
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn set_clipboard_text(text: &str) -> Result<(), CmdError> {
    set_clipboard(text, false)
}

/// `passing`: only borrowed for a moment, so Windows' clipboard history
/// is asked to leave it out.
fn set_clipboard(text: &str, passing: bool) -> Result<(), CmdError> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        open_clipboard()?;
        let result = (|| -> Result<(), CmdError> {
            EmptyClipboard().map_err(|e| CmdError::new("clipboard_failed", e.to_string()))?;
            let handle = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)
                .map_err(|e| CmdError::new("clipboard_failed", e.to_string()))?;
            let ptr = GlobalLock(handle) as *mut u16;
            if ptr.is_null() {
                let _ = GlobalFree(Some(handle));
                return Err(CmdError::new("clipboard_failed", "The clipboard is not answering. Try again."));
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(handle);
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(handle.0)))
                .map_err(|e| CmdError::new("clipboard_failed", e.to_string()))?;
            if passing {
                let mark = windows::core::w!("ExcludeClipboardContentFromMonitorProcessing");
                let format = RegisterClipboardFormatW(mark);
                if let (true, Ok(empty)) = (format != 0, GlobalAlloc(GMEM_MOVEABLE, 4)) {
                    let _ = SetClipboardData(format, Some(HANDLE(empty.0)));
                }
            }
            let _ = HGLOBAL::default();
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Password managers mark what they copy.
fn copy_is_private() -> bool {
    use windows::core::w;
    use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
    // SAFETY: the names are constant strings.
    unsafe {
        [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanUploadToCloudClipboard"),
            w!("CanIncludeInClipboardHistory"),
            w!("Clipboard Viewer Ignore"),
        ]
        .into_iter()
        .any(|name| {
            let format = RegisterClipboardFormatW(name);
            format != 0 && IsClipboardFormatAvailable(format).is_ok()
        })
    }
}

fn get_clipboard_text() -> Result<Option<String>, CmdError> {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            return Ok(None);
        }
        open_clipboard()?;
        let result = (|| -> Result<Option<String>, CmdError> {
            let handle = GetClipboardData(CF_UNICODETEXT)
                .map_err(|e| CmdError::new("clipboard_failed", e.to_string()))?;
            let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
            let size = GlobalSize(hglobal);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return Ok(None);
            }
            let len = (size / 2).min(1_000_000);
            let slice = std::slice::from_raw_parts(ptr, len);
            let end = slice.iter().position(|&c| c == 0).unwrap_or(len);
            let text = String::from_utf16_lossy(&slice[..end]);
            let _ = GlobalUnlock(hglobal);
            Ok(Some(text))
        })();
        let _ = CloseClipboard();
        result
    }
}

// ---- system info ------------------------------------------------------------

fn system_info_windows() -> HandlerOutput {
    let mut output = shared::system_info();
    if let Some(data) = output.data.as_mut().and_then(|d| d.as_object_mut()) {
        if let Some(battery) = battery_json_windows() {
            data.insert("battery".into(), battery);
        }
        if let Some(disks) = disks_json_windows() {
            data.insert("disks".into(), Value::Array(disks));
        }
        if let Some((total, avail)) = memory_gb() {
            data.insert("memory".into(), json!({
                "totalGB": rounded(total), "availableGB": rounded(avail),
                "usedPercent": if total > 0.0 { (1.0 - avail / total) * 100.0 } else { 0.0 },
            }));
        }
        // SAFETY: no arguments.
        let uptime = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
        data.insert("uptimeSeconds".into(), json!(uptime));
        data.insert("uptime".into(), json!(format!(
            "{} days {} hours {} minutes", uptime / 86400, (uptime % 86400) / 3600, (uptime % 3600) / 60
        )));
        output.message = system_info_text(&Value::Object(data.clone()), uptime);
    }
    output
}

/// The same facts in words: voice and the phone only get the sentence.
fn system_info_text(data: &Value, uptime: u64) -> String {
    let mut parts = Vec::new();
    if let Some(percent) = data["battery"]["percent"].as_u64() {
        let how = match (&data["battery"]["charging"], &data["battery"]["pluggedIn"]) {
            (Value::Bool(true), _) => ", charging",
            (_, Value::Bool(true)) => ", plugged in",
            _ => "",
        };
        parts.push(format!("Battery {percent}%{how}."));
    }
    if let (Some(total), Some(free)) =
        (data["memory"]["totalGB"].as_f64(), data["memory"]["availableGB"].as_f64())
    {
        parts.push(format!("Memory: {free:.1} GB free of {total:.1} GB."));
    }
    for disk in data["disks"].as_array().into_iter().flatten() {
        if let (Some(name), Some(free)) = (disk["name"].as_str(), disk["freeGB"].as_f64()) {
            parts.push(format!("{name} {free:.0} GB free."));
        }
    }
    parts.push(format!("On for {} hours {} minutes.", uptime / 3600, (uptime % 3600) / 60));
    parts.join(" ")
}

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

fn rounded(gb: f64) -> f64 {
    (gb * 100.0).round() / 100.0
}

/// (total, free) memory in GB.
fn memory_gb() -> Option<(f64, f64)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `m` has its size set and outlives the call.
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some((m.ullTotalPhys as f64 / GB, m.ullAvailPhys as f64 / GB))
}

fn battery_json_windows() -> Option<Value> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: `power` outlives the call.
    unsafe { GetSystemPowerStatus(&mut power) }.ok()?;
    Some(battery_json(power.ACLineStatus, power.BatteryFlag, power.BatteryLifePercent))
}

/// Windows writes 255 for "unknown" and flag 128 for "no battery".
fn battery_json(plugged: u8, flag: u8, percent: u8) -> Value {
    if flag == 255 || flag & 128 != 0 {
        return json!({"hasBattery": false, "percent": null, "charging": false, "pluggedIn": true});
    }
    json!({
        "hasBattery": true,
        "percent": (percent <= 100).then_some(percent),
        "charging": flag & 8 != 0,
        "pluggedIn": plugged == 1,
    })
}

/// Fixed drives with total and free space, asked from Windows directly.
fn disks_json_windows() -> Option<Vec<Value>> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
    const FIXED: u32 = 3;
    // SAFETY: no arguments.
    let drives = unsafe { GetLogicalDrives() };
    let mut disks = Vec::new();
    for letter in (0..26u8).filter(|i| drives & (1 << i) != 0).map(|i| (b'A' + i) as char) {
        let root = HSTRING::from(format!("{letter}:\\"));
        let (mut total, mut free) = (0u64, 0u64);
        // SAFETY: `root` ends with a zero; the numbers outlive the call.
        let read = unsafe {
            GetDriveTypeW(&root) == FIXED
                && GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)).is_ok()
        };
        if read && total > 0 {
            disks.push(json!({
                "name": format!("{letter}:"),
                "totalGB": rounded(total as f64 / GB),
                "freeGB": rounded(free as f64 / GB),
                "freePercent": free as f64 / total as f64 * 100.0,
            }));
        }
    }
    (!disks.is_empty()).then_some(disks)
}

fn disk_space_windows() -> HandlerOutput {
    match disks_json_windows() {
        Some(disks) if !disks.is_empty() => {
            let message = disks.iter().map(|d| {
                format!("{} drive: {:.0} GB free of {:.0} GB",
                    d["name"].as_str().unwrap_or("?"),
                    d["freeGB"].as_f64().unwrap_or(0.0),
                    d["totalGB"].as_f64().unwrap_or(0.0))
            }).collect::<Vec<_>>().join("; ");
            HandlerOutput::with_data(message, json!({"disks": disks}))
        }
        _ => shared::disk_space(),
    }
}

fn battery_windows() -> HandlerOutput {
    match battery_json_windows() {
        Some(battery) => {
            let message = match battery.get("percent").and_then(|v| v.as_i64()) {
                Some(pct) => {
                    let charging = battery.get("charging").and_then(|v| v.as_bool()).unwrap_or(false);
                    if charging { format!("Battery {pct}%, charging") } else { format!("Battery {pct}%") }
                }
                None => "no battery (desktop PC)".to_string(),
            };
            HandlerOutput::with_data(message, json!({"battery": battery}))
        }
        None => shared::battery_status(),
    }
}

// ---- input ------------------------------------------------------------------

fn send_input(inputs: &[windows::Win32::UI::Input::KeyboardAndMouse::INPUT]) -> Result<(), CmdError> {
    use windows::Win32::UI::Input::KeyboardAndMouse::SendInput;
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<
        windows::Win32::UI::Input::KeyboardAndMouse::INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(CmdError::new(
            "input_failed",
            format!("Windows blocked the mouse or keyboard ({sent} of {}). This happens when the PC is locked or an app runs as administrator.", inputs.len()),
        ));
    }
    Ok(())
}

fn mouse_input(flags: u32, dx: i32, dy: i32, mouse_data: i32)
    -> windows::Win32::UI::Input::KeyboardAndMouse::INPUT
{
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEINPUT, MOUSE_EVENT_FLAGS,
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data as u32,
                dwFlags: MOUSE_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse_move(x: i64, y: i64) -> Result<(), CmdError> {
    mouse_move_animated(x, y, MouseSpeed::Instant)
}

/// Glide the pointer to (x, y) at the chosen speed so the user can
/// follow it. If the user grabs the mouse mid-glide (cursor is far
/// from where the agent last put it), the move aborts with code
/// `user_input` and NO click follows — the user's hand wins.
fn mouse_move_animated(x: i64, y: i64, speed: MouseSpeed) -> Result<(), CmdError> {
    mouse_move_guarded(x, y, speed, true)
}

fn mouse_move_guarded(
    x: i64,
    y: i64,
    speed: MouseSpeed,
    guard_user_input: bool,
) -> Result<(), CmdError> {
    use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
    glide((x, y), speed, guard_user_input, |(px, py)| {
        // SAFETY: plain numbers.
        unsafe { SetCursorPos(px as i32, py as i32) }
            .map_err(|e| CmdError::new("input_failed", e.to_string()))
    })
}

/// The way there, one small step after the other. `step` moves the
/// pointer: with the button held down it has to be [`hand_move`].
fn glide(
    (x, y): (i64, i64),
    speed: MouseSpeed,
    guard_user_input: bool,
    step: impl Fn((i64, i64)) -> Result<(), CmdError>,
) -> Result<(), CmdError> {
    let set = |px: i64, py: i64| step((px, py));
    let Some(from) = input_snapshot().cursor else {
        return set(x, y);
    };
    let points = mouse_animation_points(from, (x, y), speed);
    if points.is_empty() {
        return set(x, y);
    }
    let frame = speed
        .animation_duration((((x - from.0).pow(2) + (y - from.1).pow(2)) as f64).sqrt())
        .checked_div(points.len() as u32)
        .unwrap_or(Duration::from_millis(16))
        .max(Duration::from_millis(8));
    let mut last_set = from;
    for point in points {
        if guard_user_input {
            if let Some(now) = input_snapshot().cursor {
                let drift =
                    ((now.0 - last_set.0).pow(2) + (now.1 - last_set.1).pow(2)) as f64;
                if drift.sqrt() > 28.0 {
                    return Err(CmdError::new(
                        "user_input",
                        "You moved the mouse, so I paused instead of clicking.",
                    ));
                }
            }
        }
        set(point.0, point.1)?;
        last_set = point;
        std::thread::sleep(frame);
    }
    set(x, y)
}

fn mouse_speed_param(params: &Map<String, Value>) -> MouseSpeed {
    param_string(params, "animate")
        .and_then(|v| MouseSpeed::parse(&v))
        .unwrap_or_default()
}

/// SayDesk's own notch lies over the top of the screen, often over
/// browser tabs. A click SayDesk makes there is meant for the app
/// below, so the notch gets a small hole at that point until this is
/// dropped. Only shaped windows of this program are touched: its
/// normal windows stay clickable.
struct ThroughNotch {
    window: windows::Win32::Foundation::HWND,
    shape: windows::Win32::Graphics::Gdi::HRGN,
}

impl ThroughNotch {
    fn here() -> Option<Self> {
        let mut at = windows::Win32::Foundation::POINT::default();
        // SAFETY: `at` outlives the call.
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) }.ok()?;
        Self::at(at)
    }

    fn at(at: windows::Win32::Foundation::POINT) -> Option<Self> {
        use windows::Win32::Graphics::Gdi::{
            CombineRgn, CreateRectRgn, DeleteObject, GetWindowRgn, SetWindowRgn, RGN_COPY,
            RGN_DIFF, RGN_ERROR,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowRect, GetWindowThreadProcessId, WindowFromPoint,
        };
        let mut owner = 0u32;
        let mut frame = windows::Win32::Foundation::RECT::default();
        // SAFETY: every out value outlives its call; each region is
        // either handed to the window or deleted here.
        unsafe {
            let window = WindowFromPoint(at);
            GetWindowThreadProcessId(window, Some(&mut owner));
            if owner != std::process::id() {
                return None;
            }
            let shape = CreateRectRgn(0, 0, 0, 0);
            if GetWindowRgn(window, shape) == RGN_ERROR {
                let _ = DeleteObject(shape.into());
                return None;
            }
            GetWindowRect(window, &mut frame).ok()?;
            let (x, y) = (at.x - frame.left, at.y - frame.top);
            let hole = CreateRectRgn(x - 6, y - 6, x + 7, y + 7);
            let holed = CreateRectRgn(0, 0, 0, 0);
            CombineRgn(Some(holed), Some(shape), None, RGN_COPY);
            CombineRgn(Some(holed), Some(holed), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            SetWindowRgn(window, Some(holed), false);
            Some(Self { window, shape })
        }
    }
}

impl Drop for ThroughNotch {
    fn drop(&mut self) {
        std::thread::sleep(Duration::from_millis(30));
        // SAFETY: the window owns the region from here on.
        unsafe {
            windows::Win32::Graphics::Gdi::SetWindowRgn(self.window, Some(self.shape), true);
        }
    }
}

/// The user may still hold the talk key or the mouse on SayDesk's
/// microphone. With Ctrl down a scroll turns into a zoom, a click opens
/// a new tab and typed letters become shortcuts. So wait until the
/// hands are off. Never release keys held by the user.
fn wait_for_hands() -> Result<(), CmdError> {
    let original = foreground();
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // Shift, Ctrl, Alt, both Windows keys.
    const HELD: [u16; 5] = [0x10, 0x11, 0x12, 0x5B, 0x5C];
    let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0;
    let began = std::time::Instant::now();
    while HELD.into_iter().any(down) || down(0x01) {
        if began.elapsed() > Duration::from_millis(2_500) {
            return Err(CmdError::new("user_input", "Release the mouse and modifier keys to continue."));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    check_foreground(original)
}

fn foreground() -> isize {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize }
}

fn check_foreground(expected: isize) -> Result<(), CmdError> {
    if expected == 0 || foreground() != expected {
        return Err(CmdError::new("user_input", "The active window changed. Check the target before continuing."));
    }
    Ok(())
}

fn mouse_click(params: &Map<String, Value>) -> CmdResult {
    wait_for_hands()?;
    let target_window = foreground();
    let button = param_string(params, "button").unwrap_or_else(|| "left".into());
    let double = param_bool(params, "double", false);
    // Pause-on-input guard: when the caller says where the agent last
    // left the cursor (guardX/guardY), a cursor that has since moved
    // means the user took the mouse — never click over their hand.
    if param_bool(params, "guardUserInput", true) {
        if let (Some(gx), Some(gy)) = (
            params.get("guardX").and_then(|v| v.as_i64()),
            params.get("guardY").and_then(|v| v.as_i64()),
        ) {
            if let Some(now) = input_snapshot().cursor {
                let drift = (((now.0 - gx).pow(2) + (now.1 - gy).pow(2)) as f64).sqrt();
                if drift > 28.0 {
                    return Err(CmdError::new(
                        "user_input",
                        "You moved the mouse, so I paused instead of clicking.",
                    ));
                }
            }
        }
    }
    if let (Some(x), Some(y)) = (
        params.get("x").and_then(|v| v.as_i64()),
        params.get("y").and_then(|v| v.as_i64()),
    ) {
        mouse_move_guarded(
            x,
            y,
            mouse_speed_param(params),
            param_bool(params, "guardUserInput", true),
        )?;
        // The program has to feel the mouse arrive. Paint takes a press
        // without that for nothing, and the first drag was lost.
        hand_move((x - 1, y))?;
        hand_move((x, y))?;
        std::thread::sleep(Duration::from_millis(20));
        if input_snapshot().cursor != Some((x, y)) {
            return Err(CmdError::new("user_input", "The pointer did not reach the target."));
        }
    }
    check_foreground(target_window)?;
    const LEFTDOWN: u32 = 0x0002;
    const LEFTUP: u32 = 0x0004;
    const RIGHTDOWN: u32 = 0x0008;
    const RIGHTUP: u32 = 0x0010;
    const MIDDLEDOWN: u32 = 0x0020;
    const MIDDLEUP: u32 = 0x0040;
    let (down, up) = match button.as_str() {
        "right" => (RIGHTDOWN, RIGHTUP),
        "middle" => (MIDDLEDOWN, MIDDLEUP),
        _ => (LEFTDOWN, LEFTUP),
    };
    let _through = ThroughNotch::here();
    if let (Some(x), Some(y)) = (
        params.get("toX").and_then(|v| v.as_i64()),
        params.get("toY").and_then(|v| v.as_i64()),
    ) {
        send_input(&[mouse_input(down, 0, 0, 0)])?;
        std::thread::sleep(Duration::from_millis(80));
        // A jump is no drag: many editors only follow a moving mouse.
        let speed = match mouse_speed_param(params) {
            MouseSpeed::Instant => MouseSpeed::Fast,
            speed => speed,
        };
        let moved = glide((x, y), speed, param_bool(params, "guardUserInput", true), hand_move);
        std::thread::sleep(Duration::from_millis(80));
        // Never leave the button down, whatever happened on the way.
        send_input(&[mouse_input(up, 0, 0, 0)])?;
        moved?;
        return Ok(HandlerOutput::msg("Dragged."));
    }
    let clicks = if double { 2 } else { 1 };
    for i in 0..clicks {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(60));
        }
        send_input(&[mouse_input(down, 0, 0, 0)])?;
        std::thread::sleep(Duration::from_millis(40));
        send_input(&[mouse_input(up, 0, 0, 0)])?;
    }
    Ok(HandlerOutput::msg(format!(
        "{button} click done{}.",
        if double { " (double)" } else { "" }
    )))
}

/// Move the mouse the way a hand does. `SetCursorPos` only puts the
/// pointer somewhere: Paint then sees the two ends of a line and nothing
/// of the way between.
fn hand_move((x, y): (i64, i64)) -> Result<(), CmdError> {
    const MOVE_ON_ALL_SCREENS: u32 = 0x0001 | 0x4000 | 0x8000;
    let (left, top, width, height) = WindowsPlatform.virtual_screen();
    // Windows counts 65536 steps across the screens and rounds down.
    let step = |at: i64, size: i64| ((at * 65_536 + size - 1) / size.max(1)) as i32;
    send_input(&[mouse_input(MOVE_ON_ALL_SCREENS, step(x - left, width), step(y - top, height), 0)])
}

/// Draw lines with the left button held down. A drawing program reads
/// the mouse about a hundred times a second, so the points are walked in
/// small steps; faster, and a curve turns into corners.
fn draw_strokes(strokes: &[Vec<(i64, i64)>], cancel: &CancelToken) -> Result<(), CmdError> {
    const STEP: f64 = 7.0;
    const PAUSE: Duration = Duration::from_millis(4);
    wait_for_hands()?;
    let window = foreground();
    let go = hand_move;
    // A user who takes the mouse draws a line across everything: stop.
    let taken = |at: (i64, i64)| {
        input_snapshot().cursor.is_some_and(|now| {
            (((now.0 - at.0).pow(2) + (now.1 - at.1).pow(2)) as f64).sqrt() > 40.0
        })
    };
    for stroke in strokes {
        let Some(&first) = stroke.first() else { continue };
        if cancel.cancelled() {
            return Err(CmdError::new("cancelled", "Stopped."));
        }
        check_foreground(window)?;
        go(first)?;
        std::thread::sleep(Duration::from_millis(12));
        send_input(&[mouse_input(0x0002, 0, 0, 0)])?;
        std::thread::sleep(Duration::from_millis(10));
        let follow = || -> Result<(), CmdError> {
            let mut at = first;
            for &next in &stroke[1..] {
                let (dx, dy) = ((next.0 - at.0) as f64, (next.1 - at.1) as f64);
                let parts = (dx.hypot(dy) / STEP).ceil().max(1.0) as i64;
                for part in 1..=parts {
                    let share = part as f64 / parts as f64;
                    let point = (at.0 + (dx * share) as i64, at.1 + (dy * share) as i64);
                    go(point)?;
                    std::thread::sleep(PAUSE);
                    if taken(point) {
                        return Err(CmdError::new("user_input", "You moved the mouse, so I stopped drawing."));
                    }
                }
                at = next;
                if cancel.cancelled() {
                    return Err(CmdError::new("cancelled", "Stopped."));
                }
            }
            // One small move at the same place: some programs only take
            // a line that moved.
            go((at.0 + 1, at.1))
        };
        let drawn = follow();
        std::thread::sleep(Duration::from_millis(10));
        // Never leave the button down, whatever happened on the way.
        send_input(&[mouse_input(0x0004, 0, 0, 0)])?;
        drawn?;
        std::thread::sleep(Duration::from_millis(14));
    }
    Ok(())
}

/// Where a scroll has to happen. The wheel goes to whatever lies under
/// the mouse, and while the user talks that is often SayDesk's own
/// microphone. A mouse that is already over the user's window stays
/// there, so a list or a menu under it can be scrolled too.
fn scroll_point(params: &Map<String, Value>) -> Option<(i64, i64)> {
    if let (Some(x), Some(y)) = (
        params.get("x").and_then(|v| v.as_i64()),
        params.get("y").and_then(|v| v.as_i64()),
    ) {
        return Some((x, y));
    }
    let _ = win_apps::give_keys_to_user_app();
    let (left, top, width, height) = win_apps::current_window()?.rect()?;
    let screen = WindowsPlatform.virtual_screen();
    let (right, bottom) = ((left + width).min(screen.0 + screen.2), (top + height).min(screen.1 + screen.3));
    let (left, top) = (left.max(screen.0), top.max(screen.1));
    let inside = input_snapshot().cursor.filter(|&(x, y)| {
        x > left && x < right && y > top && y < bottom && !crate::win_elements::over_saydesk(x, y)
    });
    if inside.is_some() && param_string(params, "at").as_deref() != Some("center") {
        return None;
    }
    Some(((left + right) / 2, (top + bottom) / 2 + (bottom - top) / 12))
}

fn mouse_scroll(params: &Map<String, Value>) -> CmdResult {
    let amount = param_int(params, "amount", -5).clamp(-100, 100);
    let axis = param_string(params, "axis").unwrap_or_else(|| "vertical".into());
    let horizontal = axis == "horizontal";
    wait_for_hands()?;
    let direction = match (horizontal, amount >= 0) {
        (true, true) => "right",
        (true, false) => "left",
        (false, true) => "up",
        (false, false) => "down",
    };
    let around = || -> Option<image::RgbImage> {
        let (x, y) = input_snapshot().cursor?;
        crate::win_screen::grab((x - 200, y - 150, 400, 300)).ok()
    };
    // Where the mouse is first. A side list that does not scroll says
    // nothing about the page next to it, so then the middle.
    let chosen = params.contains_key("x");
    let mut in_middle = params.clone();
    in_middle.insert("at".into(), json!("center"));
    let mut moved = false;
    for (round, params) in [params, &in_middle].into_iter().enumerate() {
        match scroll_point(params) {
            Some((x, y)) => {
                mouse_move(x, y)?;
                std::thread::sleep(Duration::from_millis(30));
            }
            // Already tried there.
            None if round > 0 => break,
            None => {}
        }
        let before = around();
        if amount != 0 {
            const WHEEL: u32 = 0x0800;
            const HWHEEL: u32 = 0x1000;
            let flag = if horizontal { HWHEEL } else { WHEEL };
            let _through = ThroughNotch::here();
            // One notch after the other, the way a hand turns it: the
            // page glides, and no app drops a giant turn.
            for _ in 0..amount.unsigned_abs() {
                send_input(&[mouse_input(flag, 0, 0, amount.signum() as i32 * 120)])?;
                std::thread::sleep(Duration::from_millis(8));
            }
        }
        moved = before.is_none();
        for _ in 0..6 {
            if moved {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            moved = around() != before;
        }
        if moved || chosen || amount == 0 {
            break;
        }
    }
    // Say so when nothing moved, instead of a hollow "done".
    Ok(HandlerOutput::with_data(
        if moved {
            format!("Scrolled {direction}.")
        } else {
            format!("I scrolled {direction}, but nothing moved. This may be the end of the page.")
        },
        json!({"amount": amount, "axis": axis, "moved": moved}),
    ))
}

fn send_key(vk: u16, key_up: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, VIRTUAL_KEY,
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(if key_up { 0x0002 } else { 0 }),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let _ = send_input(&[input]);
}

fn vk_for(name: &str) -> Option<u16> {
    Some(match name {
        "ctrl" | "control" => 0x11,
        "alt" => 0x12,
        "shift" => 0x10,
        "win" | "windows" | "meta" => 0x5B,
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "tab" => 0x09,
        "space" => 0x20,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "capslock" => 0x14,
        "printscreen" | "prtsc" => 0x2C,
        "menu" | "apps" => 0x5D,
        "comma" => 0xBC,
        "period" => 0xBE,
        "slash" => 0xBF,
        "backslash" => 0xDC,
        "semicolon" => 0xBA,
        "quote" => 0xDE,
        "minus" => 0xBD,
        "equals" => 0xBB,
        _ => {
            if name.len() == 1 {
                let c = name.chars().next().unwrap();
                if c.is_ascii_alphanumeric() {
                    return Some(c.to_ascii_uppercase() as u16);
                }
            }
            if let Some(rest) = name.strip_prefix('f') {
                if let Ok(n) = rest.parse::<u16>() {
                    if (1..=24).contains(&n) {
                        return Some(0x70 + n - 1);
                    }
                }
            }
            return None;
        }
    })
}

fn key_combo(keys: &[&str]) -> Result<(), CmdError> {
    let mut vks = Vec::new();
    for key in keys {
        match vk_for(&key.to_lowercase()) {
            Some(vk) => vks.push(vk),
            None => {
                return Err(CmdError::new(
                    "bad_keys",
                    format!("I do not know the key '{key}'."),
                ))
            }
        }
    }
    for vk in &vks {
        send_key(*vk, false);
    }
    for vk in vks.iter().rev() {
        send_key(*vk, true);
    }
    Ok(())
}

fn key_press(params: &Map<String, Value>) -> CmdResult {
    let keys = require_string(params, "keys", "The key")?;
    let parts: Vec<&str> = keys.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return Err(CmdError::new("bad_keys", "Say which key to press."));
    }
    // Windows' own keys work from anywhere; the rest go to an app.
    let has = |k: &str| parts.iter().any(|p| p.eq_ignore_ascii_case(k));
    if !(has("win") || has("printscreen") || (has("alt") && has("tab"))) {
        win_apps::give_keys_to_user_app().map_err(|m| CmdError::new("no_window", m))?;
    }
    wait_for_hands()?;
    key_combo(&parts)?;
    Ok(HandlerOutput::msg(format!("Pressed {}.", keys.trim())))
}

fn type_text(params: &Map<String, Value>) -> CmdResult {
    // Only spaces is nothing to type, but a space in front of a word is
    // part of what was asked: it keeps two pieces of text apart.
    require_string(params, "text", "The text to type")?;
    let mut text = param_string(params, "text").unwrap_or_default();
    let char_count = text.chars().count();
    let target = win_apps::give_keys_to_user_app().map_err(|m| CmdError::new("no_window", m))?;
    let window = foreground();
    wait_for_hands()?;
    let letters = if char_count == 1 { "1 letter".to_string() } else { format!("{char_count} letters") };
    if param_bool(params, "join", false)
        && crate::elements::needs_space(crate::win_elements::letter_before_cursor(), &text)
    {
        text.insert(0, ' ');
    }
    let done = match &target {
        Some(window) => HandlerOutput::with_data(
            format!("Typed {letters} in {}.", window.label()),
            json!({"window": window.title}),
        ),
        None => HandlerOutput::msg(format!("Typed {letters}.")),
    };
    // One letter goes in as a key. Everything longer is pasted: keys sent
    // in a row are mixed up by some apps (", yes" became ",ssss" in the
    // Windows 11 Notepad).
    check_foreground(window)?;
    let console = target.as_ref().is_some_and(|w| is_console(&w.program));
    // On a button or a bare page the letters go nowhere, or press the
    // page's shortcuts. Say so instead of claiming it was written.
    if !console {
        if let Some(cursor) = crate::win_elements::cursor() {
            if cursor.password {
                return Err(CmdError::new("password_box", "That is a password box. Please type it yourself."));
            }
            if cursor.takes_text == Some(false) {
                return Err(CmdError::new(
                    "no_text_box",
                    "Nothing was written: the cursor is in no text box. Say which box to write in.",
                ));
            }
        }
    }
    if text.chars().count() >= 2 && !console && paste(&text, window) {
        let shown = crate::win_elements::cursor_text();
        if shown.as_deref().is_some_and(|t| t.trim().is_empty()) {
            std::thread::sleep(Duration::from_millis(500));
            if crate::win_elements::cursor_text().is_some_and(|t| t.trim().is_empty()) {
                return Err(CmdError::new("text_not_there", "The text did not arrive. The box is still empty."));
            }
        }
        return Ok(done);
    }
    send_letters(&text, window)?;
    Ok(done)
}

/// One key after the other, for short texts and command windows.
fn send_letters(text: &str, window: isize) -> Result<(), CmdError> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, VIRTUAL_KEY,
    };
    let mut inputs: Vec<INPUT> = Vec::new();
    let mut push = |vk: u16, scan: u16, flags: u32| {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: KEYBD_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    };
    const KEYUP: u32 = 0x0002;
    const UNICODE: u32 = 0x0004;
    for unit in text.encode_utf16() {
        match unit {
            0x000D => {} // \r skipped
            0x000A => { push(0x0D, 0, 0); push(0x0D, 0, KEYUP); }
            0x0009 => { push(0x09, 0, 0); push(0x09, 0, KEYUP); }
            _ => {
                push(0, unit, UNICODE);
                push(0, unit, UNICODE | KEYUP);
            }
        }
    }
    // One letter at a time: an app looks up which letter it was a
    // little after the key came, and by then it must still be that one.
    for letter in inputs.chunks(2) {
        check_foreground(window)?;
        send_input(letter)?;
        std::thread::sleep(Duration::from_millis(12));
    }
    Ok(())
}

/// Click into a box, put the text in, look whether it is there, and
/// only then press Enter. Never writes anywhere else.
fn fill_item(
    item: &crate::elements::ScreenItem,
    fill: &crate::platform::FillText,
    mouse: &Map<String, Value>,
) -> CmdResult {
    use crate::elements::{holds_many_lines, text_arrived, ElementKind};
    let label = item.label();
    if item.password {
        return Err(CmdError::new("password_box", "That is a password box. Please type it yourself."));
    }
    if !matches!(item.kind, ElementKind::Field | ElementKind::Choice) {
        return Err(CmdError::new("not_a_box", format!("\"{label}\" is not a box to write in.")));
    }
    win_apps::give_keys_to_user_app().map_err(|m| CmdError::new("no_window", m))?;
    let mut inside = false;
    // First without the mouse, then with a real click, then once more.
    // An open list only comes with a click.
    for round in usize::from(item.kind == ElementKind::Choice)..3 {
        let not_found = |m| CmdError::new("not_found", m);
        let found = if round == 0 {
            let Some(found) = crate::win_elements::focus(item).map_err(not_found)? else { continue };
            found
        } else {
            let found = crate::win_elements::locate(item).map_err(not_found)?;
            let mut click = mouse.clone();
            if round > 1 {
                // The mouse is where the first click left it.
                click.remove("guardX");
                click.remove("guardY");
            }
            click.insert("x".into(), json!(found.x));
            click.insert("y".into(), json!(found.y));
            mouse_click(&click)?;
            found
        };
        let mut waited = 0;
        while waited < if round == 0 { 300 } else { 700 } {
            std::thread::sleep(Duration::from_millis(60));
            waited += 60;
            let Some(cursor) = crate::win_elements::cursor() else { continue };
            let (x, y, w, h) = cursor.rect;
            let here = (x - 6..=x + w + 6).contains(&found.x) && (y - 6..=y + h + 6).contains(&found.y);
            if cursor.password {
                return Err(CmdError::new("password_box", "That is a password box. Please type it yourself."));
            }
            if here && cursor.takes_text != Some(false) {
                inside = true;
                break;
            }
        }
        if inside || item.kind == ElementKind::Choice {
            break;
        }
    }
    let window = foreground();
    if item.kind == ElementKind::Choice {
        // An open list jumps to what is typed; Enter takes it.
        send_letters(&fill.text, window)?;
        std::thread::sleep(Duration::from_millis(120));
        key_combo(&["enter"])?;
        std::thread::sleep(Duration::from_millis(200));
        return match crate::win_elements::cursor_text() {
            Some(now) if !text_arrived(&fill.text, &now) => Err(CmdError::new(
                "not_chosen",
                format!("\"{label}\" now says \"{}\", not \"{}\". Open it and click the entry.", now.trim(), fill.text),
            )),
            _ => Ok(HandlerOutput::msg(format!("Chose \"{}\" in \"{label}\".", fill.text))),
        };
    }
    if !inside {
        return Err(CmdError::new(
            "no_cursor",
            format!("The cursor did not go into \"{label}\", so nothing was written."),
        ));
    }
    let old = crate::win_elements::cursor_text();
    if text_is(&old, &fill.text) {
        // Already there from a step before: once is enough.
    } else {
        if old.as_deref().is_none_or(|t| !t.trim().is_empty()) {
            if fill.append.unwrap_or_else(|| holds_many_lines(item)) {
                key_combo(&["ctrl", "end"])?;
            } else {
                key_combo(&["ctrl", "a"])?;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        check_foreground(window)?;
        if fill.text.chars().count() < 2 || !paste(&fill.text, window) {
            send_letters(&fill.text, window)?;
        }
        let mut now = None;
        for _ in 0..14 {
            std::thread::sleep(Duration::from_millis(70));
            now = crate::win_elements::cursor_text();
            if now.as_deref().is_none_or(|t| text_arrived(&fill.text, t)) {
                break;
            }
        }
        if let Some(now) = now.filter(|t| !text_arrived(&fill.text, t)) {
            let shown: String = now.trim().chars().take(80).collect();
            return Err(CmdError::new(
                "text_not_there",
                format!("The text did not arrive in \"{label}\". It holds \"{shown}\"."),
            ));
        }
    }
    let mut message = format!("Wrote it in \"{label}\" and checked it is there.");
    if fill.enter {
        check_foreground(window)?;
        key_combo(&["enter"])?;
        message.push_str(" Pressed Enter.");
    }
    Ok(HandlerOutput::msg(message))
}

fn text_is(old: &Option<String>, wanted: &str) -> bool {
    old.as_deref().is_some_and(|t| !t.trim().is_empty() && t.trim() == wanted.trim())
}

/// Black command windows warn about pasted lines, so there it is typed.
use crate::win_apps::is_console;

/// What was copied before SayDesk borrowed the clipboard, and the
/// clipboard's number at that time.
static BORROWED: std::sync::Mutex<Option<(u32, String)>> = std::sync::Mutex::new(None);

/// Put a longer text in at once. Letter by letter, the app's own
/// autocorrect and word suggestions change what was said, and a key the
/// user touches meanwhile lands in the middle. What the user had copied
/// comes back a moment later. False = it did not go in; type it.
fn paste(text: &str, window: isize) -> bool {
    use windows::Win32::System::DataExchange::{
        CountClipboardFormats, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    };
    const TEXT: u32 = 13;
    let number = || unsafe { GetClipboardSequenceNumber() };
    let before = {
        let borrowed = BORROWED.lock().unwrap();
        match borrowed.as_ref() {
            // The text from a moment ago is still SayDesk's own.
            Some((n, old)) if *n == number() => old.clone(),
            _ => {
                // A copied picture or file cannot be put back.
                let plain = unsafe {
                    CountClipboardFormats() == 0 || IsClipboardFormatAvailable(TEXT).is_ok()
                };
                match get_clipboard_text() {
                    Ok(old) if plain => old.unwrap_or_default(),
                    _ => return false,
                }
            }
        }
    };
    let shown = crate::win_elements::focused_text();
    if set_clipboard(text, true).is_err() {
        return false;
    }
    let mine = number();
    *BORROWED.lock().unwrap() = Some((mine, before));
    let sent = check_foreground(window).is_ok() && key_combo(&["ctrl", "v"]).is_ok();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1_500));
        let mut borrowed = BORROWED.lock().unwrap();
        if borrowed.as_ref().is_some_and(|(n, _)| *n == mine) {
            let (_, old) = borrowed.take().unwrap_or_default();
            // Copied something new since? Then that is the user's.
            if number() == mine {
                let _ = set_clipboard(&old, true);
            }
        }
    });
    // A box that tells its text and still has the old one took nothing.
    let Some(shown) = shown else {
        std::thread::sleep(Duration::from_millis(120));
        return sent;
    };
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(60));
        if crate::win_elements::focused_text().is_none_or(|now| now != shown) {
            return sent;
        }
    }
    // A slow application may still process Ctrl+V. Never type the same
    // text a second time on an inconclusive accessibility read.
    sent
}

// ---- housekeeping -------------------------------------------------------------

fn empty_recycle_bin() -> CmdResult {
    // Size first (report), then SHEmptyRecycleBin (no confirmation UI:
    // the phone gate already confirmed).
    let size = ps(
        "$s = (New-Object -ComObject Shell.Application).NameSpace(0xA); \
         $total = 0; foreach ($i in $s.Items()) { $total += $i.Size }; $total",
    )
    .ok()
    .and_then(|s| s.trim().parse::<u64>().ok())
    .unwrap_or(0);
    unsafe {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION,
                                      SHERB_NOPROGRESSUI, SHERB_NOSOUND};
        let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
        SHEmptyRecycleBinW(None, PCWSTR::null(), flags)
            .map_err(|e| CmdError::new("recycle_failed", format!("Recycle Bin could not be emptied: {e}")))?;
    }
    let mb = size as f64 / (1024.0 * 1024.0);
    Ok(HandlerOutput::with_data(
        format!("Recycle Bin emptied ({mb:.1} MB freed)."),
        json!({"freedBytes": size}),
    ))
}

fn wifi_status() -> CmdResult {
    let out = ps("netsh wlan show interfaces")?;
    let connected = out.contains("State") && out.to_lowercase().contains("connected")
        && !out.to_lowercase().contains("disconnected");
    let ssid = out.lines()
        .find(|l| l.trim_start().starts_with("SSID") && !l.contains("BSSID"))
        .and_then(|l| l.split(':').nth(1))
        .map(|s| s.trim().to_string());
    let signal = out.lines()
        .find(|l| l.trim_start().starts_with("Signal"))
        .and_then(|l| l.split(':').nth(1))
        .map(|s| s.trim().to_string());
    let message = if connected {
        format!("Wi-Fi is on and connected{}.",
            ssid.as_ref().map(|s| format!(" to {s}")).unwrap_or_default())
    } else {
        "Wi-Fi is not connected. Check the PC's Wi-Fi switch or network.".to_string()
    };
    Ok(HandlerOutput::with_data(message, json!({
        "connected": connected, "ssid": ssid, "signal": signal,
    })))
}

fn wifi_control(params: &Map<String, Value>) -> CmdResult {
    let action = param_string(params, "action").unwrap_or_else(|| "on".into());
    // netsh interface set needs admin; try it and report honestly.
    let state = if action == "off" { "disabled" } else { "enabled" };
    let iface = ps(
        "(Get-NetAdapter -Physical | Where-Object { $_.InterfaceDescription -match 'Wi-Fi|Wireless|802.11' } | Select-Object -First 1).Name",
    )
    .ok()
    .filter(|s| !s.is_empty());
    let Some(iface) = iface else {
        return Err(CmdError::new(
            "wifi_failed",
            "No Wi-Fi adapter was found on this PC, so Wi-Fi cannot be switched from here.",
        ));
    };
    match ps(&format!(
        "netsh interface set interface name={} admin={state}",
        ps_quoted(&iface)
    )) {
        Ok(_) => Ok(HandlerOutput::with_data(
            format!("Wi-Fi turned {}.", if action == "off" { "off" } else { "on" }),
            json!({"action": action, "interface": iface}),
        )),
        Err(_) => Err(CmdError::new(
            "wifi_failed",
            "Windows would not let the app switch Wi-Fi (it needs administrator permission). \
             Use the Wi-Fi button in Windows quick settings on the PC.",
        )),
    }
}

fn dark_mode(params: &Map<String, Value>) -> CmdResult {
    let action = param_string(params, "action").unwrap_or_else(|| "toggle".into());
    const KEY: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    let current = ps(&format!(
        "(Get-ItemProperty -Path 'Registry::{KEY}' -Name AppsUseLightTheme -ErrorAction SilentlyContinue).AppsUseLightTheme"
    ))
    .ok()
    .and_then(|s| s.trim().parse::<i64>().ok())
    .unwrap_or(1);
    let dark_now = current == 0;
    let dark_target = match action.as_str() {
        "on" => true,
        "off" => false,
        _ => !dark_now,
    };
    let value = if dark_target { 0 } else { 1 };
    ps(&format!(
        "Set-ItemProperty -Path 'Registry::{KEY}' -Name AppsUseLightTheme -Value {value}; \
         Set-ItemProperty -Path 'Registry::{KEY}' -Name SystemUsesLightTheme -Value {value}"
    ))?;
    Ok(HandlerOutput::with_data(
        format!("Dark mode turned {}.", if dark_target { "on" } else { "off" }),
        json!({"darkMode": dark_target}),
    ))
}

// ---- capture + masking facts ---------------------------------------------------

fn input_desktop_name() -> Option<String> {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
    };
    unsafe {
        let desktop = OpenInputDesktop(
            Default::default(),
            false,
            windows::Win32::System::StationsAndDesktops::DESKTOP_ACCESS_FLAGS(0x0001),
        ).ok()?;
        let mut buffer = [0u16; 256];
        let mut needed = 0u32;
        let result = GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(desktop.0),
            UOI_NAME,
            Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
            (buffer.len() * 2) as u32,
            Some(&mut needed),
        );
        let _ = CloseDesktop(desktop);
        result.ok()?;
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }
}

pub(crate) fn foreground_info() -> ForegroundInfo {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextW,
        GetWindowThreadProcessId,
    };
    let mut info = ForegroundInfo {
        input_desktop: input_desktop_name(),
        ..Default::default()
    };
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return info;
        }
        let mut title = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut title);
        if len > 0 {
            info.window_title = String::from_utf16_lossy(&title[..len as usize]);
        }
        let mut class = [0u16; 256];
        let len = GetClassNameW(hwnd, &mut class);
        if len > 0 {
            info.window_class = String::from_utf16_lossy(&class[..len as usize]);
        }
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            info.window_rect = Some(Rect {
                x: rect.left,
                y: rect.top,
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
            });
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            info.process_name = process_name_from_pid(pid);
        }
        info.password_rects = password_field_rects(hwnd);
    }
    info
}

fn process_name_from_pid(pid: u32) -> String {
    win_apps::program_of(pid)
}

/// Native password fields: child windows, class Edit + ES_PASSWORD,
/// visible, valid rect (max 2000 scanned), v1 layer 3.
fn password_field_rects(
    parent: windows::Win32::Foundation::HWND,
) -> Vec<Rect> {
    use std::sync::Mutex;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetClassNameW, GetWindowLongW, GetWindowRect, IsWindowVisible,
        GWL_STYLE,
    };
    struct State {
        rects: Vec<Rect>,
        scanned: usize,
    }
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let state = &mut *(lparam.0 as *mut State);
        state.scanned += 1;
        if state.scanned > 2000 {
            return windows::core::BOOL(0);
        }
        unsafe {
            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut class);
            let class_name = if len > 0 {
                String::from_utf16_lossy(&class[..len as usize])
            } else {
                String::new()
            };
            const ES_PASSWORD: i32 = 0x0020;
            if class_name == "Edit"
                && GetWindowLongW(hwnd, GWL_STYLE) & ES_PASSWORD != 0
                && IsWindowVisible(hwnd).as_bool()
            {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok()
                    && rect.right > rect.left
                    && rect.bottom > rect.top
                {
                    state.rects.push(Rect {
                        x: rect.left,
                        y: rect.top,
                        width: rect.right - rect.left,
                        height: rect.bottom - rect.top,
                    });
                }
            }
        }
        windows::core::BOOL(1)
    }
    let state = Mutex::new(State { rects: Vec::new(), scanned: 0 });
    unsafe {
        let mut guard = state.lock().unwrap();
        let ptr = &mut *guard as *mut State;
        let _ = EnumChildWindows(Some(parent), Some(callback), LPARAM(ptr as isize));
        guard.rects.clone()
    }
}

/// Where the chosen display is. `None` = it is not there any more.
fn part_of_screen(monitor: &str) -> Option<(i64, i64, i64, i64)> {
    let screens = monitors();
    match monitor.trim() {
        "primary" => screens.iter().find(|m| m.primary).or(screens.first()).map(|m| m.rect),
        index if index.parse::<u32>().is_ok() => {
            screens.iter().find(|m| Some(m.index) == index.parse().ok()).map(|m| m.rect)
        }
        _ => Some(WindowsPlatform.virtual_screen()),
    }
}

fn capture_blocking(
    monitor: &str,
    format: &str,
    quality: u8,
    max_width: u32,
    privacy: &CapturePrivacy,
) -> Result<Capture, CmdError> {
    let plan_before = if privacy.active() {
        classify_privacy(&foreground_info(), privacy)
    } else {
        MaskPlan::default()
    };

    let part = part_of_screen(monitor);
    let picture = match part {
        Some(part) => crate::win_screen::grab(part),
        None => Err(CmdError::new("capture_failed", "That display is not connected any more.")),
    };
    let picture = match picture {
        Ok(v) => v,
        Err(e) => {
            if privacy.active() {
                // Privacy check on: capture failure becomes a masked frame.
                let (left, top, vw, vh) = WindowsPlatform.virtual_screen();
                let _ = (left, top);
                let bytes = masked_placeholder(vw as u32, vh as u32, format, quality)?;
                let (bytes, width, height) = downscale(&bytes, format, quality, max_width)?;
                return Ok(Capture {
                    bytes,
                    format: format.to_string(),
                    width,
                    height,
                    masked: true,
                    mask_reason: Some(MaskReason::CaptureFailed),
                });
            }
            return Err(e);
        }
    };

    let mut plan = plan_before;
    if privacy.active() {
        plan.merge(classify_privacy(&foreground_info(), privacy));
    }
    // Mask places are desktop coordinates; the picture starts at the
    // corner of the display it shows.
    let (left, top) = part.map(|p| (p.0 as i32, p.1 as i32)).unwrap_or((0, 0));
    let shifted = MaskPlan {
        full_frame: plan.full_frame,
        rects: plan
            .rects
            .iter()
            .map(|(r, reason)| (Rect { x: r.x - left, y: r.y - top, ..*r }, *reason))
            .collect(),
    };
    let (bytes, width, height) = finish_picture(picture, &shifted, format, quality, max_width)?;
    Ok(Capture {
        bytes,
        format: format.to_string(),
        width,
        height,
        masked: plan.masked(),
        mask_reason: plan.reason(),
    })
}

// ---- autostart + wake timer (GUI helpers) --------------------------------------

/// HKCU Run key autostart. The value name must match the
/// installer's ("SayDesk", installer/SayDesk.iss [Registry]):
/// when they differed, the Settings toggle showed off after an
/// installer autostart, and turning it off left the installer's
/// entry behind so the app still started with Windows.
pub fn set_autostart(enabled: bool, exe_path: &str) -> Result<(), String> {
    const KEY: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    // Clean the pre-rename entry either way, so only one remains.
    let _ = ps(&format!(
        "Remove-ItemProperty -Path 'Registry::{KEY}' -Name RemotePcAgent -ErrorAction SilentlyContinue"
    ));
    if enabled {
        ps(&format!(
            "Set-ItemProperty -Path 'Registry::{KEY}' -Name SayDesk -Value {}",
            ps_quoted(&format!("\"{exe_path}\" --minimized"))
        ))
        .map(|_| ())
        .map_err(|e| e.message)
    } else {
        ps(&format!(
            "Remove-ItemProperty -Path 'Registry::{KEY}' -Name SayDesk -ErrorAction SilentlyContinue"
        ))
        .map(|_| ())
        .map_err(|e| e.message)
    }
}

pub fn autostart_enabled() -> bool {
    ps("(Get-ItemProperty -Path 'Registry::HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name SayDesk -ErrorAction SilentlyContinue).SayDesk")
        .map(|s| !s.is_empty())
        .unwrap_or(false)
}

/// Arm a waitable timer that can wake the PC from Sleep (fResume).
/// Does not change the Windows "Allow wake timers" power setting —
/// if that is off, the PC will not wake (v1 honest limit).
pub struct WakeTimer {
    handle: windows::Win32::Foundation::HANDLE,
}

// HANDLE is a raw pointer wrapper; the timer is used from one task.
unsafe impl Send for WakeTimer {}

impl WakeTimer {
    pub fn arm(due: Duration) -> Result<Self, String> {
        use windows::Win32::System::Threading::{
            CreateWaitableTimerW, SetWaitableTimer,
        };
        unsafe {
            let handle = CreateWaitableTimerW(None, false, None)
                .map_err(|e| format!("CreateWaitableTimer failed: {e}"))?;
            // Negative = relative, in 100 ns units.
            let due_100ns = -((due.as_secs() as i64) * 10_000_000);
            SetWaitableTimer(handle, &due_100ns, 0, None, None, true)
                .map_err(|e| format!("SetWaitableTimer failed: {e}"))?;
            Ok(Self { handle })
        }
    }

    /// Block until the timer fires (call from a worker thread).
    pub fn wait(&self) {
        use windows::Win32::System::Threading::WaitForSingleObject;
        unsafe {
            let _ = WaitForSingleObject(self.handle, u32::MAX);
        }
    }
}

impl Drop for WakeTimer {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// Hold the PC awake during a wake poll; reset after.
pub fn hold_awake(hold: bool) {
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
    };
    unsafe {
        if hold {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        } else {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

#[cfg(test)]
mod notch_click_tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WindowFromPoint, WINDOW_STYLE, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
    };

    /// A real, tiny shaped window for a moment. Nothing is clicked.
    #[test]
    #[ignore = "shows a small window on the real screen"]
    fn a_click_by_saydesk_goes_through_its_own_notch() {
        // SAFETY: the window is made, used and destroyed on this thread.
        unsafe {
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("notch test"),
                WS_POPUP | WS_VISIBLE | WINDOW_STYLE(0x100),
                40,
                0,
                60,
                40,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            SetWindowRgn(window, Some(CreateRectRgn(0, 0, 60, 40)), true);
            let at = POINT { x: 70, y: 20 };
            assert_eq!(WindowFromPoint(at), window);
            {
                let _through = ThroughNotch::at(at).expect("a shaped window of ours is in the way");
                assert_ne!(WindowFromPoint(at), window, "the click point is open");
                assert_eq!(WindowFromPoint(POINT { x: 45, y: 5 }), window, "the rest stays");
            }
            assert_eq!(WindowFromPoint(at), window, "whole again");
            // A normal window of ours is not touched.
            SetWindowRgn(window, None, true);
            assert!(ThroughNotch::at(at).is_none());
            let _ = DestroyWindow(window);
        }
    }
}

#[cfg(test)]
mod pc_facts_tests {
    use super::*;

    #[test]
    fn system_info_says_what_it_found() {
        let data = json!({
            "battery": {"percent": 95, "charging": false, "pluggedIn": true},
            "memory": {"totalGB": 7.8, "availableGB": 2.14},
            "disks": [{"name": "C:", "freeGB": 20.4}, {"name": "D:", "freeGB": 300.0}],
        });
        assert_eq!(
            system_info_text(&data, 12 * 3600 + 16 * 60),
            "Battery 95%, plugged in. Memory: 2.1 GB free of 7.8 GB. C: 20 GB free. \
             D: 300 GB free. On for 12 hours 16 minutes."
        );
        let desktop = json!({"battery": {"percent": null, "hasBattery": false}});
        assert_eq!(system_info_text(&desktop, 60), "On for 0 hours 1 minutes.");
    }

    #[test]
    fn battery_answers_are_plain() {
        assert_eq!(battery_json(1, 128, 255)["hasBattery"], false);
        assert_eq!(battery_json(255, 255, 255)["hasBattery"], false);
        let laptop = battery_json(1, 8, 64);
        assert_eq!((laptop["percent"].as_i64(), laptop["charging"].as_bool()), (Some(64), Some(true)));
        assert_eq!(battery_json(0, 1, 255)["percent"], Value::Null);
    }

    #[test]
    fn pc_status_is_quick_and_complete() {
        let started = std::time::Instant::now();
        let info = system_info_windows().data.unwrap();
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        assert!(info["memory"]["totalGB"].as_f64().unwrap() > 0.5);
        assert!(info["disks"].as_array().unwrap().iter().any(|d| d["name"] == "C:"));
        assert!(info["uptimeSeconds"].as_u64().is_some());
        assert!(info["battery"]["hasBattery"].is_boolean());
    }
}
