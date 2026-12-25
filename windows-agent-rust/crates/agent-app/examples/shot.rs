// QA screenshot harness: renders AppWindow pages + FloatingBar with the
// Slint software renderer to PPM files. Usage:
//   shot <outdir>   (env SHOT_W, SHOT_H, SHOT_SCALE, SHOT_WIZARD)
// Pages render with representative sample data by default; set
// SHOT_EMPTY=1 to render the empty states instead.
use std::cell::RefCell;
use std::rc::Rc;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

#[path = "../src/mascot.rs"]
mod mascot;

thread_local! {
    static WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
}
struct ShotPlatform;
impl Platform for ShotPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let w = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        WINDOW.with(|cell| *cell.borrow_mut() = Some(w.clone()));
        Ok(w)
    }
}

fn render(path: &str, w: u32, h: u32) {
    // Let 150-200ms state animations finish before capturing, or
    // nav/progress shots show the previous state mid-transition.
    std::thread::sleep(std::time::Duration::from_millis(320));
    slint::platform::update_timers_and_animations();
    WINDOW.with(|cell| {
        let win = cell.borrow().clone().unwrap();
        win.set_size(slint::PhysicalSize::new(w, h));
        slint::platform::update_timers_and_animations();
        let mut buf = vec![slint::platform::software_renderer::PremultipliedRgbaColor::default(); (w * h) as usize];
        win.draw_if_needed(|renderer| {
            renderer.render(&mut buf, w as usize);
        });
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in &buf {
            let rest = 255 - p.alpha as u16;
            for (c, desk) in [(p.red, 196u16), (p.green, 204), (p.blue, 216)] {
                out.push((c as u16 + desk * rest / 255).min(255) as u8);
            }
        }
        std::fs::write(path, out).unwrap();
        println!("wrote {path}");
    });
}

fn activity(time: &str, title: &str, detail: &str, state: &str) -> ActivityItem {
    ActivityItem {
        time: time.into(),
        title: title.into(),
        detail: detail.into(),
        state: state.into(),
    }
}

fn qr_image(payload: &str) -> Option<slint::Image> {
    let code = qrcode::QrCode::new(payload.as_bytes()).ok()?;
    let modules = code.width();
    let colors = code.to_colors();
    let quiet = 4usize;
    let total = modules + quiet * 2;
    let scale = (268 / total).max(1);
    let size = (total * scale) as u32;
    let mut buffer =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(size, size);
    let slice = buffer.make_mut_slice();
    for px in slice.iter_mut() {
        *px = slint::Rgba8Pixel { r: 255, g: 255, b: 255, a: 255 };
    }
    for y in 0..modules {
        for x in 0..modules {
            if colors[y * modules + x] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        slice[py * size as usize + px] = slint::Rgba8Pixel {
                            r: 0, g: 0, b: 0, a: 255,
                        };
                    }
                }
            }
        }
    }
    Some(slint::Image::from_rgba8(buffer))
}

fn sample_data(app: &AppWindow) {
    let items = vec![
        activity("10:42", "Open Chrome", "Done from your phone", "done"),
        activity("10:40", "Volume up", "Done at this PC", "done"),
        activity("10:31", "Empty the Recycle Bin", "Waiting for your yes", "running"),
        activity("09:58", "Open Spotify", "App was not found", "failed"),
    ];
    app.set_activity(ModelRc::new(VecModel::from(items.clone())));
    app.set_history(ModelRc::new(VecModel::from(items)));
    app.set_pairing_code("K7PX-4M9Q-2W8R-\n5T3N-6V1Z".into());
    app.set_pc_address("192.168.0.130:8765".into());
    if let Some(img) = qr_image(
        r#"{"app":"remote-pc-agent","host":"192.168.0.130","port":8765,"code":"K7PX4M9Q2W8R5T3N6V1Z","pcName":"Your PC"}"#,
    ) {
        app.set_qr_image(img);
    }
    app.set_permissions(ModelRc::new(VecModel::from(vec![
        PermissionItem { id: "open_apps".into(), title: "Open apps and folders".into(), detail: "Open apps, folders and websites, search files, make folders.".into(), enabled: true, asks_first: false },
        PermissionItem { id: "type_and_click".into(), title: "Type and click".into(), detail: "Type text, press keys, click and scroll for you.".into(), enabled: true, asks_first: false },
        PermissionItem { id: "screen_view".into(), title: "See the screen".into(), detail: "Screenshots and live screen for your phone. Private screens stay hidden.".into(), enabled: true, asks_first: false },
        PermissionItem { id: "empty_recycle_bin".into(), title: "Empty the Recycle Bin".into(), detail: "Deletes files in the Recycle Bin for good.".into(), enabled: true, asks_first: true },
        PermissionItem { id: "shutdown_pc".into(), title: "Shut down the PC".into(), detail: "Shut down this PC from your phone or by voice.".into(), enabled: false, asks_first: true },
        PermissionItem { id: "lock".into(), title: "Lock or sleep".into(), detail: "Lock the PC or put it to sleep.".into(), enabled: true, asks_first: true },
    ])));
    app.set_checklist(ModelRc::new(VecModel::from(vec![
        ChecklistItem { id: "sign_in_options".into(), title: "Ask for password after sleep".into(), detail: "So only you can open the PC when it wakes up.".into(), done: false },
        ChecklistItem { id: "screen_timeout".into(), title: "Screen turns off, PC stays awake".into(), detail: "Set the screen to turn off, but keep the PC awake while you are away.".into(), done: false },
        ChecklistItem { id: "sleep_timeout".into(), title: "PC does not sleep too soon".into(), detail: "If the PC sleeps, your phone cannot reach it until it wakes.".into(), done: false },
        ChecklistItem { id: "relay".into(), title: "Use away from home is on".into(), detail: "Switch it on in Pair phone to use the app outside your home Wi-Fi.".into(), done: false },
    ])));
    app.set_usage_line("Today: 14 commands, 2 live sessions.".into());
    app.set_timers(ModelRc::new(VecModel::from(vec![
        TimerItem { id: 1, label: "Drink water".into(), remaining: "4 min 32 sec left".into() },
        TimerItem { id: 2, label: "".into(), remaining: "18 min 5 sec left".into() },
    ])));
    app.set_monitors(ModelRc::new(VecModel::from(vec![
        MonitorItem { value: "all".into(), label: "All screens".into() },
        MonitorItem { value: "primary".into(), label: "Main screen".into() },
        MonitorItem { value: "0".into(), label: "Display 1 (1920x1080, main)".into() },
        MonitorItem { value: "1".into(), label: "Display 2 (1366x768)".into() },
    ])));
    app.set_custom_instructions("Always open email in the browser. Keep downloads in the Downloads folder.".into());
    app.set_custom_base_url("https://openrouter.ai/api/v1".into());
    app.set_custom_model("deepseek/deepseek-chat".into());
    app.set_custom_detected("This looks like OpenRouter.".into());
    app.set_custom_status("OpenRouter works. Model deepseek/deepseek-chat answered: OK".into());
    app.set_custom_connected(true);
    app.set_custom_saved(true);
    app.set_custom_models(ModelRc::new(VecModel::from(vec![
        SharedString::from("deepseek/deepseek-chat"),
        SharedString::from("google/gemini-3.5-flash-lite"),
        SharedString::from("qwen/qwen3-vl-32b-instruct"),
    ])));
    app.set_ollama_note("Qwen2.5-VL 3B: a small model that can also see the screen. About 3 GB to download once, then it works offline and free. It is weaker than ChatGPT/Claude/Gemini, and Bangla may be shaky.".into());
    app.set_ollama_status("Ollama is running, but no model is downloaded yet. Press Download recommended model.".into());
    app.set_transcript(ModelRc::new(VecModel::from(vec![
        TranscriptItem { who: "You".into(), text: "Open Chrome and search for train times".into() },
        TranscriptItem { who: "SayDesk".into(), text: "Done. Chrome is open with the search results.".into() },
    ])));
    let _ = SharedString::default();
}

fn main() {
    slint::platform::set_platform(Box::new(ShotPlatform)).unwrap();
    let outdir = std::env::args().nth(1).unwrap_or_else(|| "/tmp/saydesk-shots".into());
    let w: u32 = std::env::var("SHOT_W").ok().and_then(|v| v.parse().ok()).unwrap_or(1020);
    let h: u32 = std::env::var("SHOT_H").ok().and_then(|v| v.parse().ok()).unwrap_or(720);
    let scale: f32 = std::env::var("SHOT_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let app = AppWindow::new().unwrap();
    app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    {
        let ui = app.global::<MascotArt>();
        let art = ui.get_art();
        if let Some(image) = mascot::for_scale(&art, ui.get_small_width(), ui.get_small_height(), scale) {
            ui.set_small(image);
        }
        if let Some(image) = mascot::for_scale(&art, ui.get_large_width(), ui.get_large_height(), scale) {
            ui.set_large(image);
        }
    }
    app.set_gemini_status("Gemini works. Model gemini-3.5-flash-lite answered: OK".into());
    app.set_gemini_connected(true);
    app.set_gemini_saved(true);
    app.set_brain_line("AI: Gemini".into());
    app.set_active_provider("Gemini".into());
    app.set_phone_connected(true);
    app.set_phone_line("Phone connected".into());
    if std::env::var("SHOT_THEME").as_deref() == Ok("light") {
        // Mirror apply_theme("Light") in main.rs for QA renders.
        let t = app.global::<Theme>();
        let c = |hex: u32| slint::Color::from_rgb_u8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
        t.set_dark(false);
        t.set_bg(c(0xf8fafc)); t.set_rail(c(0xeef2f7));
        t.set_card(c(0xffffff)); t.set_border(c(0xd7dee8));
        t.set_text(c(0x0f172a)); t.set_text_2(c(0x1e293b));
        t.set_dim(c(0x475569)); t.set_faint(c(0x5b6b82));
        t.set_ghost(c(0xeef2f7)); t.set_ghost_hover(c(0xe2e8f0));
        t.set_success(c(0x15803d)); t.set_warning(c(0xb45309));
        t.set_danger_text(c(0xb91c1c));
        t.set_accent(c(0x7c3aed)); t.set_accent_hover(c(0x5b21b6));
        t.set_accent_soft(c(0x6d28d9));
        app.set_theme_name("Light".into());
    }
    if std::env::var("SHOT_LIVE").is_ok() {
        app.set_live_on(true);
        app.set_live_state("Listening".into());
        app.set_live_level(0.72);
        app.set_live_status("Listening. Say a command, for example: open Chrome.".into());
    }
    if std::env::var("SHOT_EMPTY").is_err() {
        sample_data(&app);
    }
    if std::env::var_os("SHOT_CHANGED").is_some() {
        app.set_page(7);
        render(&format!("{outdir}/settings-tall.ppm"), w, 3500);
        app.set_page(3);
        app.set_voice_engine("Whisper Base".into());
        app.set_local_status("Ready on this PC. Review the transcript before running it.".into());
        app.set_reviewing_voice(true);
        app.set_voice_draft("Open my notes, find this week's checklist, then show me what's still pending.".into());
        render(&format!("{outdir}/dictation.ppm"), w, 980);
        drop(app);
        let bar = FloatingBar::new().unwrap();
        bar.set_style_name("Minimal".into());
        bar.set_still(true);
        bar.invoke_collapse();
        assert!(!bar.get_open());
        render(&format!("{outdir}/minimal.ppm"), 520, 360);
        use slint::platform::{WindowEvent, PointerEventButton};
        use std::cell::Cell;
        let mic = Rc::new(Cell::new(0));
        let pen = Rc::new(Cell::new(0));
        let drag = Rc::new(Cell::new(false));
        let m = mic.clone();
        bar.on_mic(move || m.set(m.get() + 1));
        let p = pen.clone();
        bar.on_draw(move || p.set(p.get() + 1));
        let d = drag.clone();
        bar.on_drag_by(move |x, _| d.set(x > 3.0));
        let tap = |offset: f32, distance: f32| {
            let x = (520.0 - bar.get_shape_width()) * 0.5 + offset;
            let position = slint::LogicalPosition::new(x, 22.0);
            let button = PointerEventButton::Left;
            bar.window().dispatch_event(WindowEvent::PointerMoved { position });
            bar.window().dispatch_event(WindowEvent::PointerPressed { position, button });
            let position = slint::LogicalPosition::new(x + distance, 22.0);
            bar.window().dispatch_event(WindowEvent::PointerMoved { position });
            bar.window().dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        tap(18.0, 8.0);
        assert!(drag.get() && !bar.get_open(), "drag must not expand the pill");
        tap(54.0, 0.0);
        tap(92.0, 0.0);
        assert_eq!((mic.get(), pen.get()), (1,1), "minimal controls did not dispatch");
        tap(129.0, 0.0);
        assert!(bar.get_open(), "expand button");
        render(&format!("{outdir}/minimal-open.ppm"), 520, 360);
        println!("PASS drag, talk, pen, expand");
        return;
    }
    let names = ["home","pair","connect","live","permissions","history","away","settings"];
    for (i, name) in names.iter().enumerate() {
        app.set_page(i as i32);
        render(&format!("{outdir}/{name}.ppm"), w, h);
    }
    // Tall renders so the long Connect AI / Settings pages can be
    // checked below the fold for clipping.
    app.set_page(2);
    render(&format!("{outdir}/connect-tall.ppm"), w, 2600);
    app.set_page(7);
    render(&format!("{outdir}/settings-tall.ppm"), w, 2600);
    app.set_set_speak_replies(true);
    render(&format!("{outdir}/settings-voice.ppm"), w, 1500);
    app.set_set_speak_replies(false);
    // Consent banner + paused loop bar on Home.
    app.set_page(0);
    app.set_consent_needed(true);
    app.set_loop_active(true);
    app.set_loop_goal("Open the Downloads folder and find report.pdf".into());
    app.set_loop_step("Paused: you took the mouse, so I stopped instead of clicking.".into());
    app.global::<BrainUi>().set_running(true);
    app.global::<BrainUi>().set_paused(true);
    app.global::<BrainUi>().set_paused_reason("You took the mouse.".into());
    render(&format!("{outdir}/home-consent-paused.ppm"), w, h);
    app.set_consent_needed(false);
    app.set_loop_active(false);
    app.global::<BrainUi>().set_running(false);
    app.global::<BrainUi>().set_paused(false);
    if std::env::var("SHOT_WIZARD").is_ok() {
        app.set_practice_status("Reminder set for 1 minute from now: Practice timer".into());
        app.set_wizard_open(true);
        for step in 0..7 {
            app.set_wizard_step(step);
            render(&format!("{outdir}/wizard{step}.ppm"), w, h);
        }
        app.set_wizard_open(false);
    }
    app.set_page(3);
    app.set_voice_engine("Whisper Base".into());
    app.set_reviewing_voice(true);
    app.set_voice_draft("Open my notes, find this week's checklist, then show me what's still pending.".into());
    render(&format!("{outdir}/dictation.ppm"), w, h);
    drop(app);
    // The notch: resting in every state, then the panel. The window is
    // always 560 x 360; a light backdrop shows what is see-through.
    let bar = FloatingBar::new().unwrap();
    bar.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    if let Some(image) = mascot::for_scale(&bar.get_mascot_art(), bar.get_mascot_width(), bar.get_mascot_height(), scale) {
        bar.set_mascot(image);
    }
    bar.set_still(std::env::var("SHOT_MOVING").is_err());
    let (nw, nh) = ((560.0 * scale) as u32, (360.0 * scale) as u32);
    for (mood, title) in [
        ("idle", "Ready"), ("listening", "Listening"), ("thinking", "Thinking"),
        ("working", "Working"), ("paused", "Paused"), ("confirm", "Is this OK?"),
    ] {
        bar.set_mood(mood.into());
        bar.set_state_title(title.into());
        render(&format!("{outdir}/notch-rest-{mood}.ppm"), nw, nh);
    }
    let open = |name: &str, mood: &str, title: &str, detail: &str| {
        bar.set_mood(mood.into());
        bar.set_state_title(title.into());
        bar.set_state_detail(detail.into());
        render(&format!("{outdir}/notch-open-{name}.ppm"), nw, nh);
    };
    // The mouse over it opens it, leaving closes it.
    bar.set_pointer_inside(true);
    slint::platform::update_timers_and_animations();
    std::thread::sleep(std::time::Duration::from_millis(200));
    slint::platform::update_timers_and_animations();
    assert!(bar.get_open(), "hover opens the notch");
    open("idle", "idle", "Ready", "Say or type a command.");
    bar.set_running(true);
    open("working", "working", "Working", "Step 3 of 30 · Opening the Downloads folder · 1.2 s");
    open("thinking", "thinking", "Thinking", "Step 4 of 30 · Looking at the screen");
    bar.set_paused(true);
    open("paused", "paused", "Paused", "You took the mouse, so I stopped instead of clicking. Press Resume to go on.");
    bar.set_question("Which file do you mean, report.pdf or report-final.pdf?".into());
    open("question", "confirm", "One question", "");
    bar.set_question("".into());
    bar.set_prompt("Shut down this PC now? Open work may be lost.".into());
    open("confirm", "confirm", "Is this OK?", "");
    bar.set_prompt("".into());
    bar.set_paused(false);
    bar.set_running(false);
    bar.set_live(true);
    bar.set_level(0.72);
    open("listening", "listening", "Listening", "Say what you want done.");
    bar.set_pointer_inside(false);
    slint::platform::update_timers_and_animations();
    std::thread::sleep(std::time::Duration::from_millis(500));
    slint::platform::update_timers_and_animations();
    assert!(bar.get_open(), "live voice keeps the small form open");
    open("live-short", "listening", "Listening", "You said: open the second video");
    open("live-long", "listening", "Speaking", "এই পাতায় আটটা ভিডিও আছে। দ্বিতীয়টা ঢাকার রাস্তার খাবার নিয়ে, আর তৃতীয়টা একটা নতুন গানের অ্যালবাম। কোনটা চালাব বলুন, আমি সেটাতেই ক্লিক করব। চাইলে আরও নিচে স্ক্রল করে দেখাতে পারি, সেখানে আরও ভিডিও আছে।");
    bar.set_pointer_inside(true);
    slint::platform::update_timers_and_animations();
    std::thread::sleep(std::time::Duration::from_millis(200));
    slint::platform::update_timers_and_animations();
    bar.set_live(false);
    bar.set_level(0.0);
    open("long", "idle", "Ready", &"This is a long answer that has to be readable to its very end, whatever it says. ".repeat(12));
    open("result", "idle", "Ready", "I could not find an app called \"Fotoshop\". Did you mean Photos? Say the name again, or open it once yourself.");
    bar.set_pointer_inside(false);
    slint::platform::update_timers_and_animations();
    std::thread::sleep(std::time::Duration::from_millis(500));
    slint::platform::update_timers_and_animations();
    assert!(!bar.get_open(), "leaving closes the notch");
    // Closed by hand, it stays closed until the mouse has left once.
    bar.invoke_peek();
    bar.set_pointer_inside(true);
    bar.invoke_collapse();
    std::thread::sleep(std::time::Duration::from_millis(200));
    slint::platform::update_timers_and_animations();
    assert!(!bar.get_open(), "Esc closes it under the mouse");
    // The same panel in a plain window.
    bar.set_style_name("Minimal".into());
    bar.invoke_collapse();
    assert!(!bar.get_open());
    render(&format!("{outdir}/minimal.ppm"), (520.0 * scale) as u32, nh);
    bar.invoke_peek();
    render(&format!("{outdir}/minimal-open.ppm"), (520.0 * scale) as u32, nh);
    bar.set_style_name("Floating bar".into());
    render(&format!("{outdir}/bar-floating.ppm"), (520.0 * scale) as u32, (bar.get_target_height() * scale) as u32);
    drop(bar);
    // Annotation overlay: marker over a demo desktop, then paused.
    let overlay = AnnotationOverlay::new().unwrap();
    overlay.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    let (ow, oh) = ((480.0 * scale) as u32, (220.0 * scale) as u32);
    overlay.set_label("Dhaka street food tour".into());
    overlay.set_acting(true);
    overlay.set_show_marker(true);
    render(&format!("{outdir}/overlay-click.ppm"), ow, oh);
    overlay.set_acting(false);
    overlay.set_ring_y(200.0);
    overlay.set_ring_x(20.0);
    render(&format!("{outdir}/overlay-show.ppm"), ow, oh);
    overlay.set_show_marker(false);
    overlay.set_caption_window(true);
    overlay.set_caption("নিচের Save বাটনে ক্লিক করুন। Your changes are ready.".into());
    render(&format!("{outdir}/overlay-caption.ppm"), ow, oh);
    overlay.set_caption("".into());
    overlay.set_caption_window(false);
    overlay.set_paused(true);
    overlay.set_paused_reason("You took the mouse, so I paused instead of clicking.".into());
    render(&format!("{outdir}/overlay-paused.ppm"), ow, oh);
}
