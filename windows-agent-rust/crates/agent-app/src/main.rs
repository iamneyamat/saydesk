//! SayDesk v2 desktop app.
//! Slint GUI + AI providers + Gemini Live voice, against the thin
//! `adapter::CoreAdapter` trait. Default is the real agent-core
//! adapter; `--mock` runs the standalone demo adapter instead.

// A window program: no black console window opens beside SayDesk (and
// closing that window can no longer close SayDesk).
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod adapter;
mod away;
#[cfg(feature = "core")]
mod ask;
mod cli;
#[cfg(feature = "core")]
mod core_adapter;
mod crash;
mod hotkey;
mod hotkey_hook;
mod instance;
mod jobs;
mod language;
mod live;
mod marks;
mod look;
mod mcp;
mod notch;
mod pointer;
mod prefs;
#[cfg(feature = "core")]
mod shelf;
mod speech;
mod update;
mod drawing;
mod providers;
mod qr;
mod whisper;
mod wizard;

use std::sync::{Arc, Mutex};

use adapter::{grouped_code, BrainUiEvent, CoreAdapter, MockAdapter};
use live::{LiveEvent, LiveSessionHandle, LiveState};
use providers::secret_store::{
    KEY_CLAUDE, KEY_GEMINI, KEY_OPENAI,
};
use prefs::{load as load_pref, save as save_pref};
use providers::SecretStore;
use slint::{ModelRc, SharedString, VecModel, Weak};

slint::include_modules!();

struct AppState {
    adapter: Arc<dyn CoreAdapter>,
    secrets: Arc<dyn SecretStore>,
    live: Mutex<Option<Arc<LiveSessionHandle>>>,
    recording: Mutex<Option<speech::Recording>>,
    transcript: Mutex<Vec<TranscriptItem>>,
    /// Yes/No prompt from the desk live-voice gate (the brain loop's
    /// prompt arrives through the adapter status snapshot instead).
    live_confirm: Mutex<Option<String>>,
    mock: bool,
    /// Live voice waiting on the one-time cloud consent banner.
    pending_live_consent: Mutex<bool>,
    /// Esc x2 stop state: last press (de-dupe) + armed time.
    esc_last: Mutex<Option<std::time::Instant>>,
    esc_armed: Mutex<Option<std::time::Instant>>,
    /// Onboarding wizard flow (see wizard.rs): Next/Back/Skip/
    /// Finish transitions live there, not in the Slint file.
    wizard: Mutex<wizard::WizardFlow>,
}

fn ui<F>(weak: &Weak<AppWindow>, f: F)
where
    F: FnOnce(&AppWindow) + Send + 'static,
{
    let _ = weak.upgrade_in_event_loop(move |app| f(&app));
}

fn notice(weak: &Weak<AppWindow>, msg: String) {
    ui(weak, move |app| app.set_notice(msg.into()));
}

/// The AI works on what lies below: SayDesk's own window goes down before
/// the first look, else "this screen" would be SayDesk and every drawing
/// would lie on it. The bar goes on showing what happens; without the
/// bar the window has to stay.
fn step_aside(w: &Weak<AppWindow>) {
    if float_style() == "Off" || !pointer::own_window_in_front() {
        return;
    }
    ui(w, |app| app.window().set_minimized(true));
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        if !pointer::own_window_in_front() {
            // Windows still draws the window going down.
            std::thread::sleep(std::time::Duration::from_millis(180));
            return;
        }
    }
}

fn fmt_remaining(seconds: u64) -> String {
    let (h, m, sec) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if h > 0 {
        format!("{h} h {m} min left")
    } else if m > 0 {
        format!("{m} min {sec} sec left")
    } else {
        format!("{sec} sec left")
    }
}

/// "Last here today at 14:05" for a time in Unix seconds.
fn last_seen(at: i64) -> String {
    use chrono::TimeZone;
    let now = chrono::Local::now();
    match chrono::Local.timestamp_opt(at, 0).single() {
        Some(t) if t.date_naive() == now.date_naive() => format!("Last here today at {}", t.format("%H:%M")),
        Some(t) => format!("Last here {}", t.format("%d %b, %H:%M")),
        None => String::new(),
    }
}

/// Rows for a list, or None when it already shows exactly these. A new
/// model builds every row again, which every few seconds made the
/// window stutter and took a row away from under the mouse.
fn fresh<T: Clone + PartialEq + 'static>(shown: ModelRc<T>, rows: Vec<T>) -> Option<ModelRc<T>> {
    use slint::Model;
    let same = shown.row_count() == rows.len() && shown.iter().eq(rows.iter().cloned());
    (!same).then(|| ModelRc::new(VecModel::from(rows)))
}

fn activity_rows(items: Vec<adapter::ActivityItem>) -> Vec<ActivityItem> {
    items
        .into_iter()
        .map(|i| ActivityItem {
            time: i.time.into(),
            title: i.title.into(),
            detail: i.detail.into(),
            state: i.state.into(),
        })
        .collect()
}

fn refresh(app: &AppWindow, state: &AppState) {
    let st = state.adapter.status();
    app.set_running(st.running);
    app.set_phone_connected(st.phone_connected);
    app.set_phone_line(
        {
            let base = if st.phone_connected {
                "Phone connected".to_string()
            } else if st.phone_paired {
                "Phone paired, not connected now".into()
            } else {
                "No phone connected yet".into()
            };
            match st.pc_state.as_str() {
                "locked" => format!("{base} \u{2022} PC is locked"),
                "sleeping" => format!("{base} \u{2022} PC is sleeping"),
                _ => base,
            }
        }
        .into(),
    );
    app.set_current_task(st.current_task.unwrap_or_default().into());
    if st.brain_line.is_empty() {
        // Mock mode: no core router, pick from saved providers.
        let brain = providers::planner::pick_brain(&state.secrets);
        app.set_brain_line(brain.name.as_str().into());
        app.set_brain_note(brain.strength_note.into());
        app.set_brain_ready(false);
    } else {
        // Real core: brain line from the same router the loop uses.
        app.set_brain_line(st.brain_line.trim_start_matches("AI: ").into());
        app.set_brain_note(st.brain_note.clone().into());
        // A saved key does not help while private mode keeps every
        // cloud AI out, so the router has the last word.
        let named = !st.brain_line.contains("none connected") && !st.brain_line.contains("private mode");
        app.set_brain_ready(named && (app.get_chatgpt_connected() || app.get_claude_code_found()
            || app.get_gemini_connected() || app.get_claude_key_connected()
            || app.get_openai_connected() || app.get_custom_connected()
            || st.brain_line.contains("Local model")));
    }
    // Confirm banner: brain-loop prompt (adapter) wins, else the
    // desk live-voice gate prompt.
    let confirm = st
        .confirm_prompt
        .clone()
        .or_else(|| state.live_confirm.lock().unwrap().clone())
        .unwrap_or_default();
    app.set_confirm_label(notch::yes_label(&confirm).into());
    app.set_confirm_prompt(confirm.into());
    match &st.loop_progress {
        Some(progress) => {
            app.set_loop_active(progress.state == "working" || progress.state == "waiting_for_answer");
            app.set_loop_goal(progress.goal.clone().into());
            app.set_loop_step(progress.step_text.clone().into());
            app.set_clarify_question(progress.question.clone().unwrap_or_default().into());
        }
        None => {
            app.set_loop_active(false);
            app.set_loop_goal("".into());
            app.set_loop_step("".into());
            app.set_clarify_question("".into());
        }
    }
    // Switched on, but no address yet: stay open so it can be typed.
    if !st.relay_url.is_empty() {
        app.set_relay_wanted(false);
    }
    app.set_relay_on(!st.relay_url.is_empty() || app.get_relay_wanted());
    app.set_relay_connected(st.relay_connected);
    app.set_relay_problem(st.relay_problem.into());
    app.set_pairing_code(grouped_code(&st.pairing_code).into());
    app.set_pc_address(st.local_address.into());
    thread_local! {
        static QR_OF: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    let payload = state.adapter.pairing_payload();
    if QR_OF.with(|of| *of.borrow() != payload) {
        if let Some(img) = qr::qr_image(&payload) {
            app.set_qr_image(img);
            QR_OF.with(|of| *of.borrow_mut() = payload);
        }
    }
    // Brain state shared with the floating bar, usage + timers,
    // and the settings choices (not text fields being typed in).
    {
        let brain = app.global::<BrainUi>();
        brain.set_running(st.brain_running);
        brain.set_paused(st.brain_paused);
        brain.set_paused_reason(st.paused_reason.clone().into());
    }
    app.set_usage_line(
        format!(
            "Today: {} commands, {} live sessions.",
            st.usage_commands, st.usage_live_sessions
        )
        .into(),
    );
    let timers: Vec<TimerItem> = st
        .timers
        .iter()
        .map(|t| TimerItem {
            id: t.id as i32,
            label: t.label.clone().into(),
            remaining: fmt_remaining(t.remaining_seconds).into(),
        })
        .collect();
    if let Some(rows) = fresh(app.get_timers(), timers) {
        app.set_timers(rows);
    }
    {
        let s = state.adapter.settings();
        app.set_set_private_mode(s.private_mode);
        app.set_autonomy_level(s.autonomy_level.into());
        app.set_work_speed(s.work_speed.into());
        app.set_monitor_value(s.monitor.into());
        let monitors: Vec<MonitorItem> = s
            .monitors
            .into_iter()
            .map(|m| MonitorItem {
                value: m.value.into(),
                label: m.label.into(),
            })
            .collect();
        if let Some(rows) = fresh(app.get_monitors(), monitors) {
            app.set_monitors(rows);
        }
        app.set_set_voice_reply(s.voice_reply);
        app.set_set_pause_input(s.pause_on_user_input);
        app.set_set_annotate_only(s.annotate_only);
        app.set_set_dry_run(s.dry_run);
        app.set_set_cloud_consent(s.cloud_screen_consent);
        app.set_set_clipboard_sync(s.clipboard_sync);
        app.set_set_keep_timeline(s.keep_timeline);
    }
    let phones: Vec<PhoneItem> = state
        .adapter
        .phones()
        .into_iter()
        .map(|p| PhoneItem {
            id: p.id.into(),
            name: p.name.into(),
            when: if p.connected { "Connected now".into() } else { last_seen(p.last_seen).into() },
            connected: p.connected,
        })
        .collect();
    if let Some(rows) = fresh(app.get_phones(), phones) {
        app.set_phones(rows);
    }
    if let Some(rows) = fresh(app.get_offers(), state.adapter.offers().into_iter().map(SharedString::from).collect()) {
        app.set_offers(rows);
    }
    if let Some(rows) = fresh(app.get_activity(), activity_rows(state.adapter.activity())) {
        app.set_activity(rows);
    }
    if let Some(rows) = fresh(app.get_history(), activity_rows(state.adapter.history())) {
        app.set_history(rows);
    }
    let perms: Vec<PermissionItem> = state
        .adapter
        .permissions()
        .into_iter()
        .map(|p| PermissionItem {
            id: p.id.into(),
            title: p.title.into(),
            detail: p.detail.into(),
            enabled: p.enabled,
            asks_first: p.asks_first,
        })
        .collect();
    if let Some(rows) = fresh(app.get_permissions(), perms) {
        app.set_permissions(rows);
    }
    let checks: Vec<ChecklistItem> = state
        .adapter
        .checklist()
        .into_iter()
        .map(|c| ChecklistItem {
            id: c.id.into(),
            title: c.title.into(),
            detail: c.detail.into(),
            done: c.done,
        })
        .collect();
    if let Some(rows) = fresh(app.get_checklist(), checks) {
        app.set_checklist(rows);
    }
}

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    #[cfg(windows)]
    let mut cmd = providers::quiet_command("clip");
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = std::process::Command::new("xclip");
        c.args(["-selection", "clipboard"]);
        c
    };
    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "Copy did not work here. The code is on screen.".to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let _ = child.wait();
    Ok(())
}

/// Save-and-check / test flow shared by the three API-key providers.
/// The check is a real tiny call; errors show the real provider message.
fn key_action(
    weak: Weak<AppWindow>,
    state: Arc<AppState>,
    provider: &'static str,
    typed: Option<String>,
) {
    std::thread::spawn(move || {
        let (store_key, test): (&str, fn(&str, &dyn Fn(&str)) -> Result<String, String>) =
            match provider {
                "gemini" => (KEY_GEMINI, providers::test_gemini_key),
                "claude" => (KEY_CLAUDE, providers::test_claude_key),
                _ => (KEY_OPENAI, providers::test_openai_key),
            };
        // `connected` is the green dot (last check passed); `saved`
        // only controls the Remove button, so a failed re-check of a
        // saved key never hides the way to remove it.
        let saved_now = state.secrets.get(store_key).is_some();
        let set_status = move |weak: &Weak<AppWindow>, text: String, connected: bool| {
            ui(weak, move |app| match provider {
                "gemini" => {
                    app.set_gemini_status(text.into());
                    app.set_gemini_connected(connected);
                    app.set_gemini_saved(saved_now || connected);
                }
                "claude" => {
                    app.set_claude_key_status(text.into());
                    app.set_claude_key_connected(connected);
                    app.set_claude_key_saved(saved_now || connected);
                }
                _ => {
                    app.set_openai_status(text.into());
                    app.set_openai_connected(connected);
                    app.set_openai_saved(saved_now || connected);
                }
            });
        };
        let key = match typed {
            Some(k) if !k.trim().is_empty() => k.trim().to_string(),
            _ => match state.secrets.get(store_key) {
                Some(k) => k,
                None => {
                    set_status(
                        &weak,
                        "No key saved yet. Paste a key, then press Save and check.".into(),
                        false,
                    );
                    return;
                }
            },
        };
        let weak2 = weak.clone();
        let on_status = move |msg: &str| {
            let msg = msg.to_string();
            ui(&weak2, move |app| match provider {
                "gemini" => app.set_gemini_status(msg.into()),
                "claude" => app.set_claude_key_status(msg.into()),
                _ => app.set_openai_status(msg.into()),
            });
        };
        match test(&key, &on_status) {
            Ok(msg) => {
                // Only save a typed key after it really works.
                if let Err(e) = state.secrets.set(store_key, &key) {
                    set_status(&weak, format!("{msg} But saving failed: {e}"), false);
                    return;
                }
                set_status(&weak, msg.clone(), true);
                state.adapter.refresh_providers();
                notice(&weak, msg);
                if provider == "gemini" {
                    let state = state.clone();
                    ui(&weak, move |app| speech::offer_gemini(app, &state));
                }
            }
            Err(e) => {
                // Exact provider error in the card + notice + log (already
                // logged inside providers). Key is never in the text.
                set_status(&weak, e.clone(), false);
                notice(&weak, e);
            }
        }
    });
}

/// Desk mode + Live voice page: PC mic -> Gemini Live session
/// (same session engine as phone voice; phone audio can join it).
fn start_live(w: &Weak<AppWindow>, st: &Arc<AppState>) {
    start_live_with(w, st, None);
}

/// `head`: what the user said already, right after "Hey SayDesk".
fn start_live_with(w: &Weak<AppWindow>, st: &Arc<AppState>, mut head: Option<live::Overture>) {
    if st.live.lock().unwrap().is_some() {
        return;
    }
    if drawing::active() { notch::error("Finish drawing before starting voice."); return; }
    if st.recording.lock().unwrap().is_none() { st.adapter.get_ready(); }
    if st.recording.lock().unwrap().is_some() || speech::start(w, st, &mut head) { return; }
    // Private mode: live voice is a cloud session, blocked honestly.
    if st.adapter.settings().private_mode {
        ui(w, |app| {
            let msg = "Private mode is on, so live voice (a cloud AI) is blocked. Built-in commands still work. Turn private mode off in Settings to talk.";
            app.set_live_status(msg.into());
            app.set_notice(msg.into());
            let _ = app.show();
        });
        return;
    }
    // One-time consent before voice/screen first go to the cloud.
    if !st.adapter.settings().cloud_screen_consent {
        *st.pending_live_consent.lock().unwrap() = true;
        ui(w, |app| {
            app.set_consent_needed(true);
            let _ = app.show();
        });
        return;
    }
    let Some(key) = st.secrets.get(KEY_GEMINI).filter(|k| !k.trim().is_empty()) else {
        ui(w, |app| {
            let msg = "Live voice needs a Gemini key. Add one under AI.";
            app.set_live_status(msg.into());
            app.set_notice(msg.into());
            app.set_page(2);
            let _ = app.show();
            notch::error(msg);
        });
        return;
    };
    if let Err(e) = st.adapter.begin_live_session() {
        ui(w, move |app| {
            app.set_live_status(e.clone().into());
            notch::error(&e);
            app.set_notice(e.into());
            let _ = app.show();
        });
        return;
    }
    let quiet = !st.adapter.settings().speak_replies;
    let w2 = w.clone();
    let st2 = st.clone();
    let on_event: live::EventFn = Arc::new(move |event: LiveEvent| {
        let st3 = st2.clone();
        ui(&w2, move |app| match event {
            LiveEvent::State(s) => {
                app.set_live_state(s.label().into());
                app.set_live_on(s != LiveState::Stopped);
                notch::live(s);
                if s == LiveState::Stopped {
                    set_muted(app, false);
                    // In the notch too: most people talk to that one,
                    // and silence there looks like nothing was heard.
                    let status = app.get_live_status();
                    if live::ended_badly(&status) {
                        notch::error(status.as_str());
                        app.set_notice(status);
                        if float_style() == "Off" {
                            let _ = app.show();
                        }
                    } else {
                        // Leave the answer readable for a moment.
                        notch::linger();
                    }
                    app.set_live_level(0.0);
                    app.set_live_time_left("".into());
                    *st3.live.lock().unwrap() = None;
                    refresh(app, &st3);
                }
            }
            LiveEvent::Status(msg) => app.set_live_status(msg.into()),
            LiveEvent::UserText(t) => {
                pointer::clear_caption();
                notch::say(format!("You said: {}", push_transcript(app, &st3, "You", t)));
            }
            LiveEvent::AssistantText(t) => {
                let line = push_transcript(app, &st3, "SayDesk", t);
                if quiet {
                    pointer::caption(&line);
                } else {
                    notch::say(line);
                }
            }
            LiveEvent::ConfirmationNeeded { prompt } => {
                *st3.live_confirm.lock().unwrap() = Some(prompt.clone());
                app.set_confirm_label(notch::yes_label(&prompt).into());
                app.set_confirm_prompt(prompt.into())
            }
            LiveEvent::ConfirmationDone => {
                *st3.live_confirm.lock().unwrap() = None;
                app.set_confirm_prompt("".into())
            }
            LiveEvent::Level(level) => {
                app.set_live_level(level);
                notch::level(level);
            }
            LiveEvent::Ready => {}
            LiveEvent::ReplyAudio(_) => {}
            LiveEvent::Flush => pointer::clear_caption(),
            LiveEvent::TimeLeft(secs) => app.set_live_time_left(
                secs.map_or(String::new(), |s| format!("I stop listening in {s} seconds.")).into(),
            ),
        });
    });
    // Immediate click feedback, before the worker thread connects:
    // the button/state must change on this very click, not after
    // the socket + setup round trip.
    ui(w, |app| {
        pointer::clear_caption();
        app.set_live_on(true);
        notch::live(LiveState::Connecting);
        app.set_live_state("Connecting".into());
        app.set_live_status("Connecting to Gemini Live...".into());
    });
    let handle = live::start_session(
        key,
        st.adapter.clone(),
        cfg!(windows), // PC mic on Windows; phone audio elsewhere
        quiet,
        head,
        on_event,
    );
    *st.live.lock().unwrap() = Some(handle);
}

/// Mute the user's voice, or hear it again. A new talk always begins
/// unmuted.
fn set_muted(app: &AppWindow, on: bool) {
    live::audio::set_muted(on);
    app.set_live_muted(on);
}

/// "SayDesk stop" and "SayDesk on": the windows go and come back. Asked
/// from any thread; answers what to tell the user.
fn power_sink(
    w: Weak<AppWindow>,
    st: std::sync::Weak<AppState>,
    bar: Option<Weak<FloatingBar>>,
) -> agent_core::dispatcher::PowerSink {
    Arc::new(move |on| {
        let st = st.upgrade()?;
        let (w2, bar) = (w.clone(), bar.clone());
        if on {
            speech::switched_on(&w, &st);
            notch::set_off(false);
            ui(&w, move |app| {
                match bar.and_then(|b| b.upgrade()) {
                    Some(bar) if float_style() != "Off" => show_floating(&bar),
                    _ => {
                        let _ = app.show();
                    }
                }
                notch::say("SayDesk is on.");
            });
            return Some("SayDesk is on.".into());
        }
        let hears = speech::wait_to_be_switched_on(&w, &st);
        let said = if hears {
            "SayDesk is off. Say \"SayDesk on\" when you need me.".to_string()
        } else {
            format!("SayDesk is off. To start it again, click its icon by the clock or press {}.", st.adapter.settings().hotkey)
        };
        let told = said.clone();
        ui(&w, move |app| {
            stop_voice_and_visuals(&st);
            let _ = app.hide();
            notch::say(told);
            // Long enough to read how to call it back.
            slint::Timer::single_shot(std::time::Duration::from_secs(5), move || {
                if !st.adapter.asleep() {
                    return;
                }
                notch::set_off(true);
                if let Some(bar) = bar.and_then(|b| b.upgrade()) {
                    let _ = bar.hide();
                }
                let _ = w2.upgrade().map(|app| app.hide());
            });
        });
        Some(said)
    })
}

/// Whoever opens SayDesk by hand wants it on.
fn wake(st: &AppState) {
    if st.adapter.asleep() {
        st.adapter.set_power(true);
    }
}

fn stop_voice_and_visuals(st: &AppState) {
    speech::finish(st, true);
    *st.pending_live_consent.lock().unwrap() = false;
    if let Some(handle) = st.live.lock().unwrap().as_ref() {
        handle.stop();
    }
    pointer::clear();
    pointer::resumed();
}

fn toggle_live(w: &Weak<AppWindow>, st: &Arc<AppState>) {
    if speech::finish(st, false) { return; }
    let running = st.live.lock().unwrap().clone();
    match running {
        // Hold-to-talk, pressed again for the next words.
        Some(handle) if handle.talk_ended() => handle.talk_again(),
        Some(handle) => handle.stop(),
        None => start_live(w, st),
    }
}

/// The talk hotkey: a tap starts and stops, holding it is
/// hold-to-talk (the answer still comes after the key is let go).
fn talk_key(
    w: &Weak<AppWindow>,
    st: &Arc<AppState>,
    bar: &Option<Weak<FloatingBar>>,
) -> hotkey::TalkKey {
    let (w, state, bar) = (w.clone(), st.clone(), bar.clone());
    let st = st.clone();
    hotkey::TalkKey {
        pressed: Arc::new(move || {
            let (w, st, bar) = (w.clone(), state.clone(), bar.clone());
            let _ = slint::invoke_from_event_loop(move || {
                wake(&st);
                if float_style() != "Off" {
                    if let Some(bar) = bar.and_then(|b| b.upgrade()) {
                        show_floating(&bar);
                    }
                }
                toggle_live(&w, &st);
            });
        }),
        released: Arc::new(move || {
            let st = st.clone();
            // In the same queue as the press, so never before it.
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(handle) = st.live.lock().unwrap().as_ref() {
                    handle.done_talking();
                } else {
                    speech::finish(&st, false);
                }
            });
        }),
    }
}


/// Pause when running, resume when paused (main, bar and overlay
/// all share this one control).
fn toggle_pause(w: &Weak<AppWindow>, st: &Arc<AppState>) {
    let status = st.adapter.status();
    let msg = if status.brain_paused {
        st.adapter.brain_resume()
    } else {
        st.adapter.brain_pause()
    }
    .unwrap_or_else(|e| e);
    notice(w, msg);
    let st2 = st.clone();
    ui(w, move |app| refresh(app, &st2));
}

/// Esc handling, shared by the focused floating bar and the global
/// Windows Esc poll (de-duplicated: one physical press counts once).
/// Idle: close the notch panel, or hide a bar that has the keyboard.
/// The resting notch always stays. Running task/live: first Esc arms,
/// second Esc within 1.5 s stops. Esc is never stolen from other apps.
fn handle_escape(
    w: &Weak<AppWindow>,
    st: &Arc<AppState>,
    bar_weak: &Option<Weak<FloatingBar>>,
    pressed_in_bar: bool,
) {
    let now = std::time::Instant::now();
    {
        let mut last = st.esc_last.lock().unwrap();
        if last.is_some_and(|t| now.duration_since(t).as_millis() < 250) {
            return;
        }
        *last = Some(now);
    }
    if marks::clear_if_open() {
        return;
    }
    let running = st.adapter.status().brain_running
        || st.live.lock().unwrap().is_some() || st.recording.lock().unwrap().is_some();
    if !running {
        pointer::clear();
        *st.esc_armed.lock().unwrap() = None;
        if let Some(bw) = bar_weak {
            if let Some(bar) = bw.upgrade() {
                if bar.get_notch() || bar.get_mini() {
                    bar.invoke_collapse();
                } else if pressed_in_bar {
                    let _ = bar.hide();
                }
            }
        }
        return;
    }
    let armed = *st.esc_armed.lock().unwrap();
    if armed.is_some_and(|t| now.duration_since(t).as_millis() <= 1500) {
        *st.esc_armed.lock().unwrap() = None;
        stop_voice_and_visuals(st);
        let msg = st.adapter.stop_current_task().unwrap_or_else(|e| e);
        notice(w, format!("Stopped. {msg}"));
        notch::say("Stopped.");
    } else {
        *st.esc_armed.lock().unwrap() = Some(now);
        notice(w, "Press Esc again to stop.".into());
        notch::say("Press Esc again to stop.");
    }
    let st2 = st.clone();
    ui(w, move |app| refresh(app, &st2));
}

/// Where a mark belongs on the screen, in real pixels.
fn mark_place(st: &AppState, a: &adapter::AnnotationItem) -> (i64, i64) {
    match (a.px, a.py) {
        (Some(x), Some(y)) => (x, y),
        _ => {
            let (left, top, width, height) = st.adapter.status().screen_rect;
            (
                left + (a.x / 1000.0 * width as f64) as i64,
                top + (a.y / 1000.0 * height as f64) as i64,
            )
        }
    }
}

fn floating_pos_path() -> std::path::PathBuf {
    prefs::folder().join("floating-bar-pos.txt")
}
fn load_floating_pos() -> Option<(i32, i32)> {
    let text = std::fs::read_to_string(floating_pos_path()).ok()?;
    let mut it = text.split(',');
    Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
}
fn save_floating_pos(x: i32, y: i32) {
    let path = floating_pos_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, format!("{x},{y}"));
}


/// Floating-window styles. Default is the notch pill: a slim pill
/// anchored top-centre of the screen that expands on hover, click
/// or talk. The older styles stay selectable in Settings/wizard:
/// "Floating bar" (draggable anywhere), "Follow cursor", "Top bar"
/// (anchored top-centre, always open) and "Off". A saved choice is
/// always respected; only a missing/unknown pref gets the default.
/// Under an AI the user disconnected.
const NOT_USED: &str = "Disconnected. SayDesk does not use it until you connect it again.";

const FLOAT_STYLES: [&str; 6] = [
    "Minimal",
    "Notch pill",
    "Follow cursor",
    "Floating bar",
    "Top bar",
    "Off",
];

fn normalize_float_style(saved: Option<&str>) -> &'static str {
    match saved {
        Some(s) => FLOAT_STYLES
            .iter()
            .find(|v| **v == s)
            .copied()
            .unwrap_or("Notch pill"),
        None => "Notch pill",
    }
}

fn float_style() -> &'static str {
    // Leak-free: normalize returns one of the const strings.
    normalize_float_style(load_pref("float_style").as_deref())
}

/// Primary-screen width in physical pixels (the notch anchors to
/// the top centre of the main screen). Non-Windows fallback only
/// matters for dev builds; the shipped app is Windows.
#[cfg(windows)]
fn primary_screen_width() -> i32 {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXSCREEN,
    };
    let w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    if w > 0 { w } else { 1920 }
}
#[cfg(not(windows))]
fn primary_screen_width() -> i32 {
    1920
}

/// Physical x that centres a logical-width window on the screen.
fn top_center_x(screen_w: i32, logical_w: f32, scale: f32) -> i32 {
    ((screen_w as f32 - logical_w * scale.max(0.5)) / 2.0).round() as i32
}

/// Anchor the notch / top bar flush to the top-centre of the screen.
fn anchor_top_center(bar: &FloatingBar, logical_w: f32) {
    let scale = bar.window().scale_factor();
    bar.window().set_position(slint::WindowPosition::Physical(
        slint::PhysicalPosition::new(
            top_center_x(primary_screen_width(), logical_w, scale),
            0,
        ),
    ));
}

/// Width of the floating window. In the notch style the window is
/// always this wide; only the shape inside it changes.
fn floating_logical_width(bar: &FloatingBar) -> f32 {
    if bar.get_notch() { 560.0 } else { 500.0 }
}

/// Apply a floating style to the window: set the Slint style,
/// position it for that style, and show/hide as asked.
fn place_mini(bar: &FloatingBar, x: i32, y: i32) {
    let scale = bar.window().scale_factor();
    let (l,t,w,h) = pointer::work_area();
    let x = x.clamp(l, l + (w - (500.0 * scale) as i32).max(0));
    let y = y.clamp(t, t + (h - (344.0 * scale) as i32).max(0));
    bar.window().set_position(slint::PhysicalPosition::new(x, y));
}

fn apply_float_style(bar: &FloatingBar, style: &str, show: bool) {
    bar.set_style_name(style.into());
    if show && !bar.window().is_visible() {
        notch::about_to_show();
    }
    match style {
        "Off" => {
            let _ = bar.hide();
        }
        "Notch pill" | "Top bar" => {
            anchor_top_center(bar, floating_logical_width(bar));
            if show {
                if bar.show().is_ok() { notch::shown(bar); }
            }
        }
        "Minimal" => {
            bar.invoke_collapse();
            let scale = bar.window().scale_factor();
            let x = top_center_x(primary_screen_width(), 500.0, scale);
            let y = (44.0 * scale) as i32;
            let (x, y) = load_pref("minimal_pos").and_then(|p| {
                let (x, y) = p.split_once(',')?;
                Some((x.parse().ok()?, y.parse().ok()?))
            }).unwrap_or((x, y));
            place_mini(bar, x, y);
            if show { if bar.show().is_ok() { notch::shown(bar); } }
        }
        "Floating bar" => {
            if let Some((x, y)) = load_floating_pos() {
                bar.window().set_position(slint::WindowPosition::Physical(
                    slint::PhysicalPosition::new(x, y),
                ));
            }
            if show {
                if bar.show().is_ok() { notch::shown(bar); }
            }
        }
        // Follow cursor: the follower thread moves it within ~120 ms.
        _ => {
            if show {
                if bar.show().is_ok() { notch::shown(bar); }
            }
        }
    }
}

/// Show the floating window, re-anchoring the notch/top bar first
/// (screen size may have changed since it was last placed).
fn show_floating(bar: &FloatingBar) {
    if bar.window().is_visible() {
        return;
    }
    notch::about_to_show();
    match float_style() {
        "Off" => {}
        "Notch pill" | "Top bar" => {
            anchor_top_center(bar, floating_logical_width(bar));
            if bar.show().is_ok() { notch::shown(bar); }
        }
        _ => {
            if bar.show().is_ok() { notch::shown(bar); }
        }
    }
}

thread_local! {
    /// The windows beside the main one: each has its own colours.
    static THEMED: std::cell::RefCell<Vec<Box<dyn Fn(&str)>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Keep this window in the theme and the language of the main one.
fn themed<T: slint::ComponentHandle + 'static>(window: &T, apply: fn(&T, &str)) {
    let weak = window.as_weak();
    THEMED.with(|all| {
        all.borrow_mut().push(Box::new(move |name| {
            if let Some(window) = weak.upgrade() {
                apply(&window, name);
            }
        }))
    });
}

fn apply_theme(app: &AppWindow, name: &str) {
    look::apply(&app.global::<Theme>(), name);
    THEMED.with(|all| all.borrow().iter().for_each(|apply| apply(name)));
    app.set_theme_name(look::known(name).into());
}

/// Cursor-follow companion: while style is "Follow cursor" and the bar
/// is visible, keep it near the mouse (offset so it never covers the
/// click point). Windows only; elsewhere the bar stays put.
fn start_cursor_follow(#[allow(unused_variables)] bar_weak: slint::Weak<FloatingBar>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(120));
        if load_pref("float_style").as_deref() != Some("Follow cursor") {
            continue;
        }
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::POINT;
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                let bw = bar_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(bar) = bw.upgrade() {
                        if bar.window().is_visible() {
                            bar.window().set_position(
                                slint::WindowPosition::Physical(
                                    slint::PhysicalPosition::new(
                                        pt.x + 24, pt.y + 24)));
                        }
                    }
                });
            }
        }
    });
}

/// One wizard navigation press (Next/Back/Skip/Finish), applied
/// through wizard::WizardFlow so the Slint side never decides
/// where a press lands. In-step actions (connect AI, mic test,
/// pair QR) do not come through here at all: they reuse the normal
/// page callbacks and leave the wizard exactly as it is. Only a
/// Finish that actually exits persists `wizard_done`.
fn wizard_transition(
    weak: &Weak<AppWindow>,
    state: &Arc<AppState>,
    action: fn(&mut wizard::WizardFlow) -> bool,
    is_finish: bool,
) {
    let st = state.clone();
    ui(weak, move |app| {
        let mut flow = st.wizard.lock().unwrap();
        flow.sync_from_ui(app.get_wizard_open(), app.get_wizard_step());
        let changed = action(&mut flow);
        app.set_wizard_step(flow.step);
        app.set_wizard_open(flow.open);
        if is_finish && changed {
            save_pref("wizard_done", "1");
        }
    });
}

/// SayDesk is a window program, so Windows gives it no console. When
/// it was started from a terminal ("saydesk doctor"), write there.
/// Output that is already sent to a file or another program (mcp)
/// is left alone.
#[cfg(windows)]
fn use_parent_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    // SAFETY: no pointers; failing only means there is no terminal.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn main() {
    #[cfg(windows)]
    if std::env::args().len() > 1 {
        use_parent_console();
    }
    // [CLI/MCP hook] Headless modes (doctor / try / "<request>" / mcp)
    // dispatch before any window exists; GUI flags fall through.
    if let Some(code) = cli::dispatch() {
        std::process::exit(code);
    }
    crash::install();
    let mock = std::env::args().any(|a| a == "--mock") || !cfg!(feature = "core");
    let minimized = std::env::args().any(|a| a == "--minimized");
    // One SayDesk for each person signed in to this PC.
    let _only = match if mock { None } else { instance::claim(instance::APP) } {
        Some(claim) => Some(claim),
        None if mock => None,
        None => {
            // Started by Windows a second time: nothing to show.
            if !minimized {
                instance::show_the_other();
            }
            return;
        }
    };
    let app = AppWindow::new().expect("could not create the app window");
    language::teach(&app.global::<Words>());
    app.set_ui_language(language::picked().into());
    let secrets = providers::default_store();
    if !mock {
        for brain in ["ollama", "agy"] {
            providers::leave_out(brain, load_pref(&format!("{brain}_off")).as_deref() == Some("1"));
        }
        // It worked the last time, so the first job need not wait until
        // it has been looked at again.
        let claude = load_pref("claude_code").as_deref() == Some("1") && providers::find_binary("claude").is_some();
        providers::CLAUDE_READY.store(claude, std::sync::atomic::Ordering::Release);
    }
    let adapter: Arc<dyn CoreAdapter> = if mock {
        Arc::new(MockAdapter::new())
    } else {
        #[cfg(feature = "core")]
        {
            core_adapter::RealCoreAdapter::new(secrets.clone())
        }
        #[cfg(not(feature = "core"))]
        {
            Arc::new(MockAdapter::new())
        }
    };
    let state = Arc::new(AppState {
        adapter,
        secrets,
        live: Mutex::new(None),
        recording: Mutex::new(None),
        transcript: Mutex::new(Vec::new()),
        live_confirm: Mutex::new(None),
        mock,
        pending_live_consent: Mutex::new(false),
        esc_last: Mutex::new(None),
        esc_armed: Mutex::new(None),
        wizard: Mutex::new(wizard::WizardFlow::default()),
    });
    if !state.mock {
        // Real core: start listening right away so the phone can
        // connect (LAN server + relay). Failure is shown, not hidden.
        let (w, st) = (app.as_weak(), state.clone());
        std::thread::spawn(move || {
            let msg = st.adapter.start().unwrap_or_else(|e| e);
            notice(&w, msg);
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
    }

    // Initial settings + provider presence (honest: saved != checked).
    {
        let s = state.adapter.settings();
        app.set_set_start_windows(s.start_with_windows);
        app.set_set_hide_private(s.hide_private_screen);
        app.set_set_close_tray(s.close_to_tray);
        app.set_hotkey_text(hotkey::offered_name(&s.hotkey).into());
        app.set_set_speak_replies(s.speak_replies);
        app.set_live_voice(s.live_voice.into());
        app.set_set_live_sees_screen(s.live_sees_screen);
        app.set_custom_instructions(s.custom_instructions.clone().into());
        app.set_exclude_capture_apps(s.exclude_capture_apps.clone().into());
        app.set_ollama_note(providers::ollama::RECOMMENDED_NOTE.into());
        // Saved custom provider (address + model only, never the key).
        if let Some(custom) = providers::openai_compat::load_settings() {
            let detected = providers::openai_compat::detect_provider(&custom.base_url, "");
            app.set_custom_base_url(custom.base_url.clone().into());
            app.set_custom_model(custom.model.clone().into());
            app.set_custom_detected(
                format!("This looks like {}.", detected.name).into(),
            );
            let key_saved = state
                .secrets
                .get(providers::secret_store::KEY_CUSTOM_API)
                .is_some();
            app.set_custom_saved(key_saved || custom.is_local());
            app.set_custom_status(
                format!(
                    "Saved: {}, model {}. Press Test and save to check it now.",
                    detected.name, custom.model
                )
                .into(),
            );
            app.set_custom_connected(true);
        }
        // Ollama status without side effects, off the UI thread.
        {
            let w = app.as_weak();
            std::thread::spawn(move || {
                let status =
                    providers::ollama::detect(std::time::Duration::from_millis(800));
                let off = providers::left_out("ollama");
                let line = if off { NOT_USED.to_string() } else { status.line() };
                let ready = !off && status.running && !status.models.is_empty();
                ui(&w, move |app| {
                    app.set_ollama_status(line.into());
                    app.set_ollama_found(ready);
                });
            });
        }
        // Off until switched on; the address is there already.
        let relay = state.adapter.status().relay_url;
        app.set_relay_url(if relay.is_empty() {
            agent_core::config::DEFAULT_RELAY_URL.into()
        } else {
            relay.into()
        });
        app.set_secret_store_line(state.secrets.describe().into());
        if state.secrets.get(KEY_GEMINI).is_some() {
            app.set_gemini_saved(true);
            app.set_gemini_status(
                "Key saved on this PC. Press Test to check it now.".into(),
            );
            app.set_gemini_connected(true);
        }
        if state.secrets.get(KEY_CLAUDE).is_some() {
            app.set_claude_key_saved(true);
            app.set_claude_key_status(
                "Key saved on this PC. Press Test to check it now.".into(),
            );
            app.set_claude_key_connected(true);
        }
        if state.secrets.get(KEY_OPENAI).is_some() {
            app.set_openai_saved(true);
            app.set_openai_status(
                "Key saved on this PC. Press Test to check it now.".into(),
            );
            app.set_openai_connected(true);
        }
        if let Some(rec) = providers::chatgpt::saved_record(&state.secrets) {
            if rec.plan_usage_enabled() {
                app.set_chatgpt_status(
                    format!(
                        "Connected{}. ChatGPT plan is on for this app.",
                        if rec.email.is_empty() {
                            String::new()
                        } else {
                            format!(" as {}", rec.email)
                        }
                    )
                    .into(),
                );
                app.set_chatgpt_connected(true);
            } else {
                app.set_chatgpt_status(
                    "Signed in, but ChatGPT plan use is not turned on for this app.".into(),
                );
            }
        }
    }
    refresh(&app, &state);
    let bar = FloatingBar::new().ok();
    let overlay = AnnotationOverlay::new().ok();
    let captions = AnnotationOverlay::new().ok();
    if let Some(bar) = &bar {
        themed(bar, |w, name| {
            look::apply(&w.global::<Theme>(), name);
            language::teach(&w.global::<Words>());
        });
    }
    for view in [&overlay, &captions].into_iter().flatten() {
        themed(view, |w, name| {
            look::apply(&w.global::<Theme>(), name);
            language::teach(&w.global::<Words>());
        });
    }
    if let Some(view) = &captions {
        pointer::attach_caption(view);
    }
    // Desk notices (timer finished) -> main notice + floating bar.
    {
        let w = app.as_weak();
        state.adapter.set_desk_notice_sink(Some(Arc::new(move |msg: String| {
            notice(&w, msg.clone());
            notch::say(msg);
        })));
    }
    // Brain events -> annotation overlay / paused banner / bar.
    if let Some(overlay) = &overlay {
        let (w, st) = (app.as_weak(), state.clone());
        pointer::attach(overlay);
        marks::attach();
        state.adapter.set_brain_event_sink(Some(Arc::new(move |event| {
            if matches!(event, BrainUiEvent::Started) {
                step_aside(&w);
            }
            let (w, st) = (w.clone(), st.clone());
            let _ = slint::invoke_from_event_loop(move || match event {
                BrainUiEvent::Annotation(a) => {
                    pointer::mark(mark_place(&st, &a), &a.label, a.acting);
                    if !a.acting {
                        notch::say(format!("Here it is: {}", a.label));
                    }
                }
                BrainUiEvent::Drawing { marks, screen } => marks::show(&marks, screen),
                BrainUiEvent::Started => marks::clear(),
                BrainUiEvent::Finished => pointer::finished(),
                BrainUiEvent::Paused { reason } => {
                    pointer::paused(&reason);
                    notch::say(reason);
                    ui(&w, move |app| refresh(app, &st));
                }
                BrainUiEvent::Resumed => {
                    pointer::resumed();
                    ui(&w, move |app| refresh(app, &st));
                }
                BrainUiEvent::Redirected { goal } => {
                    pointer::clear();
                    notice(&w, format!("OK, changing to: {goal}"));
                    ui(&w, move |app| refresh(app, &st));
                }
            });
        })));
        let (w, st) = (app.as_weak(), state.clone());
        overlay.on_resume(move || {
            let msg = st.adapter.brain_resume().unwrap_or_else(|e| e);
            notice(&w, msg);
            pointer::resumed();
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
    }
    // Global Esc x2 stop (Windows poll; bar focus elsewhere).
    {
        let (w, st) = (app.as_weak(), state.clone());
        let bar_weak = bar.as_ref().map(|b| b.as_weak());
        hotkey::watch_escape(Arc::new(move || {
            let (w, st, bw) = (w.clone(), st.clone(), bar_weak.clone());
            let _ = slint::invoke_from_event_loop(move || {
                handle_escape(&w, &st, &bw, false);
            });
        }));
    }
    if let Some(bar) = &bar {
        // Place it for its style now (notch anchored top-centre,
        // floating bar at its saved spot); shown at startup below.
        apply_float_style(bar, float_style(), false);
        notch::attach(bar, state.clone());
    }
    let talk_bar = bar.as_ref().map(|b| b.as_weak());
    state.adapter.set_power_sink(power_sink(app.as_weak(), Arc::downgrade(&state), talk_bar.clone()));
    {
        let w = app.as_weak();
        let mute = move || ui(&w, |app| set_muted(app, !live::audio::muted()));
        if let Some(bar) = &bar {
            bar.on_mute(mute.clone());
        }
        app.global::<Desk>().on_live_mute(mute);
    }
    {
        let hotkey_text = state.adapter.settings().hotkey;
        match hotkey::register(&hotkey_text, talk_key(&app.as_weak(), &state, &talk_bar)) {
            Ok(msg) => app.set_hotkey_status(msg.into()),
            Err(e) => {
                let msg = format!("{hotkey_text} is unavailable. Use Talk, or choose another shortcut in Settings. {e}");
                app.set_hotkey_status(msg.clone().into());
                app.set_notice(msg.clone().into());
                if float_style() != "Off" {
                    notch::error(&msg);
                } else {
                    app.set_page(3);
                    let _ = app.show();
                }
            }
        }
    }

    let weak = app.as_weak();

    // ----- home / pairing -----
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_stop_task(move || {
            stop_voice_and_visuals(&st);
            let msg = st
                .adapter
                .stop_current_task()
                .unwrap_or_else(|e| e);
            notice(&w, msg);
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_start_stop(move || {
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let running = st.adapter.status().running;
                if running {
                    // Stopping the app must also end live voice:
                    // the mic must not keep streaming to Gemini.
                    speech::finish(&st, true);
                    if let Some(handle) = st.live.lock().unwrap().as_ref() {
                        handle.stop();
                    }
                }
                let msg = if running {
                    st.adapter.stop()
                } else {
                    st.adapter.start()
                }
                .unwrap_or_else(|e| e);
                notice(&w, msg);
                let st2 = st.clone();
                ui(&w, move |app| refresh(app, &st2));
            });
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_copy_code(move || {
            let code = st.adapter.status().pairing_code;
            match copy_to_clipboard(&code) {
                Ok(()) => notice(&w, "Pairing code copied.".into()),
                Err(e) => notice(&w, e),
            }
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_new_code(move || {
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let msg = st
                    .adapter
                    .regenerate_pairing_code()
                    .unwrap_or_else(|e| e);
                notice(&w, msg);
                let st2 = st.clone();
                ui(&w, move |app| refresh(app, &st2));
            });
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_save_relay(move |url: SharedString| {
            let (w, st) = (w.clone(), st.clone());
            let url = url.to_string();
            std::thread::spawn(move || {
                let msg = st.adapter.set_relay_url(&url).unwrap_or_else(|e| e);
                let msg2 = msg.clone();
                ui(&w, move |app| app.set_relay_status(msg2.into()));
                notice(&w, msg);
                let st2 = st.clone();
                ui(&w, move |app| refresh(app, &st2));
            });
        });
    }

    speech::bind(&app);
    speech::bind_call(&app, &state);
    app.set_build_version(env!("CARGO_PKG_VERSION").into());
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_remove_phone(move |id: SharedString| {
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let msg = st.adapter.remove_phone(&id).unwrap_or_else(|e| e);
                notice(&w, msg);
                ui(&w, move |app| refresh(app, &st));
            });
        });
    }
    app.set_update_check(update::wanted());
    app.global::<Desk>().on_open_update(|| { let _ = providers::open_url(update::PAGE); });
    #[cfg(feature = "core")]
    shelf::bind(&app, &state);
    // A try-out mode is for now, not for ever. Left on by accident it
    // makes SayDesk look broken: it says what it would do and does
    // nothing.
    if !state.mock && state.adapter.settings().dry_run {
        let _ = state.adapter.set_setting("dry_run", false);
    }
    if !state.mock {
        let w = weak.clone();
        update::watch(move |version| ui(&w, move |app| app.set_new_version(version.into())));
    }
    app.global::<Desk>().on_developer(|| { let _ = providers::open_url("https://github.com/iamneyamat"); });
    // ----- providers -----
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_chatgpt_sign_in(move || {
            let Some(window) = w.upgrade() else { return };
            if window.get_signing_in() { return; }
            window.set_signing_in(true);
            window.set_chatgpt_status("Opening your browser…".into());
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let w2 = w.clone();
                let on_status = move |msg: &str| {
                    let msg = msg.to_string();
                    ui(&w2, move |app| app.set_chatgpt_status(msg.into()));
                };
                match providers::chatgpt::sign_in(&st.secrets, &on_status) {
                    Ok(rec) => {
                        let msg = format!(
                            "Connected{}. ChatGPT plan is on for this app.",
                            if rec.email.is_empty() {
                                String::new()
                            } else {
                                format!(" as {}", rec.email)
                            }
                        );
                        ui(&w, move |app| {
                            app.set_signing_in(false);
                            app.set_chatgpt_status(msg.clone().into());
                            app.set_chatgpt_connected(true);
                            let _ = app.show();
                            app.window().set_minimized(false);
                            app.set_notice(msg.into());
                        });
                        st.adapter.refresh_providers();
                        ui(&w, move |app| refresh(app, &st));
                    }
                    Err(e) => {
                        ui(&w, move |app| {
                            app.set_signing_in(false);
                            let kept = app.get_chatgpt_connected();
                            let e = if kept { format!("{e} Your previous connection was kept.") } else { e };
                            app.set_chatgpt_status(e.clone().into());
                            let _ = app.show();
                            app.window().set_minimized(false);
                            app.set_notice(e.into());
                        });
                    }
                }
            });
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_chatgpt_sign_out(move || {
            if let Err(e) = providers::chatgpt::sign_out(&st.secrets) {
                notice(&w, e);
                return;
            }
            st.adapter.refresh_providers();
            ui(&w, |app| {
                app.set_chatgpt_status("Not connected".into());
                app.set_chatgpt_connected(false);
                app.set_notice("Signed out of ChatGPT on this PC.".into());
            });
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_chatgpt_test(move || {
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                ui(&w, |app| {
                    app.set_chatgpt_status("Testing ChatGPT plan with one tiny call...".into())
                });
                let tiny = providers::planner::openai_input("Reply with only: OK", None);
                match providers::chatgpt::plan_text(&st.secrets, "Reply with one word.", tiny) {
                    Ok(_) => ui(&w, move |app| {
                        let msg = "ChatGPT works. It sees the screen and does the work on your plan.";
                        app.set_chatgpt_status(msg.into());
                        app.set_chatgpt_connected(true);
                        app.set_notice(msg.into());
                    }),
                    Err(e) => ui(&w, move |app| {
                        app.set_chatgpt_status(format!("Not working: {e}").into());
                        app.set_notice(e.into());
                    }),
                }
            });
        });
    }
    // Which model, and who works first. Kept for next time.
    for (brain, usual) in [("chatgpt", providers::chatgpt::CHATGPT_PLAN_MODEL), ("claude_code", providers::claude_code::DEFAULT_MODEL)] {
        let model = load_pref(&format!("{brain}_model")).filter(|m| !m.trim().is_empty()).unwrap_or(usual.into());
        providers::set_model_choice(brain, &model);
        if brain == "chatgpt" { app.set_chatgpt_model(model.into()) } else { app.set_claude_code_model(model.into()) }
    }
    let speed = load_pref("gemini_model").unwrap_or_default();
    providers::set_model_choice("gemini", &speed);
    app.set_gemini_model(speed.into());
    if !state.mock {
        // Google brings new models every few weeks; ask which ones this
        // key may use. The names stay in memory only.
        let (w, st) = (weak.clone(), state.clone());
        std::thread::spawn(move || {
            let Some(key) = st.secrets.get(KEY_GEMINI).filter(|_| !providers::private_mode()) else { return };
            let _ = providers::gemini_models::look_up(&key);
            ui(&w, |app| app.set_gemini_now(providers::gemini_models::in_order()[0].clone().into()));
        });
    }
    app.set_gemini_now(providers::gemini_models::in_order()[0].clone().into());
    let first = load_pref("first_brain").unwrap_or_default();
    providers::set_model_choice("first", &first);
    app.set_first_brain(first.into());
    {
        let w = weak.clone();
        app.global::<Desk>().on_pick_model(move |brain, model| {
            save_pref(&format!("{brain}_model"), &model);
            providers::set_model_choice(&brain, &model);
            let Some(app) = w.upgrade() else { return };
            match brain.as_str() {
                "chatgpt" => app.set_chatgpt_model(model),
                "gemini" => {
                    app.set_gemini_model(model);
                    app.set_gemini_now(providers::gemini_models::in_order()[0].clone().into());
                }
                _ => app.set_claude_code_model(model),
            }
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_pick_first(move |brain| {
            save_pref("first_brain", &brain);
            providers::set_model_choice("first", &brain);
            if let Some(app) = w.upgrade() { app.set_first_brain(brain); }
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                st.adapter.refresh_providers();
                ui(&w, move |app| refresh(app, &st));
            });
        });
    }
    let show_models = |w: &Weak<AppWindow>, st: &Arc<AppState>| {
        let (w, st) = (w.clone(), st.clone());
        std::thread::spawn(move || {
            let Ok(all) = providers::chatgpt::plan_models(&st.secrets) else { return };
            // The newest of each kind, or the row is too long to read.
            let mut shown: Vec<SharedString> = Vec::new();
            for kind in ["luna", "terra", "sol", "astra"] {
                if let Some((slug, _)) = all.iter().find(|(slug, _)| slug.ends_with(kind)) {
                    shown.push(slug.into());
                }
            }
            ui(&w, move |app| {
                let now = app.get_chatgpt_model();
                if !shown.contains(&now) { shown.insert(0, now); }
                app.set_chatgpt_models(slint::ModelRc::new(slint::VecModel::from(shown)));
            });
        });
    };
    if !state.mock && app.get_chatgpt_connected() {
        show_models(&weak, &state);
    }
    macro_rules! simple_action {
        ($on:ident, $body:expr) => {{
            let (w, st) = (weak.clone(), state.clone());
            app.global::<Desk>().$on(move || {
                let (w, st) = (w.clone(), st.clone());
                std::thread::spawn(move || {
                    let f: fn(&Weak<AppWindow>, &Arc<AppState>) = $body;
                    f(&w, &st);
                });
            });
        }};
    }
    simple_action!(on_claude_code_check, |w, st| {
        // At the start only a look; a press of the button asks it a
        // real question, so "works" means that it answers.
        static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let pressed = STARTED.swap(true, std::sync::atomic::Ordering::AcqRel)
            || load_pref("claude_code").as_deref() != Some("1");
        ui(w, |app| app.set_claude_code_status("Asking Claude Code…".into()));
        let mut s = if pressed { providers::test_claude_code() } else { providers::check_claude_code() };
        if !pressed && !s.found {
            // Windows has just started and everything is slow: look again.
            std::thread::sleep(std::time::Duration::from_secs(8));
            s = providers::check_claude_code();
        }
        providers::CLAUDE_READY.store(s.found, std::sync::atomic::Ordering::Release);
        // Only a press decides for the next time, never one slow start.
        if pressed || s.found { save_pref("claude_code", if s.found { "1" } else { "0" }); }
        st.adapter.refresh_providers();
        ui(w, move |app| {
            app.set_claude_code_status(s.detail.into());
            app.set_claude_code_found(s.found);
        });
    });
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_disconnect_brain(move |brain| {
            save_pref(if brain == "claude_code" { "claude_code".into() } else { format!("{brain}_off") }.as_str(), if brain == "claude_code" { "0" } else { "1" });
            if brain == "claude_code" {
                providers::CLAUDE_READY.store(false, std::sync::atomic::Ordering::Release);
                providers::claude_code::let_go();
            } else {
                providers::leave_out(&brain, true);
            }
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                st.adapter.refresh_providers();
                ui(&w, move |app| {
                    match brain.as_str() {
                        "claude_code" => { app.set_claude_code_found(false); app.set_claude_code_status(NOT_USED.into()); }
                        "ollama" => { app.set_ollama_found(false); app.set_ollama_status(NOT_USED.into()); }
                        _ => { app.set_agy_found(false); app.set_agy_status(NOT_USED.into()); }
                    }
                    app.set_notice(NOT_USED.into());
                    refresh(app, &st);
                });
            });
        });
    }
    if !state.mock && load_pref("claude_code").as_deref() == Some("1") {
        app.global::<Desk>().invoke_claude_code_check();
    }
    simple_action!(on_agy_check, |w, st| {
        providers::leave_out("agy", false);
        save_pref("agy_off", "0");
        let s = providers::check_agy();
        if s.found {
            st.adapter.refresh_providers();
        }
        ui(w, move |app| {
            app.set_agy_status(s.detail.into());
            app.set_agy_found(s.found);
        });
    });
    simple_action!(on_ollama_check, |w, st| {
        providers::leave_out("ollama", false);
        save_pref("ollama_off", "0");
        match providers::check_ollama() {
            Ok(msg) => {
                // Ready only when a model is downloaded; then the
                // router must pick it up as a brain right away.
                let ready = msg.starts_with("Ollama is ready");
                if ready {
                    st.adapter.refresh_providers();
                }
                ui(w, move |app| {
                    app.set_ollama_status(msg.into());
                    app.set_ollama_found(ready);
                })
            }
            Err(e) => ui(w, move |app| {
                app.set_ollama_status(e.into());
                app.set_ollama_found(false);
            }),
        }
    });
    // ----- custom provider + Ollama download -----
    {
        let w = weak.clone();
        app.global::<Desk>().on_custom_detect(move |base: SharedString, key: SharedString| {
            let detected =
                providers::openai_compat::detect_provider(&base, &key);
            let line = if detected.base_url.is_empty() {
                detected.note.clone()
            } else if detected.note.is_empty() {
                format!("This looks like {}.", detected.name)
            } else {
                format!("This looks like {}. {}", detected.name, detected.note)
            };
            ui(&w, move |app| app.set_custom_detected(line.into()));
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_custom_list_models(move |base: SharedString, key: SharedString| {
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let key = if key.trim().is_empty() {
                    st.secrets
                        .get(providers::secret_store::KEY_CUSTOM_API)
                        .unwrap_or_default()
                } else {
                    key.trim().to_string()
                };
                ui(&w, |app| {
                    app.set_custom_status("Asking for the model list...".into())
                });
                match providers::openai_compat::fetch_models(&base, &key) {
                    Ok(models) => {
                        let total = models.len();
                        let shown: Vec<SharedString> = models
                            .iter()
                            .take(40)
                            .map(|m| m.clone().into())
                            .collect();
                        let detected =
                            providers::openai_compat::detect_provider(&base, &key);
                        ui(&w, move |app| {
                            app.set_custom_models(ModelRc::new(VecModel::from(shown)));
                            app.set_custom_detected(
                                format!("This looks like {}.", detected.name).into(),
                            );
                            app.set_custom_status(
                                format!(
                                    "{} models found{}. Pick one below, then press Test and save.",
                                    total,
                                    if total > 40 { " (first 40 shown)" } else { "" }
                                )
                                .into(),
                            );
                        });
                    }
                    Err(e) => {
                        notice(&w, e.clone());
                        ui(&w, move |app| app.set_custom_status(e.into()));
                    }
                }
            });
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_custom_save(
            move |base: SharedString, key: SharedString, model: SharedString| {
                let (w, st) = (w.clone(), st.clone());
                std::thread::spawn(move || {
                    // Empty key field + saved key = re-test the saved one.
                    let key = if key.trim().is_empty() {
                        st.secrets
                            .get(providers::secret_store::KEY_CUSTOM_API)
                            .unwrap_or_default()
                    } else {
                        key.trim().to_string()
                    };
                    let w2 = w.clone();
                    let on_status = move |msg: &str| {
                        let msg = msg.to_string();
                        ui(&w2, move |app| app.set_custom_status(msg.into()));
                    };
                    match providers::openai_compat::connect_custom_provider(
                        &st.secrets, &base, &key, &model, &on_status,
                    ) {
                        Ok(outcome) => {
                            st.adapter.refresh_providers();
                            let msg = outcome.message.clone();
                            ui(&w, move |app| {
                                app.set_custom_base_url(outcome.base_url.clone().into());
                                app.set_custom_model(outcome.model.clone().into());
                                app.set_custom_detected(
                                    format!("This looks like {}.", outcome.provider_name)
                                        .into(),
                                );
                                app.set_custom_status(msg.clone().into());
                                app.set_custom_connected(true);
                                app.set_custom_saved(true);
                                app.set_notice(msg.into());
                            });
                        }
                        Err(e) => {
                            notice(&w, e.clone());
                            ui(&w, move |app| {
                                app.set_custom_status(e.into());
                                app.set_custom_connected(false);
                            });
                        }
                    }
                });
            },
        );
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_custom_vision(
            move |base: SharedString, key: SharedString, model: SharedString| {
                let (w, st) = (w.clone(), st.clone());
                std::thread::spawn(move || {
                    let key = if key.trim().is_empty() {
                        st.secrets
                            .get(providers::secret_store::KEY_CUSTOM_API)
                            .unwrap_or_default()
                    } else {
                        key.trim().to_string()
                    };
                    let (base, model) = if base.trim().is_empty() || model.trim().is_empty() {
                        match providers::openai_compat::load_settings() {
                            Some(saved) => (
                                if base.trim().is_empty() { saved.base_url } else { base.to_string() },
                                if model.trim().is_empty() { saved.model } else { model.to_string() },
                            ),
                            None => (base.to_string(), model.to_string()),
                        }
                    } else {
                        (base.to_string(), model.to_string())
                    };
                    ui(&w, |app| {
                        app.set_custom_status(
                            "Sending one tiny test picture...".into(),
                        )
                    });
                    match providers::openai_compat::probe_vision(&base, &key, &model) {
                        Ok(msg) => {
                            notice(&w, msg.clone());
                            ui(&w, move |app| app.set_custom_status(msg.into()));
                        }
                        Err(e) => {
                            let msg = format!(
                                "Vision check failed: {e} The model can still plan commands from text."
                            );
                            notice(&w, msg.clone());
                            ui(&w, move |app| app.set_custom_status(msg.into()));
                        }
                    }
                });
            },
        );
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_custom_remove(move || {
            let msg = match providers::openai_compat::disconnect_custom_provider(&st.secrets) {
                Ok(()) => "Custom provider removed from this PC.".to_string(),
                Err(e) => e,
            };
            st.adapter.refresh_providers();
            ui(&w, move |app| {
                app.set_custom_status("Not connected".into());
                app.set_custom_connected(false);
                app.set_custom_saved(false);
                app.set_custom_models(ModelRc::new(VecModel::from(
                    Vec::<SharedString>::new(),
                )));
                app.set_notice(msg.into());
            });
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_ollama_download(move || {
            providers::leave_out("ollama", false);
            save_pref("ollama_off", "0");
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let w2 = w.clone();
                let on_progress = move |msg: &str| {
                    let msg = msg.to_string();
                    ui(&w2, move |app| app.set_ollama_status(msg.into()));
                };
                match providers::ollama::install_recommended(&on_progress) {
                    Ok(msg) => {
                        st.adapter.refresh_providers();
                        notice(&w, msg.clone());
                        ui(&w, move |app| {
                            app.set_ollama_status(msg.into());
                            app.set_ollama_found(true);
                        });
                    }
                    Err(e) => {
                        notice(&w, e.clone());
                        ui(&w, move |app| {
                            app.set_ollama_status(e.into());
                            app.set_ollama_found(false);
                        });
                    }
                }
            });
        });
    }
    for (open, url) in [
        ("gemini", providers::AI_STUDIO_URL),
        ("claude_code", providers::CLAUDE_CODE_INSTALL_URL),
        ("claude_key", providers::CLAUDE_CONSOLE_URL),
        ("openai", providers::OPENAI_KEYS_URL),
        ("ollama", providers::OLLAMA_URL),
    ] {
        let w = weak.clone();
        let handler = move || {
            let msg = providers::open_url(url).unwrap_or_else(|e| e);
            notice(&w, msg);
        };
        match open {
            "gemini" => app.global::<Desk>().on_gemini_get_key(handler),
            "claude_code" => app.global::<Desk>().on_claude_code_open(handler),
            "claude_key" => app.global::<Desk>().on_claude_key_get(handler),
            "openai" => app.global::<Desk>().on_openai_get(handler),
            _ => app.global::<Desk>().on_ollama_open(handler),
        }
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_gemini_save(move |k: SharedString| {
            key_action(w.clone(), st.clone(), "gemini", Some(k.to_string()))
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_gemini_test(move || key_action(w.clone(), st.clone(), "gemini", None));
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_claude_key_save(move |k: SharedString| {
            key_action(w.clone(), st.clone(), "claude", Some(k.to_string()))
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_claude_key_test(move || key_action(w.clone(), st.clone(), "claude", None));
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_openai_save(move |k: SharedString| {
            key_action(w.clone(), st.clone(), "openai", Some(k.to_string()))
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_openai_test(move || key_action(w.clone(), st.clone(), "openai", None));
    }
    for (which, store_key) in [
        ("gemini", KEY_GEMINI),
        ("claude", KEY_CLAUDE),
        ("openai", KEY_OPENAI),
    ] {
        let (w, st) = (weak.clone(), state.clone());
        let handler = move || {
            let _ = st.secrets.delete(store_key);
            st.adapter.refresh_providers();
            ui(&w, move |app| {
                match which {
                    "gemini" => {
                        app.set_gemini_status("No key saved".into());
                        app.set_gemini_connected(false);
                        app.set_gemini_saved(false);
                    }
                    "claude" => {
                        app.set_claude_key_status("No key saved".into());
                        app.set_claude_key_connected(false);
                        app.set_claude_key_saved(false);
                    }
                    _ => {
                        app.set_openai_status("No key saved".into());
                        app.set_openai_connected(false);
                        app.set_openai_saved(false);
                    }
                }
                app.set_notice("Saved key removed from this PC.".into());
            });
        };
        match which {
            "gemini" => app.global::<Desk>().on_gemini_remove(handler),
            "claude" => app.global::<Desk>().on_claude_key_remove(handler),
            _ => app.global::<Desk>().on_openai_remove(handler),
        }
    }

    // ----- live voice + desk mode -----
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_live_start(move || start_live(&w, &st));
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_desk_mic(move || toggle_live(&w, &st));
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_desk_command(move |text: SharedString| {
            let text = text.trim().to_string();
            if text.is_empty() {
                return;
            }
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let msg = st.adapter.execute_goal(&text).unwrap_or_else(|e| e);
                notice(&w, msg);
                let st2 = st.clone();
                ui(&w, move |app| refresh(app, &st2));
            });
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_hotkey_save(move |text: SharedString| {
            let text = text.trim().to_string();
            let registered = hotkey::register(&text, talk_key(&w, &st, &talk_bar));
            if registered.is_ok() {
                let now = hotkey::offered_name(&text);
                ui(&w, move |app| app.set_hotkey_text(now.into()));
            }
            let msg = match registered {
                Ok(msg) => {
                    match st.adapter.set_setting_text("hotkey", &text) {
                        Ok(_) => msg,
                        Err(e) => format!("{text} is active for this session only. Could not save it. {e}"),
                    }
                }
                Err(e) => e,
            };
            ui(&w, move |app| {
                app.set_hotkey_status(msg.clone().into());
                app.set_notice(msg.into());
            });
        });
    }
    {
        let st = state.clone();
        app.global::<Desk>().on_live_stop(move || {
            speech::finish(&st, false);
            if let Some(handle) = st.live.lock().unwrap().as_ref() {
                handle.stop();
            }
        });
    }
    {
        // One Yes/No answers ONE prompt: the brain-loop prompt when
        // it is the one on screen, otherwise the live-voice gate.
        // Answering both would silently approve a prompt the user
        // never saw.
        let st = state.clone();
        app.global::<Desk>().on_confirm_yes(move || {
            if st.adapter.status().confirm_prompt.is_some() {
                st.adapter.answer_confirmation(true);
            } else if let Some(handle) = st.live.lock().unwrap().as_ref() {
                handle.gate.answer(true);
            }
        });
        let st = state.clone();
        app.global::<Desk>().on_confirm_no(move || {
            if st.adapter.status().confirm_prompt.is_some() {
                st.adapter.answer_confirmation(false);
            } else if let Some(handle) = st.live.lock().unwrap().as_ref() {
                handle.gate.answer(false);
            }
        });
    }

    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_clarify_answer(move |answer: SharedString| {
            if answer.trim().is_empty() {
                return;
            }
            let msg = st
                .adapter
                .answer_clarification(&answer)
                .unwrap_or_else(|e| e);
            notice(&w, msg);
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
    }

    jobs::attach(&app, &state);

    // ----- permissions / checklist / settings -----
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_permission_toggled(move |id: SharedString, enabled: bool| {
            if let Err(e) = st.adapter.set_permission(&id, enabled) {
                notice(&w, e);
            }
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_checklist_open(move |id: SharedString| {
            let msg = st
                .adapter
                .open_checklist_item(&id)
                .unwrap_or_else(|e| e);
            notice(&w, msg);
        });
    }
    {
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_setting_toggled(move |key: SharedString, value: bool| {
            if key == "update_check" {
                update::set_wanted(value);
                return;
            }
            match st.adapter.set_setting(&key, value) {
                Ok(()) => {
                    let st2 = st.clone();
                    ui(&w, move |app| refresh(app, &st2));
                }
                Err(e) => notice(&w, e),
            }
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_setting_text(move |key: SharedString, value: SharedString| {
            match st.adapter.set_setting_text(&key, &value) {
                Ok(()) => {
                    let st2 = st.clone();
                    ui(&w, move |app| refresh(app, &st2));
                }
                Err(e) => notice(&w, e),
            }
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_custom_instructions_save(move |text: SharedString| {
            match st.adapter.set_setting_text("custom_instructions", &text) {
                Ok(()) => notice(&w, "Instructions saved.".into()),
                Err(e) => notice(&w, e),
            }
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_pause_resume(move || toggle_pause(&w, &st));
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_cancel_timers(move || {
            let msg = st.adapter.cancel_timer(None).unwrap_or_else(|e| e);
            notice(&w, msg);
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_consent_allow(move || {
            if let Err(error) = st.adapter.set_setting("cloud_screen_consent", true) {
                notice(&w, format!("Could not save your choice. {error}"));
                return;
            }
            ui(&w, |app| app.set_consent_needed(false));
            let requested = std::mem::take(&mut *st.pending_live_consent.lock().unwrap());
            if requested {
                start_live(&w, &st);
            }
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_consent_decline(move || {
            *st.pending_live_consent.lock().unwrap() = false;
            ui(&w, |app| app.set_consent_needed(false));
            notice(
                &w,
                "OK, nothing was sent. Built-in commands still work. You can allow it later in Settings.".into(),
            );
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_practice(move |which: SharedString| {
            let (name, args) = match which.as_str() {
                "timer" => (
                    "timer_set",
                    serde_json::json!({"seconds": 60, "text": "Practice timer"}),
                ),
                "screenshot" => ("screenshot_to_clipboard", serde_json::json!({})),
                "demo" => ("demo", serde_json::json!({})),
                _ => ("system_info", serde_json::json!({})),
            };
            let outcome = st.adapter.dispatch_command(adapter::CommandRequest {
                name: name.to_string(),
                args,
                source: "gui".into(),
            });
            let msg = outcome.message().to_string();
            ui(&w, move |app| app.set_practice_status(msg.into()));
            let st2 = st.clone();
            ui(&w, move |app| refresh(app, &st2));
        });
    }
    // ----- tray + floating bar -----
    if !state.mock {
        let (w, st) = (weak.clone(), state.clone());
        instance::on_show(move || {
            #[cfg(feature = "core")]
            shelf::take_over(&w, &st);
            wake(&st);
            ui(&w, |app| {
                let _ = app.show();
                app.window().set_minimized(false);
                #[cfg(windows)]
                notch::bring_to_front(app.window());
            });
        });
        if let Some(line) = crash::unseen() {
            notice(&weak, line);
        }
    }
    let tray = AppTray::new().ok();
    if let Some(tray) = &tray {
        let bar_weak = bar.as_ref().map(|b| b.as_weak());
        let (w, st) = (weak.clone(), state.clone());
        tray.on_open_app(move || {
            wake(&st);
            // "Open SayDesk" opens the main window; the floating
            // bar comes with it unless the style is Off. (Before,
            // only the bar showed, so a minimized/tray start could
            // never reach the main window.)
            ui(&w, |app| {
                let _ = app.show();
            });
            if float_style() != "Off" {
                if let Some(bw) = &bar_weak {
                    if let Some(bar) = bw.upgrade() {
                        show_floating(&bar);
                    }
                }
            }
        });
        let (w2, st2) = (weak.clone(), state.clone());
        tray.on_stop_task(move || {
            stop_voice_and_visuals(&st2);
            let msg = st2.adapter.stop_current_task().unwrap_or_else(|e| e);
            notice(&w2, msg);
        });
        tray.on_quit_app(|| {
            let _ = slint::quit_event_loop();
        });
    }
    if let Some(bar) = &bar {
        let bar_weak = bar.as_weak();
        bar.on_hide_bar(move || {
            if let Some(bar) = bar_weak.upgrade() {
                if bar.get_notch() || bar.get_mini() {
                    bar.invoke_collapse();
                    return;
                }
                let pos = bar.window().position();
                save_floating_pos(pos.x, pos.y);
                let _ = bar.hide();
            }
        });
        let bar_weak = bar.as_weak();
        bar.on_drag_by(move |dx: f32, dy: f32| {
            // The notch moves along the top edge; Follow cursor
            // positions itself.
            if float_style() == "Notch pill" {
                if let Some(bar) = bar_weak.upgrade() {
                    notch::nudge(&bar, dx);
                }
                return;
            }
            if !matches!(float_style(), "Floating bar" | "Top bar" | "Minimal") {
                return;
            }
            if let Some(bar) = bar_weak.upgrade() {
                let pos = bar.window().position();
                let scale = bar.window().scale_factor();
                let nx = pos.x + (dx * scale) as i32;
                let ny = pos.y + (dy * scale) as i32;
                if bar.get_mini() {
                    place_mini(&bar, nx, ny);
                    let pos = bar.window().position();
                    save_pref("minimal_pos", &format!("{},{}", pos.x, pos.y));
                    return;
                }
                bar.window().set_position(slint::WindowPosition::Physical(
                    slint::PhysicalPosition::new(nx, ny),
                ));
                save_floating_pos(nx, ny);
            }
        });
        let (w, st) = (weak.clone(), state.clone());
        bar.on_mic(move || toggle_live(&w, &st));
        let draw_app = weak.clone();
        let draw_state = state.clone();
        bar.on_draw(move || {
            if draw_state.adapter.status().brain_running || draw_state.live.lock().unwrap().is_some()
                || draw_state.recording.lock().unwrap().is_some() {
                notch::error("Finish voice and desktop tasks before drawing.");
                return;
            }
            drawing::launch(&draw_app);
        });
        let (w, st) = (weak.clone(), state.clone());
        bar.on_command(move |text: SharedString| {
            let text = text.trim().to_string();
            if text.is_empty() {
                return;
            }
            let (w, st) = (w.clone(), st.clone());
            std::thread::spawn(move || {
                let msg = st.adapter.execute_goal(&text).unwrap_or_else(|e| e);
                notice(&w, msg.clone());
                // The panel may be closed by now: open it with the
                // result, whatever it is.
                notch::say(msg);
                let st2 = st.clone();
                ui(&w, move |app| refresh(app, &st2));
            });
        });
        let (w, st) = (weak.clone(), state.clone());
        bar.on_stop_task(move || {
            stop_voice_and_visuals(&st);
            let msg = st.adapter.stop_current_task().unwrap_or_else(|e| e);
            notice(&w, msg);
        });
        let (w, st) = (weak.clone(), state.clone());
        bar.on_pause_resume(move || toggle_pause(&w, &st));
        let (w, st) = (weak.clone(), state.clone());
        let bar_weak = bar.as_weak();
        bar.on_esc_pressed(move || {
            handle_escape(&w, &st, &Some(bar_weak.clone()), true);
        });
        let (w, st) = (weak.clone(), state.clone());
        bar.on_confirm_yes(move || {
            if st.adapter.status().confirm_prompt.is_some() {
                st.adapter.answer_confirmation(true);
            } else if let Some(handle) = st.live.lock().unwrap().as_ref() {
                handle.gate.answer(true);
            }
            ui(&w, |app| app.set_confirm_prompt("".into()));
        });
        let (w, st) = (weak.clone(), state.clone());
        bar.on_confirm_no(move || {
            if st.adapter.status().confirm_prompt.is_some() {
                st.adapter.answer_confirmation(false);
            } else if let Some(handle) = st.live.lock().unwrap().as_ref() {
                handle.gate.answer(false);
            }
            ui(&w, |app| app.set_confirm_prompt("".into()));
        });
        let w = weak.clone();
        bar.on_open_app(move || {
            ui(&w, |app| {
                let _ = app.show();
            });
        });
    }


    // ----- wizard / theme / floating style -----
    {
        let theme = load_pref("theme").unwrap_or_else(|| "Dark".into());
        apply_theme(&app, &theme);
        let style = float_style();
        app.set_float_style(style.into());
        if let Some(bar) = &bar {
            apply_float_style(bar, style, false);
        }
        if load_pref("wizard_done").as_deref() != Some("1") && !state.mock {
            app.set_wizard_open(true);
        }
        if std::env::var("SAYDESK_SHOT_WIZARD").is_ok() {
            app.set_wizard_open(true);
            if let Ok(step) = std::env::var("SAYDESK_SHOT_WIZARD_STEP") {
                app.set_wizard_step(step.parse().unwrap_or(0));
            }
        }
        state.wizard.lock().unwrap().sync_from_ui(
            app.get_wizard_open(),
            app.get_wizard_step(),
        );
        let w = weak.clone();
        app.global::<Desk>().on_language_picked(move |picked: SharedString| {
            save_pref("language", &picked);
            ui(&w, move |app| {
                language::teach(&app.global::<Words>());
                app.set_ui_language(picked);
                apply_theme(app, &app.get_theme_name());
            });
        });
        let w = weak.clone();
        app.global::<Desk>().on_wizard_theme(move |name: SharedString| {
            save_pref("theme", &name);
            ui(&w, move |app| apply_theme(app, &name));
        });
        let w = weak.clone();
        let bar_weak = bar.as_ref().map(|b| b.as_weak());
        app.global::<Desk>().on_wizard_float_style(move |name: SharedString| {
            save_pref("float_style", &name);
            let name2 = name.clone();
            ui(&w, move |app| app.set_float_style(name2));
            if let Some(bw) = &bar_weak {
                if let Some(bar) = bw.upgrade() {
                    // Show the chosen style at once so the pick is
                    // visible: notch collapses to its pill at the
                    // top centre, the rest open where they live.
                    apply_float_style(&bar, &name, true);
                }
            }
        });
        // Navigation only. There is deliberately no "leave the
        // wizard for a page" callback: Connect AI, the mic test
        // and the pair QR all happen inside their wizard steps
        // (reusing the page callbacks), and only Finish on the
        // last step exits and sets wizard_done. That callback was
        // the bug: pressing Connect closed setup for good.
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_wizard_next(move || {
            wizard_transition(&w, &st, wizard::WizardFlow::next, false)
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_wizard_back(move || {
            wizard_transition(&w, &st, wizard::WizardFlow::back, false)
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_wizard_skip(move || {
            wizard_transition(&w, &st, wizard::WizardFlow::skip, false)
        });
        let (w, st) = (weak.clone(), state.clone());
        app.global::<Desk>().on_wizard_finish(move || {
            wizard_transition(&w, &st, wizard::WizardFlow::finish, true)
        });
        if let Some(bar) = &bar {
            start_cursor_follow(bar.as_weak());
        }
    }

    // Close button hides to tray (if that setting is on).
    {
        let st = state.clone();
        app.window().on_close_requested(move || {
            speech::finish(&st, true);
            if st.adapter.settings().close_to_tray {
                slint::CloseRequestResponse::HideWindow
            } else {
                let _ = slint::quit_event_loop();
                slint::CloseRequestResponse::HideWindow
            }
        });
    }

    // Refresh status/activity every few seconds. A waiting question
    // is shown by the notch at once (notch.rs), whatever the style.
    let timer = slint::Timer::default();
    {
        let (w, st) = (weak.clone(), state.clone());
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_secs(3),
            move || {
                // Nobody sees a window that is closed to the tray.
                if let Some(app) = w.upgrade().filter(|app| app.window().is_visible()) {
                    refresh(&app, &st);
                }
            },
        );
    }

    // Screenshot harness (QA): SAYDESK_SHOT_PAGE=0..7, SAYDESK_SHOT_BAR=1
    if let Ok(p) = std::env::var("SAYDESK_SHOT_PAGE") {
        if let Ok(p) = p.parse::<i32>() {
            app.set_page(p);
        }
    }
    if std::env::var("SAYDESK_SHOT_BAR").is_ok() {
        if let Some(bar) = &bar {
            show_floating(bar);
        }
    }
    // The notch is SayDesk's place on the screen: it is there after a
    // quiet start with Windows too. The other styles wait to be called.
    if matches!(float_style(), "Notch pill" | "Minimal") || (!minimized && float_style() != "Off") {
        if let Some(bar) = &bar {
            show_floating(bar);
        }
    }
    // Until "Quit": SayDesk also works while no window is open, in the
    // tray or switched off.
    if !minimized {
        app.show().expect("app failed to run");
    }
    slint::run_event_loop_until_quit().expect("event loop failed");
    // Keep tray/bar/timer alive for the whole run.
    drop(timer);
    drop(tray);
    drop(bar);
    drop(overlay);
    drop(captions);
}

/// Add what was said and return that speaker's whole last line.
fn push_transcript(app: &AppWindow, state: &AppState, who: &str, text: String) -> String {
    let mut rows = state.transcript.lock().unwrap();
    // Merge streaming chunks into the last line from the same speaker.
    if let Some(last) = rows.last_mut() {
        if last.who == who {
            let merged = format!("{}{}", last.text, text);
            last.text = merged.clone().into();
            let model: Vec<TranscriptItem> = rows.clone();
            app.set_transcript(ModelRc::new(VecModel::from(model)));
            return merged;
        }
    }
    rows.push(TranscriptItem {
        who: who.into(),
        text: text.clone().into(),
        mine: who == "You",
    });
    if rows.len() > 60 {
        let excess = rows.len() - 60;
        rows.drain(0..excess);
    }
    let model: Vec<TranscriptItem> = rows.clone();
    app.set_transcript(ModelRc::new(VecModel::from(model)));
    text
}

#[cfg(test)]
mod float_style_tests {
    use super::{normalize_float_style, top_center_x};

    #[test]
    fn notch_pill_is_the_default() {
        assert_eq!(normalize_float_style(None), "Notch pill");
        assert_eq!(normalize_float_style(Some("")), "Notch pill");
        assert_eq!(normalize_float_style(Some("bogus")), "Notch pill");
    }

    #[test]
    fn saved_styles_are_respected() {
        for style in [
            "Notch pill",
            "Minimal",
            "Follow cursor",
            "Floating bar",
            "Top bar",
            "Off",
        ] {
            assert_eq!(normalize_float_style(Some(style)), style);
        }
    }

    #[test]
    fn notch_centres_on_screen_at_any_scale() {
        // Collapsed pill (212) and expanded window (540) on 1920.
        assert_eq!(top_center_x(1920, 212.0, 1.0), 854);
        assert_eq!(top_center_x(1920, 540.0, 1.0), 690);
        // 150% scaling: physical width grows, centre stays put.
        assert_eq!(top_center_x(2880, 540.0, 1.5), 1035);
        assert_eq!(top_center_x(1366, 212.0, 1.25), 551);
    }
}
