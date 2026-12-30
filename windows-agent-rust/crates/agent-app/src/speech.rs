//! Speech without Gemini Live: a model on this PC, or the user's own
//! OpenAI or Groq key. Recording ends by itself when the user stops
//! talking, and the words run like a typed command. PCM stays in memory.
use slint::ComponentHandle;
use super::{live, notch, providers, ui, AppState, AppWindow, Desk, LiveState, SharedString, Weak};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, atomic::{AtomicU32, AtomicU8, Ordering}};
use std::time::{Duration, Instant};

pub type Recording = Arc<AtomicU8>;
const FINISH: u8 = 1;
const CANCEL: u8 = 2;
const LIMIT: usize = 180 * 16000;

fn root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .unwrap_or_else(|| super::prefs::folder()).join("SayDesk/speech")
}

fn model(name: &str) -> Option<&'static str> {
    match name { "Whisper Base" => Some("base"), "Whisper Small" => Some("small"), "Whisper Bengali" => Some("bengali"), _ => None }
}

fn ready(id: &str) -> bool {
    root().join("b5907/Release/whisper-cli.exe").is_file()
        && root().join(format!("{id}.bin")).is_file()
}

fn describe(app: &AppWindow, name: &str) {
    app.set_voice_engine(name.into());
    app.global::<Desk>().set_hears_ahead(ready("base") || ready("small"));
    let bangla = app.get_speech_language() == "bn";
    app.set_local_status(match (model(name).is_some_and(ready), name) {
        (true, "Whisper Bengali") => "Ready. Press Talk and speak Bangla; it runs when you stop talking.",
        (true, _) if bangla && ready("bengali") => "Ready. For Bangla it uses the Bangla model by itself.",
        (true, _) if bangla => "This model does not understand Bangla. Choose Bangla and download it.",
        (true, _) => "Ready. Press Talk and speak; it runs when you stop talking.",
        (false, "Whisper Bengali") => "For Bangla speech without internet or a key. Download it once.",
        (false, _) => "For English speech without internet or a key. Download it once.",
    }.into());
}

/// Who turns the recording into words.
#[derive(Clone, Debug, PartialEq)]
enum Ears {
    Here(&'static str),
    Cloud { base: String, model: &'static str, key: String },
}

/// The model on this PC that fits: Base and Small write Bangla as
/// nonsense, so Bangla goes to the Bengali one when it is there.
fn best_here(chosen: Option<&'static str>, language: &str, ready: impl Fn(&str) -> bool) -> Option<&'static str> {
    if language == "bn" && chosen != Some("bengali") && ready("bengali") {
        return Some("bengali");
    }
    match chosen {
        Some(id) => ready(id).then_some(id),
        None if language == "bn" => None,
        None => ["small", "base"].into_iter().find(|id| ready(id)),
    }
}

/// The user's own key of a provider that also understands speech.
fn cloud(secrets: &Arc<dyn providers::SecretStore>) -> Option<Ears> {
    if let Some((custom, key)) = providers::openai_compat::connected_custom(secrets) {
        let host = providers::openai_compat::host_of(&custom.base_url);
        let model = match host.as_str() {
            "api.groq.com" => Some("whisper-large-v3-turbo"),
            "api.openai.com" => Some("gpt-4o-mini-transcribe"),
            _ => None,
        };
        if let Some(model) = model {
            return Some(Ears::Cloud { base: custom.base_url, model, key });
        }
    }
    let key = secrets.get(providers::secret_store::KEY_OPENAI).filter(|k| !k.trim().is_empty())?;
    Some(Ears::Cloud { base: "https://api.openai.com/v1".into(), model: "gpt-4o-mini-transcribe", key })
}

pub fn bind(app: &AppWindow) {
    let saved = super::load_pref("voice_engine").unwrap_or_default();
    if let Some(language) = super::load_pref("speech_language").filter(|s| matches!(s.as_str(), "bn" | "en" | "auto")) {
        app.set_speech_language(language.into());
    }
    app.global::<Desk>().set_hears_ahead(ready("base") || ready("small"));
    if model(&saved).is_some() { describe(app, &saved); }
    app.set_check_words(super::load_pref("check_words").as_deref() == Some("1"));
    app.global::<Desk>().on_set_check_words(|on| super::save_pref("check_words", if on { "1" } else { "0" }));
    let w = app.as_weak();
    app.global::<Desk>().on_select_language(move |language| {
        if let Some(app) = w.upgrade() {
            super::save_pref("speech_language", &language);
            app.set_speech_language(language);
            describe(&app, &app.get_voice_engine());
        }
    });
    let w = app.as_weak();
    app.global::<Desk>().on_select_engine(move |engine| {
        if let Some(app) = w.upgrade() {
            if app.get_live_on() || app.get_installing_speech() { return; }
            describe(&app, &engine);
            super::save_pref("voice_engine", &engine);
        }
    });
    let w = app.as_weak();
    app.global::<Desk>().on_install_speech(move |name| {
        let Some(id) = model(&name) else { return };
        let Some(app) = w.upgrade() else { return };
        if app.get_installing_speech() || app.get_live_on() { return; }
        app.set_installing_speech(true);
        app.set_local_status("Downloading and verifying speech files. Keep SayDesk open…".into());
        let w = w.clone();
        std::thread::spawn(move || {
            let ok = providers::quiet_command("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", include_str!("speech_install.ps1")])
                .env("SAYDESK_MODEL", id).env("SAYDESK_SPEECH_DIR", root())
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                .status().is_ok_and(|s| s.success()) && ready(id);
            ui(&w, move |app| {
                app.set_installing_speech(false);
                if ok { describe(app, &app.get_voice_engine()); }
                else { app.set_local_status("Setup failed. Check space and access to GitHub and Hugging Face, then retry.".into()); }
            });
        });
    });
    let w = app.as_weak();
    app.global::<Desk>().on_clear_draft(move || {
        if let Some(app) = w.upgrade() {
            app.set_voice_draft(SharedString::default());
            app.set_reviewing_voice(false);
        }
    });
    let w = app.as_weak();
    app.global::<Desk>().on_run_draft(move || {
        if let Some(app) = w.upgrade() {
            let text = app.get_voice_draft();
            if !app.get_reviewing_voice() || text.trim().is_empty() || app.get_live_on() { return; }
            app.global::<Desk>().invoke_clear_draft();
            app.global::<Desk>().invoke_desk_command(text);
        }
    });
}

pub fn finish(state: &AppState, cancel: bool) -> bool {
    let guard = state.recording.lock().unwrap();
    let Some(flag) = guard.as_ref() else { return false };
    if cancel { flag.store(CANCEL, Ordering::Release); }
    else { let _ = flag.compare_exchange(0, FINISH, Ordering::AcqRel, Ordering::Acquire); }
    true
}

fn show(app: &AppWindow) {
    app.set_page(3);
    app.set_wizard_open(false);
    let _ = app.show();
    app.window().set_minimized(false);
}

// Called on the Slint thread. Never fall back to a cloud microphone when
// the user has selected a local engine, even when setup is incomplete.
pub fn start(w: &Weak<AppWindow>, st: &Arc<AppState>) -> bool {
    let Some(app) = w.upgrade() else { return true };
    let chosen = model(&app.get_voice_engine());
    let private = st.adapter.settings().private_mode;
    let gemini = st.secrets.get(super::KEY_GEMINI).is_some_and(|k| !k.trim().is_empty());
    if chosen.is_none() && gemini && !private { return false; }
    let language = if chosen == Some("bengali") { "bn".to_string() } else { app.get_speech_language().to_string() };
    let ears = match best_here(chosen, &language, ready) {
        Some(id) => Some(Ears::Here(id)),
        None if chosen.is_none() && !private => cloud(&st.secrets),
        None => None,
    };
    let stop = |message: &str| {
        show(&app);
        app.set_live_status(message.into());
        app.set_notice(message.into());
        notch::error(message);
        true
    };
    if app.get_installing_speech() { return stop("The voice model is still downloading."); }
    if app.get_reviewing_voice() { return stop("Run or discard the words above first."); }
    let Some(ears) = ears else {
        return stop("This PC cannot listen yet: download a voice model here, or add a Gemini, OpenAI or Groq key under AI.");
    };
    if chosen.is_some_and(|c| c != "bengali") && language == "bn" && ears != Ears::Here("bengali") {
        return stop("This model does not understand Bangla. Choose Bangla and download it.");
    }
    if matches!(ears, Ears::Cloud { .. }) && !st.adapter.settings().cloud_screen_consent {
        *st.pending_live_consent.lock().unwrap() = true;
        app.set_consent_needed(true);
        let _ = app.show();
        return true;
    }
    let flag = Arc::new(AtomicU8::new(0));
    *st.recording.lock().unwrap() = Some(flag.clone());
    app.set_live_on(true);
    app.set_live_state("Listening".into());
    app.set_live_status("Speak now. It runs when you stop talking.".into());
    notch::live(LiveState::Listening);
    if super::float_style() == "Off" { show(&app); }
    let check = app.get_check_words();
    let (w, st) = (w.clone(), st.clone());
    std::thread::spawn(move || {
        let result = capture(&w, &flag).and_then(|samples| {
            ui(&w, |app| {
                app.set_live_state("Transcribing".into());
                app.set_live_status("Writing down what you said…".into());
                notch::live(LiveState::Thinking);
            });
            match &ears {
                Ears::Here(id) => transcribe(&root(), id, &language, samples, &flag),
                Ears::Cloud { base, model, key } => ask_cloud(base, model, key, &language, &samples),
            }
        });
        ui(&w, move |app| {
            st.recording.lock().unwrap().take();
            super::set_muted(app, false);
            notch::live(LiveState::Stopped);
            app.set_live_on(false);
            app.set_live_state("Stopped".into());
            app.set_live_level(0.0);
            if flag.load(Ordering::Acquire) == CANCEL {
                app.set_live_status("Dictation discarded.".into());
                return;
            }
            match result {
                Ok(text) => run_words(app, st, text, check),
                Err(msg) => {
                    app.set_live_status(msg.clone().into());
                    app.set_notice(msg.clone().into());
                    notch::error(&msg);
                }
            }
        });
    });
    true
}

/// Do what was said, or show it first when the user wants to check.
fn run_words(app: &AppWindow, st: Arc<AppState>, text: String, check: bool) {
    if check {
        show(app);
        app.set_voice_draft(text.into());
        app.set_reviewing_voice(true);
        app.set_live_status("Check the words above, then run them.".into());
        return;
    }
    app.set_live_status(format!("You said: {text}").into());
    notch::say(format!("You said: {text}"));
    let w = app.as_weak();
    std::thread::spawn(move || {
        let answer = st.adapter.execute_goal(&text).unwrap_or_else(|e| e);
        notch::say(answer.clone());
        super::notice(&w, answer);
        ui(&w, move |app| super::refresh(app, &st));
    });
}

/// Which switching-on of "Hey SayDesk" counts; an older one stops.
static CALL_TURN: AtomicU32 = AtomicU32::new(0);

/// "Hey SayDesk", if the user switched it on.
pub fn bind_call(app: &AppWindow, st: &Arc<AppState>) {
    let desk = app.global::<Desk>();
    let on = super::load_pref("hey_saydesk").as_deref() == Some("1");
    desk.set_hey_on(on);
    if on && !st.mock { wait_for_call(app.as_weak(), st.clone()); }
    let (w, st) = (app.as_weak(), st.clone());
    desk.on_set_hey(move |on| {
        super::save_pref("hey_saydesk", if on { "1" } else { "0" });
        if on { wait_for_call(w.clone(), st.clone()); } else { CALL_TURN.fetch_add(1, Ordering::AcqRel); }
    });
}

/// Switched off, the ear waits for "SayDesk on" even when "Hey SayDesk"
/// is not used. True when this PC can hear that.
pub fn wait_to_be_switched_on(w: &Weak<AppWindow>, st: &Arc<AppState>) -> bool {
    let can = quick_listener().is_some();
    if can { wait_for_call(w.clone(), st.clone()); }
    can
}

/// On again: back to what the user chose.
pub fn switched_on(w: &Weak<AppWindow>, st: &Arc<AppState>) {
    if super::load_pref("hey_saydesk").as_deref() == Some("1") { wait_for_call(w.clone(), st.clone()); }
    else { CALL_TURN.fetch_add(1, Ordering::AcqRel); }
}

fn wait_for_call(w: Weak<AppWindow>, st: Arc<AppState>) {
    let turn = CALL_TURN.fetch_add(1, Ordering::AcqRel) + 1;
    let on = move || CALL_TURN.load(Ordering::Acquire) == turn;
    std::thread::spawn(move || while on() {
        // The microphone is closed while a talk uses it, and while the PC
        // is locked: whoever stands there then is not signed in.
        let free = || {
            st.live.lock().unwrap().is_none()
                && st.recording.lock().unwrap().is_none()
                && !matches!(st.adapter.status().pc_state.as_str(), "locked" | "sleeping")
        };
        let words = match quick_listener() {
            Some(listener) if free() => {
                let off = st.adapter.asleep();
                let called = if off { live::called::Called::while_off(listener) } else { live::called::Called::new(listener) };
                listen_for_call(called, &|| on() && free() && st.adapter.asleep() == off)
            }
            _ => None,
        };
        let Some(words) = words else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        if st.adapter.asleep() {
            st.adapter.set_power(true);
            continue;
        }
        let st2 = st.clone();
        ui(&w, move |app| {
            if words.trim().is_empty() {
                super::start_live(&app.as_weak(), &st2);
            } else {
                run_words(app, st2.clone(), words, app.get_check_words());
            }
        });
        // Time for the talk to begin and take the microphone.
        std::thread::sleep(Duration::from_secs(2));
    });
}

/// Until the name is said (`Some`), or something else needs the
/// microphone (`None`).
fn listen_for_call(mut called: live::called::Called, go_on: &dyn Fn() -> bool) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(512);
    let _mic = live::audio::AudioIo::microphone(tx).ok()?;

    let mut looked = Instant::now();
    let mut last = looked;
    loop {
        if looked.elapsed() >= Duration::from_millis(700) {
            if !go_on() { return None; }
            looked = Instant::now();
        }
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(sound) => {
                last = Instant::now();
                if let Some(rest) = called.hear(&sound) { return Some(rest); }
            }
            // Unplugged, or taken away: open it anew.
            Err(_) if last.elapsed().as_secs() >= 5 => return None,
            Err(_) => {}
        }
    }
}

fn capture(w: &Weak<AppWindow>, flag: &Recording) -> Result<Vec<i16>, String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(128);
    if flag.load(Ordering::Acquire) != 0 { return Err("Dictation ended before recording started.".into()); }
    let _mic = live::audio::AudioIo::start(tx)?;
    let mut pcm = Vec::new();
    let start = Instant::now();
    let mut meter = start;
    let mut last = start;
    let mut peak = 0f32;
    let mut end = EndOfSpeech::default();
    while flag.load(Ordering::Acquire) == 0 && pcm.len() < LIMIT && start.elapsed().as_secs() < 180 {
        if let Ok(block) = rx.recv_timeout(Duration::from_millis(80)) {
            last = Instant::now();
            // Muted: wait, and do not take the silence for the end.
            if live::audio::muted() { continue; }
            let level = live::audio::level(&block);
            peak = peak.max(level);
            if end.over(level, block.len()) {
                break;
            }
            if meter.elapsed().as_millis() >= 80 {
                ui(w, move |app| { app.set_live_level(level); notch::level(level); });
                meter = last;
            }
            pcm.extend(block);
        } else if last.elapsed().as_secs() >= 4 {
            return Err("The microphone stopped delivering audio. Check Windows input settings.".into());
        }
    }
    if flag.load(Ordering::Acquire) == CANCEL { return Err("Cancelled".into()); }
    if pcm.len() < 4000 || !end.heard && peak < 0.02 {
        return Err("I heard nothing. Speak closer to the microphone, or check it in Windows sound settings.".into());
    }
    Ok(pcm)
}

/// Knows when the user has finished: they spoke, and then it was as
/// quiet as the room for a moment. A room is never fully quiet, so its
/// own noise is the measure.
#[derive(Default)]
struct EndOfSpeech {
    room: Option<f32>,
    loud: usize,
    quiet: usize,
    waited: usize,
    heard: bool,
}
impl EndOfSpeech {
    fn over(&mut self, level: f32, samples: usize) -> bool {
        let room = self.room.map_or(level, |r| if level < r { level } else { r + (level - r) * 0.004 });
        self.room = Some(room);
        if level > (room * 3.0).max(0.008) {
            self.loud += samples;
            self.quiet = 0;
            self.heard |= self.loud > 16_000 / 4;
        } else {
            self.quiet += samples;
            if !self.heard && self.quiet > 8_000 {
                self.loud = 0; // a click or a cough
            }
        }
        self.waited += samples;
        // One and a half seconds after the last word; nobody there: ten.
        if self.heard { self.quiet > 24_000 } else { self.waited > 160_000 }
    }
}

/// The same recording, heard by the user's own provider.
fn ask_cloud(base: &str, model: &str, key: &str, language: &str, pcm: &[i16]) -> Result<String, String> {
    const EDGE: &str = "saydesk-7f3a1c9e2b";
    let mut body = Vec::new();
    let mut field = |name: &str, value: &str| {
        body.extend(format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    };
    field("model", model);
    field("response_format", "json");
    if language != "auto" { field("language", language); }
    body.extend(format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\nContent-Type: audio/wav\r\n\r\n").bytes());
    body.extend(wave(pcm));
    body.extend(format!("\r\n--{EDGE}--\r\n").bytes());
    let answer = providers::call_with_retry("Speech", key, &|_| {}, || {
        ureq::post(&format!("{}/audio/transcriptions", base.trim_end_matches('/')))
            .set("Authorization", &format!("Bearer {}", key.trim()))
            .set("Content-Type", &format!("multipart/form-data; boundary={EDGE}"))
            .timeout(Duration::from_secs(40))
            .send_bytes(&body)
    })?;
    let said: serde_json::Value = answer.into_json().map_err(|_| "The speech answer was not clear.")?;
    clean(said["text"].as_str().unwrap_or(""))
}

/// Only what was said: no sound names like "[music]".
fn clean(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if !out.chars().any(char::is_alphanumeric) {
        return Err("I could not make out any words. Try again, a little slower.".into());
    }
    Ok(out)
}

/// Whisper always listens to 30 seconds. For a short command most of
/// that is empty, and leaving it out is much faster. In steps of 20 ms.
fn window(samples: usize) -> usize {
    ((samples / 320) + 200).next_multiple_of(64).clamp(384, 1500)
}

fn wave(pcm: &[i16]) -> Vec<u8> {
    let size = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(size + 36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for n in [16u32, 0x00010001, 16000, 32000, 0x00100002] { out.extend_from_slice(&n.to_le_bytes()); }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    for v in pcm { out.extend_from_slice(&v.to_le_bytes()); }
    out
}

/// The fastest model that is on this PC, for hearing the first words
/// while the user still talks. `None` = none was downloaded. The one
/// for Bangla needs over 3 seconds for 2 seconds of sound, so by then
/// the sentence is over; it is not used here.
pub fn quick_listener() -> Option<live::Listener> {
    let id = ["base", "small"].into_iter().find(|id| ready(id))?;
    Some(Arc::new(move |sound| {
        transcribe(&root(), id, "en", sound, &Arc::new(AtomicU8::new(FINISH))).ok()
    }))
}

fn transcribe(dir: &Path, id: &str, language: &str, samples: Vec<i16>, flag: &Recording) -> Result<String, String> {
    let mut command = providers::quiet_command(dir.join("b5907/Release/whisper-cli.exe"));
    // Keep non-ASCII profile names out of the CLI's narrow argument parser.
    command.current_dir(dir).arg("-m").arg(format!("{id}.bin"));
    if id == "bengali" {
        command.args(["-l", "bn", "-bs", "1", "-bo", "1", "-nf"]);
    } else {
        command.args(["-l", language]);
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8).to_string();
    let window = window(samples.len()).to_string();
    // With stdin, whisper.cpp requires an explicit stdout writer.
    let mut child = command
        .args(["-t", &threads, "-ac", &window, "-sns", "-ng", "-nt", "-np", "-otxt", "-of", "-", "-f", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| "Could not start Whisper. Check the downloaded runtime.")?;
    let mut pipe = child.stdin.take().unwrap();
    let out = child.stdout.take().unwrap();
    let writer = std::thread::spawn(move || pipe.write_all(&wave(&samples)));
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        out.take(256 * 1024).read_to_string(&mut s).map(|_| s)
    });
    let now = Instant::now();
    loop {
        if flag.load(Ordering::Acquire) == CANCEL || now.elapsed().as_secs() > 240 {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Local transcription cancelled or timed out.".into());
        }
        if let Some(status) = child.try_wait().map_err(|_| "Whisper stopped unexpectedly.")? {
            if !status.success() || !matches!(writer.join(), Ok(Ok(()))) {
                return Err("Whisper could not read this recording. Verify the model and try again.".into());
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let text = reader.join().map_err(|_| "Transcription failed.")?.map_err(|_| "Unreadable transcription.")?;
    clean(&text)
}

/// The user talks, thinks for a moment, talks on, and stops.
#[test]
fn recording_ends_when_the_user_stops_talking() {
    let block = 1_600; // a tenth of a second
    let mut end = EndOfSpeech::default();
    let mut run = |level: f32, tenths: usize| (0..tenths).any(|_| end.over(level, block));
    assert!(!run(0.004, 20), "a quiet room is waited in");
    assert!(!run(0.12, 15) && !run(0.005, 10) && !run(0.1, 10), "a pause to think is not the end");
    assert!(!run(0.005, 14));
    assert!(run(0.005, 3));
    let mut nobody = EndOfSpeech::default();
    assert_eq!((0..200).position(|_| nobody.over(0.004, block)), Some(100));
    assert!(!nobody.heard);
}

#[test]
fn bangla_goes_to_the_model_that_knows_it() {
    let all = |_: &str| true;
    assert_eq!(best_here(Some("base"), "bn", all), Some("bengali"));
    assert_eq!(best_here(Some("base"), "en", all), Some("base"));
    assert_eq!(best_here(None, "auto", |id| id == "base"), Some("base"));
    assert_eq!(best_here(None, "bn", |id| id == "base"), None);
    assert_eq!(best_here(Some("small"), "en", |id| id == "base"), None);
    assert_eq!(clean(" [music] ক্রোম খোলো (noise)\n").as_deref(), Ok("ক্রোম খোলো"));
    assert!(clean("[BLANK_AUDIO]").is_err());
    assert_eq!((window(16_000), window(16_000 * 60)), (384, 1500));
}

/// How good and how fast are the models on real recordings?
/// SAYDESK_SPEECH = folder with the models, SAYDESK_WAVS = "id lang file;...".
#[cfg(windows)]
#[test]
#[ignore = "needs the downloaded models and some recordings"]
fn real_recordings_are_understood() {
    let dir = PathBuf::from(std::env::var_os("SAYDESK_SPEECH").unwrap());
    for job in std::env::var("SAYDESK_WAVS").unwrap().split(';') {
        let [id, language, file] = job.split(' ').collect::<Vec<_>>()[..] else { panic!("{job}") };
        let bytes = std::fs::read(file).unwrap();
        let rate = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
        let rate = if rate == 0 { 24_000 } else { rate }; // raw speech with an empty header
        let pcm: Vec<i16> = bytes[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let pcm = live::audio::resample(&pcm, rate, 16_000);
        let (seconds, began) = (pcm.len() as f32 / 16_000.0, Instant::now());
        let said = transcribe(&dir, id, language, pcm, &Arc::new(AtomicU8::new(FINISH)));
        println!("{id} {file} {seconds:.1}s of speech in {:.1}s: {said:?}", began.elapsed().as_secs_f32());
    }
}

#[test]
fn speech_input_is_pcm16_mono() {
    let bytes = wave(&[0,0,0]);
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(bytes.len(), 50);
    assert_eq!(&bytes[24..28], &16000u32.to_le_bytes());
    assert_eq!(model("Whisper Small"), Some("small"));
    assert_eq!(model("Gemini Live"), None);
}
#[cfg(windows)]
#[test]
#[ignore = "requires the downloaded QA model and runtime"]
fn speech_runtime_accepts_in_memory_stream() {
    let path = PathBuf::from(std::env::var_os("SAYDESK_SPEECH_TEST").unwrap());
    let bytes = std::fs::read(path.join("test-en.pcm")).expect("16 kHz mono PCM16 from the whisper.cpp JFK fixture");
    let input = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let result = transcribe(&path, "base", "en", input, &Arc::new(AtomicU8::new(FINISH))).unwrap();
    assert!(result.to_lowercase().contains("country"), "transcript was not returned on stdout");
}
