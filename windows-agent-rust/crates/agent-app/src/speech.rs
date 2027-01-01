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
            // The user chose: no need to ask who should listen.
            super::save_pref("who_listens", "1");
            app.global::<Desk>().set_offer_gemini_voice(false);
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
//
// `head`: what was said before this, right after "Hey SayDesk". It is
// taken only when this one does the listening.
pub fn start(w: &Weak<AppWindow>, st: &Arc<AppState>, head: &mut Option<live::Overture>) -> bool {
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
    let (w, st, head) = (w.clone(), st.clone(), head.take());
    std::thread::spawn(move || {
        // On this PC the parts between two pauses are read while the user
        // still talks; the last word is then the only one to wait for.
        let mut parts = match &ears {
            Ears::Here(id) => {
                super::whisper::warm_up(&root(), id);
                Some(Parts::new(id, language.clone(), flag.clone()))
            }
            Ears::Cloud { .. } => None,
        };
        let called = head.is_some();
        let result = capture(&w, &flag, parts.as_mut(), head).and_then(|samples| {
            ui(&w, |app| {
                app.set_live_state("Transcribing".into());
                app.set_live_status("Writing down what you said…".into());
                notch::live(LiveState::Thinking);
            });
            match (&ears, parts) {
                (Ears::Cloud { base, model, key }, _) => ask_cloud(base, model, key, &language, &samples),
                (_, Some(parts)) => parts.finish(samples),
                (Ears::Here(id), None) => transcribe(&root(), id, &language, samples, &flag),
            }
        });
        let result = result.map(|text| if called { live::called::without_name(&text) } else { text });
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
                // Only the name after all: now listen for the command.
                Ok(text) if text.trim().is_empty() => super::start_live(&app.as_weak(), &st),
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
        let bar = match st.adapter.offers().first() {
            Some(next) => format!("{answer}\nNext? Say \"yes\": {next}"),
            None => answer.clone(),
        };
        notch::say(bar);
        super::notice(&w, answer);
        ui(&w, move |app| super::refresh(app, &st));
    });
}

/// Which switching-on of "Hey SayDesk" counts; an older one stops.
static CALL_TURN: AtomicU32 = AtomicU32::new(0);

/// A Gemini key is there, but the small model on this PC listens, and it
/// understands far less. Ask once who should, and never switch a
/// microphone to the cloud without that answer.
pub fn offer_gemini(app: &AppWindow, st: &AppState) {
    let here = model(&app.get_voice_engine()).is_some();
    let gemini = st.secrets.get(super::KEY_GEMINI).is_some_and(|k| !k.trim().is_empty());
    let asked = super::load_pref("who_listens").as_deref() == Some("1");
    let desk = app.global::<Desk>();
    desk.set_offer_gemini_voice(here && gemini && !asked && !st.adapter.settings().private_mode);
}

/// "Hey SayDesk", if the user switched it on.
pub fn bind_call(app: &AppWindow, st: &Arc<AppState>) {
    let desk = app.global::<Desk>();
    let on = super::load_pref("hey_saydesk").as_deref() == Some("1");
    desk.set_hey_on(on);
    let learned: Vec<String> = super::load_pref("hey_learned").unwrap_or_default().split(',').filter(|s| s.len() > 2).map(str::to_string).collect();
    desk.set_hey_taught(!learned.is_empty());
    live::called::set_learned(learned);
    offer_gemini(app, st);
    if on && !st.mock { wait_for_call(app.as_weak(), st.clone()); }
    let (w, st2) = (app.as_weak(), st.clone());
    desk.on_answer_gemini_voice(move |gemini| {
        let Some(app) = w.upgrade() else { return };
        super::save_pref("who_listens", "1");
        app.global::<Desk>().set_offer_gemini_voice(false);
        if gemini { app.global::<Desk>().invoke_select_engine("Gemini Live".into()); }
        super::refresh(&app, &st2);
    });
    let (w, st2) = (app.as_weak(), st.clone());
    desk.on_teach_hey(move || teach(w.clone(), st2.clone()));
    let w = app.as_weak();
    desk.on_forget_hey(move || {
        super::save_pref("hey_learned", "");
        live::called::set_learned(Vec::new());
        if let Some(app) = w.upgrade() {
            app.global::<Desk>().set_hey_taught(false);
            app.global::<Desk>().set_hey_heard("".into());
        }
    });
    let (w, st) = (app.as_weak(), st.clone());
    desk.on_set_hey(move |on| {
        super::save_pref("hey_saydesk", if on { "1" } else { "0" });
        if on { wait_for_call(w.clone(), st.clone()); } else { CALL_TURN.fetch_add(1, Ordering::AcqRel); }
    });
}

/// Switched off, the ear waits for "SayDesk on" even when "Hey SayDesk"
/// is not used. True when this PC can hear that.
pub fn wait_to_be_switched_on(w: &Weak<AppWindow>, st: &Arc<AppState>) -> bool {
    let can = call_reader().is_some();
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
    let mut last_problem = String::new();
    std::thread::spawn(move || while on() {
        // The microphone is closed while a talk uses it, and while the PC
        // is locked: whoever stands there then is not signed in.
        let free = || {
            st.live.lock().unwrap().is_none()
                && st.recording.lock().unwrap().is_none()
                && !matches!(st.adapter.status().pc_state.as_str(), "locked" | "sleeping")
        };
        let call = match call_reader() {
            Some(reader) if free() => {
                let off = st.adapter.asleep();
                let called = if off { live::called::Called::while_off(reader) } else { live::called::Called::new(reader) };
                let show = w.clone();
                let heard = listen_for_call(called, &|| on() && free() && st.adapter.asleep() == off, &|said, yes| {
                    // Only on the screen, and only the last one: so the
                    // user sees whether the microphone hears the name.
                    let line = if yes { format!("I heard \"{said}\". That was for me.") } else { format!("I heard \"{said}\". Not my name.") };
                    ui(&show, move |app| app.global::<Desk>().set_hey_heard(line.into()));
                });
                // Said once and not every second.
                let problem = heard.as_ref().err().cloned().unwrap_or_default();
                if problem != last_problem {
                    last_problem = problem.clone();
                    ui(&w, move |app| app.global::<Desk>().set_hey_problem(problem.into()));
                }
                heard.unwrap_or_default()
            }
            _ => None,
        };
        let Some((call, mic)) = call else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        if st.adapter.asleep() {
            st.adapter.set_power(true);
            continue;
        }
        // "SayDesk stop" is known here; everything else goes, as sound,
        // to the one who understands the user's language.
        if agent_core::phrases::power(&call.rest) == Some(false) {
            let st2 = st.clone();
            ui(&w, move |app| run_words(app, st2, call.rest, false));
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        let first = if call.rest.trim().is_empty() { Vec::new() } else { call.sound };
        let (head, keeper) = live::Overture::new(first);
        let st2 = st.clone();
        ui(&w, move |app| super::start_live_with(&app.as_weak(), &st2, Some(head)));
        // Nothing the user says now is lost while the next one gets ready.
        keeper.keep(&mic.rx);
        drop(mic);
        std::thread::sleep(Duration::from_secs(1));
    });
}

/// "Teach it my voice": the user says the name three times, and what the
/// small model writes each time counts as the name from then on.
fn teach(w: Weak<AppWindow>, st: Arc<AppState>) {
    const TIMES: usize = 3;
    let Some(app) = w.upgrade() else { return };
    if app.get_live_on() || app.global::<Desk>().get_hey_teaching() { return; }
    let Some(reader) = call_reader() else { return };
    let turn = CALL_TURN.fetch_add(1, Ordering::AcqRel) + 1;
    app.global::<Desk>().set_hey_teaching(true);
    let say = move |w: &Weak<AppWindow>, text: String| ui(w, move |app| app.global::<Desk>().set_hey_heard(text.into()));
    std::thread::spawn(move || {
        let (mut bones, mut problem) = (Vec::new(), None);
        for n in 1..=TIMES {
            say(&w, format!("Say \"Hey SayDesk\" now. {n} of {TIMES}."));
            let until = Instant::now() + Duration::from_secs(20);
            let go_on = || CALL_TURN.load(Ordering::Acquire) == turn && Instant::now() < until;
            match listen_for_call(live::called::Called::learning(reader.clone()), &go_on, &|_, _| {}) {
                Ok(Some((call, _))) => bones.push(live::called::bones(&call.rest)),
                Ok(None) => { problem = Some("I heard nothing. Speak closer to the microphone and try again.".to_string()); break; }
                Err(e) => { problem = Some(e); break; }
            }
        }
        bones.retain(|b: &String| live::called::worth_learning(b));
        if problem.is_none() && bones.is_empty() {
            problem = Some("That did not sound like my name. Try again in a quieter place.".into());
        }
        let done = problem.is_none();
        if done {
            bones.sort();
            bones.dedup();
            super::save_pref("hey_learned", &bones.join(","));
            live::called::set_learned(bones);
        }
        say(&w, problem.unwrap_or_else(|| "I know your voice now. Say \"Hey SayDesk\" and I come.".to_string()));
        ui(&w, move |app| {
            let desk = app.global::<Desk>();
            desk.set_hey_teaching(false);
            if done {
                desk.set_hey_taught(true);
                desk.set_hey_on(true);
                super::save_pref("hey_saydesk", "1");
            }
            if desk.get_hey_on() { wait_for_call(app.as_weak(), st); }
        });
    });
}

/// The microphone that heard the name, still open.
struct Mic {
    _io: live::audio::AudioIo,
    rx: std::sync::mpsc::Receiver<live::audio::MicChunk>,
}

/// Until the name is said (`Some`), or something else needs the
/// microphone (`None`).
fn listen_for_call(
    mut called: live::called::Called,
    go_on: &dyn Fn() -> bool,
    tell: &dyn Fn(&str, bool),
) -> Result<Option<(live::called::Call, Mic)>, String> {
    const DEAF: &str = "The microphone gives no sound, so I cannot hear \"Hey SayDesk\". Check it in Windows sound settings.";
    let (tx, rx) = std::sync::mpsc::sync_channel(512);
    let io = live::audio::AudioIo::microphone(tx).map_err(|_| DEAF.to_string())?;
    let mic = Mic { _io: io, rx };

    let mut looked = Instant::now();
    let mut last = looked;
    loop {
        if looked.elapsed() >= Duration::from_millis(700) {
            if !go_on() { return Ok(None); }
            looked = Instant::now();
        }
        match mic.rx.recv_timeout(Duration::from_millis(300)) {
            Ok(sound) => {
                last = Instant::now();
                let call = called.hear(&sound);
                if let Some((said, yes)) = called.last.take() { tell(&said, yes); }
                if let Some(call) = call { return Ok(Some((call, mic))); }
            }
            // Unplugged, or taken away: open it anew.
            Err(_) if last.elapsed().as_secs() >= 5 => return Err(DEAF.into()),
            Err(_) => {}
        }
    }
}

/// So much quiet ends a part of the sentence.
const PART_PAUSE: usize = 16_000 * 45 / 100;
/// A shorter part is read together with the next one.
const PART_LEAST: usize = 16_000 * 6 / 10;
/// The soft beginning of the first word.
const BEFORE_VOICE: usize = 16_000 * 3 / 10;

/// Cuts a recording at its pauses and has each part read at once.
struct Parts {
    ask: Option<std::sync::mpsc::Sender<Vec<i16>>>,
    reader: std::thread::JoinHandle<Result<Vec<String>, String>>,
    cut: Cut,
}
impl Parts {
    fn new(id: &'static str, language: String, flag: Recording) -> Self {
        Self::with(move |sound| transcribe(&root(), id, &language, sound, &flag))
    }
    fn with(read: impl Fn(Vec<i16>) -> Result<String, String> + Send + 'static) -> Self {
        let (ask, asked) = std::sync::mpsc::channel::<Vec<i16>>();
        let reader = std::thread::spawn(move || {
            let (mut words, mut last) = (Vec::new(), None);
            for sound in asked {
                match read(sound) {
                    Ok(said) => words.push(said),
                    // A cough between two parts is not the end of it.
                    Err(why) => last = Some(why),
                }
            }
            match last {
                Some(why) if words.is_empty() => Err(why),
                _ => Ok(words),
            }
        });
        Self { ask: Some(ask), reader, cut: Cut::default() }
    }
    fn send(&self, sound: Vec<i16>) {
        if let Some(ask) = &self.ask { let _ = ask.send(sound); }
    }
    /// Look whether a part is over.
    fn hear(&mut self, pcm: &[i16], loud: bool) {
        if let Some(part) = self.cut.next(pcm.len(), loud) { self.send(pcm[part].to_vec()); }
    }
    /// The rest of the recording, and all the words in order.
    fn finish(mut self, pcm: Vec<i16>) -> Result<String, String> {
        if let Some(part) = self.cut.rest(pcm.len()) { self.send(pcm[part].to_vec()); }
        drop(self.ask.take());
        let words = self.reader.join().map_err(|_| "Transcription failed.")??;
        if words.is_empty() { return Err("I could not make out any words. Try again, a little slower.".into()); }
        Ok(words.join(" "))
    }
}

/// Where the parts of a recording begin and end.
#[derive(Default)]
struct Cut {
    seen: usize,
    first: Option<usize>,
    last: usize,
    spoken: usize,
}
impl Cut {
    fn next(&mut self, length: usize, loud: bool) -> Option<std::ops::Range<usize>> {
        let fresh = length - self.seen;
        if loud {
            self.first.get_or_insert(self.seen);
            self.spoken += fresh;
            self.last = length;
        }
        self.seen = length;
        (self.spoken >= PART_LEAST && length - self.last >= PART_PAUSE).then(|| self.take(length))
    }
    fn rest(&mut self, length: usize) -> Option<std::ops::Range<usize>> {
        // A tenth of a second is a click, not a word.
        (self.spoken > 1_600).then(|| self.take(length))
    }
    fn take(&mut self, length: usize) -> std::ops::Range<usize> {
        let begin = self.first.take().unwrap_or(0).saturating_sub(BEFORE_VOICE);
        self.spoken = 0;
        begin..length.min(self.last + PART_PAUSE)
    }
}

fn capture(w: &Weak<AppWindow>, flag: &Recording, mut parts: Option<&mut Parts>, head: Option<live::Overture>) -> Result<Vec<i16>, String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(512);
    if flag.load(Ordering::Acquire) != 0 { return Err("Dictation ended before recording started.".into()); }
    let _mic = live::audio::AudioIo::start(tx)?;
    let mut pcm = Vec::new();
    let start = Instant::now();
    let mut meter = start;
    let mut last = start;
    let mut peak = 0f32;
    let mut end = EndOfSpeech::default();
    for block in head.map(live::Overture::take).unwrap_or_default().chunks(1_600) {
        end.over(live::audio::level(block), block.len());
        pcm.extend_from_slice(block);
        if let Some(parts) = parts.as_deref_mut() { parts.hear(&pcm, end.loud_now); }
    }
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
            if let Some(parts) = parts.as_deref_mut() { parts.hear(&pcm, end.loud_now); }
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
    loud_now: bool,
}
impl EndOfSpeech {
    fn over(&mut self, level: f32, samples: usize) -> bool {
        let room = self.room.map_or(level, |r| if level < r { level } else { r + (level - r) * 0.004 });
        self.room = Some(room);
        self.loud_now = level > (room * 3.0).max(0.008);
        if self.loud_now {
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
    // Out of breath, the model says its last word again and again.
    let mut words: Vec<&str> = Vec::new();
    let mut same = 0;
    for word in out.split_whitespace() {
        same = if words.last() == Some(&word) { same + 1 } else { 0 };
        if same == 4 { words.truncate(words.len() - 3); }
        if same < 4 { words.push(word); }
    }
    let out = words.join(" ");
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
    let id = quick_model()?;
    Some(Arc::new(move |sound| listen_quickly(id, sound, "")))
}

fn quick_model() -> Option<&'static str> {
    ["base", "small"].into_iter().find(|id| ready(id))
}

fn listen_quickly(id: &str, sound: Vec<i16>, hint: &str) -> Option<String> {
    transcribe_with(&root(), id, "en", sound, &Arc::new(AtomicU8::new(FINISH)), hint).ok()
}

/// The ear for "Hey SayDesk". The model has never met the name and writes
/// "say dusk"; told about it, it rather writes "SayDesk".
fn call_reader() -> Option<live::called::Reader> {
    let id = quick_model()?;
    super::whisper::warm_up(&root(), id);
    Some(Arc::new(move |sound, ask| match ask {
        live::called::Ask::Plain => listen_quickly(id, sound, ""),
        live::called::Ask::Told => listen_quickly(id, sound, "Commands for the computer assistant called SayDesk."),
        live::called::Ask::Bangla => ready("bengali").then(|| listen_quickly("bengali", sound, "")).flatten(),
    }))
}

fn transcribe(dir: &Path, id: &str, language: &str, samples: Vec<i16>, flag: &Recording) -> Result<String, String> {
    transcribe_with(dir, id, language, samples, flag, "")
}

/// By the model that is kept open; when that does not work, by a new one.
fn transcribe_with(dir: &Path, id: &str, language: &str, samples: Vec<i16>, flag: &Recording, hint: &str) -> Result<String, String> {
    if dir.join("b5907/Release/whisper-server.exe").is_file() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (dir, id, hint) = (dir.to_path_buf(), id.to_string(), hint.to_string());
        let language = if id == "bengali" { "bn".to_string() } else { language.to_string() };
        let (sound, window) = (wave(&samples), window(samples.len()));
        std::thread::spawn(move || {
            let _ = tx.send(super::whisper::read(&dir, &id, &language, &sound, window, &hint));
        });
        loop {
            if flag.load(Ordering::Acquire) == CANCEL { return Err("Local transcription cancelled or timed out.".into()); }
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(Ok(text)) => return clean(&text),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Ok(Err(_)) | Err(_) => break,
            }
        }
    }
    transcribe_anew(dir, id, language, samples, flag)
}

fn transcribe_anew(dir: &Path, id: &str, language: &str, samples: Vec<i16>, flag: &Recording) -> Result<String, String> {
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

/// A long command is read in parts while the user still talks.
#[test]
fn a_recording_is_cut_at_its_pauses() {
    let tenth = 1_600;
    let mut cut = Cut::default();
    let mut length = 0;
    let mut run = |cut: &mut Cut, loud: bool, tenths: usize| {
        let mut parts = Vec::new();
        for _ in 0..tenths {
            length += tenth;
            parts.extend(cut.next(length, loud));
        }
        parts
    };
    assert!(run(&mut cut, false, 30).is_empty(), "waiting for the first word");
    assert!(run(&mut cut, true, 20).is_empty() && run(&mut cut, false, 3).is_empty(), "a short breath");
    assert!(run(&mut cut, true, 10).is_empty());
    let parts = run(&mut cut, false, 9);
    assert_eq!(parts, vec![30 * tenth - BEFORE_VOICE..63 * tenth + PART_PAUSE], "without the quiet before and after");
    // A single short word waits for its sentence.
    assert!(run(&mut cut, true, 3).is_empty() && run(&mut cut, false, 9).is_empty());
    assert_eq!(cut.rest(length).map(|p| p.start), Some(72 * tenth - BEFORE_VOICE));
    assert_eq!(cut.rest(length), None, "nothing is read twice");
}

#[test]
fn the_parts_come_back_in_order() {
    let mut parts = Parts::with(|sound| {
        std::thread::sleep(Duration::from_millis(if sound[8_000] == 1 { 60 } else { 1 }));
        match sound[8_000] { 2 => Err("a cough".into()), n => Ok(format!("part{n}")) }
    });
    let mut pcm = Vec::new();
    for n in 1..=3i16 {
        for tenth in 0..15 {
            pcm.extend([n; 1_600]);
            parts.hear(&pcm, tenth < 10);
        }
    }
    assert_eq!(parts.finish(pcm).as_deref(), Ok("part1 part3"));
    assert!(Parts::with(|_| Ok("x".into())).finish(vec![0; 16_000]).is_err(), "nobody spoke");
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
    assert_eq!(clean("full screen screen screen screen screen screen now now").as_deref(), Ok("full screen now now"));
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

/// Which recordings wake SayDesk? The whole way: ear, model, name.
/// SAYDESK_WAVS = "file;..." (16 kHz).
#[cfg(windows)]
#[test]
#[ignore = "needs the downloaded models and some recordings"]
fn real_recordings_that_call() {
    let reader = call_reader().expect("no speech model on this PC");
    let (mut called_by, mut slowest) = (0, Duration::ZERO);
    for file in std::env::var("SAYDESK_WAVS").unwrap().split(';') {
        let bytes = std::fs::read(file).unwrap();
        let sound = bytes.windows(4).position(|w| w == b"data").map_or(44, |at| at + 8);
        let mut pcm = vec![0i16; 8_000];
        pcm.extend(bytes[sound..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
        pcm.extend([0; 24_000]);
        let mut called = live::called::Called::new(reader.clone());
        let (mut answer, mut read) = (None, Vec::new());
        for part in pcm.chunks(1_600) {
            let began = Instant::now();
            let heard = called.hear(part);
            slowest = slowest.max(began.elapsed());
            read.extend(called.last.take());
            answer = answer.or(heard);
        }
        called_by += answer.is_some() as usize;
        println!("{file} {:?} {read:?}", answer.map(|c| (c.rest, c.sound.len() as f32 / 16_000.0)));
    }
    println!("called: {called_by}, slowest look {:.1}s", slowest.as_secs_f32());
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
