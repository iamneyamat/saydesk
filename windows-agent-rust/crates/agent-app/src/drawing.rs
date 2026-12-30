//! Explicit, temporary ink mode. No capture or global mouse hooks.
use super::{providers, ui, AppWindow, Weak};
use std::sync::atomic::{AtomicBool, Ordering};

static OPEN: AtomicBool = AtomicBool::new(false);
pub fn active() -> bool { OPEN.load(Ordering::Acquire) }

pub fn launch(app: &Weak<AppWindow>) {
    if OPEN.swap(true, Ordering::AcqRel) { return; }
    let app = app.clone();
    std::thread::spawn(move || {
        let result = providers::quiet_command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", include_str!("ink.ps1")])
            .env("SAYDESK_INK_OWNER", std::process::id().to_string())
            .env("SAYDESK_INK_LANG", crate::language::current())
            .env_remove("SAYDESK_INK_TEST")
            .status();
        OPEN.store(false, Ordering::Release);
        if !result.is_ok_and(|s| s.success()) {
            ui(&app, |app| {
                let msg = "Screen pen could not start. Check Windows PowerShell and .NET desktop support.";
                app.set_notice(msg.into());
                crate::notch::error(msg);
            });
        }
    });
}
