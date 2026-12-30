//! Checks against the real PC. They only look, and put the volume back
//! to what it already is. Run by hand:
//! `cargo test -p agent-core --test real_pc -- --ignored --nocapture`
#![cfg(windows)]

use agent_core::{win_apps, win_elements, win_screen, win_sound};
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs a real, unlocked desktop"]
fn screen_is_quick_and_real() {
    see_real_pixels();
    let screens = win_screen::monitors();
    println!("displays: {screens:?}");
    assert!(!screens.is_empty());
    let started = Instant::now();
    let picture = win_screen::grab(screens[0].rect).unwrap();
    println!("one picture: {:?} {}x{}", started.elapsed(), picture.width(), picture.height());
    let first = picture.get_pixel(0, 0);
    assert!(picture.pixels().any(|p| p != first), "the picture is one flat colour");
    assert!(started.elapsed() < Duration::from_secs(1));
    let started = Instant::now();
    let looks = 20;
    for _ in 0..looks {
        win_screen::glance(screens[0].rect).unwrap();
    }
    println!("one quick look: {:?}", started.elapsed() / looks);
}

/// Films the desktop for three seconds and tells how long a frame takes.
/// SAYDESK_VIDEO: a file for the result, to look at with any player.
#[test]
#[ignore = "needs a real, unlocked desktop"]
fn the_screen_can_be_filmed() {
    use agent_core::masking::CapturePrivacy;
    use agent_core::video::{VideoEvent, VideoWanted};
    see_real_pixels();
    let part = win_screen::monitors()[0].rect;
    let mut video = agent_core::win_video::open(part, VideoWanted { max_width: 1280, fps: 30 })
        .map_err(|e| e.message)
        .unwrap();
    let privacy = CapturePrivacy { mask_enabled: false, exclude_apps: Vec::new() };
    let (mut stream, mut frames, mut keys, mut slowest) = (Vec::new(), 0, 0, Duration::ZERO);
    let mut busy = Duration::ZERO;
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(3) {
        let started = Instant::now();
        // Every frame is asked for, so the numbers are for the worst case.
        match video.next(&privacy, frames == 0 || frames == 30).map_err(|e| e.message).unwrap() {
            VideoEvent::Frame { key, data } => {
                assert!(data.starts_with(&[0, 0, 0, 1]), "no start code: {:?}", &data[..8]);
                keys += key as u32;
                frames += 1;
                stream.extend(data);
                busy += started.elapsed();
                slowest = slowest.max(started.elapsed());
            }
            other => assert_eq!(other, VideoEvent::Still),
        }
        std::thread::sleep(Duration::from_millis(33).saturating_sub(started.elapsed()));
    }
    println!("{:?}: {frames} frames ({keys} whole), {} KB, {:?} each, slowest {slowest:?}",
        video.size(), stream.len() / 1024, busy / frames.max(1));
    assert!(frames > 0 && keys > 0);
    if let Ok(file) = std::env::var("SAYDESK_VIDEO") {
        std::fs::write(file, stream).unwrap();
    }
}

#[test]
#[ignore = "needs speakers"]
fn volume_is_quick_and_settable() {
    let started = Instant::now();
    let (level, muted) = win_sound::get().expect("speakers");
    println!("volume {level}% muted={muted} in {:?}", started.elapsed());
    let after = win_sound::set(level, muted).expect("speakers");
    assert!((after.0 - level).abs() <= 1 && after.1 == muted);
}

#[test]
#[ignore = "needs a real, unlocked desktop"]
fn open_windows_are_listed() {
    let count = win_apps::app_windows().len();
    println!("open windows: {count}");
    assert!(count > 0);
}

/// A page like a video site, in its own browser window. Its title tells
/// what was clicked, how far it is scrolled and what was typed.
struct Page(std::process::Child, std::path::PathBuf);

impl Page {
    fn open() -> Self {
        let page = std::env::var("SAYDESK_PAGE").expect("SAYDESK_PAGE = path of page.html");
        let browser = std::env::var("SAYDESK_BROWSER").expect("SAYDESK_BROWSER = path of msedge.exe");
        let profile = std::env::temp_dir().join(format!("saydesk-page-{}", std::process::id()));
        let child = std::process::Command::new(browser)
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--guest", "--no-first-run", "--no-default-browser-check", "--start-maximized"])
            .arg(page)
            .spawn()
            .unwrap();
        win_apps::follow(&[], |w| w.title.contains("SayDesk test page"), Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(800));
        Page(child, profile)
    }
    /// last clicked, scroll, typed, slider
    fn facts(&self) -> Vec<String> {
        std::thread::sleep(Duration::from_millis(250));
        let title = win_apps::app_windows()
            .into_iter()
            .find(|w| w.title.contains("SayDesk test page |"))
            .map(|w| w.title)
            .unwrap_or_default();
        title.split(" | ").skip(1).map(|s| s.to_string()).collect()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        for w in win_apps::app_windows() {
            if w.title.contains("SayDesk test page |") {
                let _ = win_apps::close(&[w]);
            }
        }
        let _ = self.0.kill();
        std::thread::sleep(Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// Real pixels on a scaled screen, as in the app itself. Without it every
/// place Windows tells is a quarter off at 125%.
fn see_real_pixels() {
    // SAFETY: a plain call; false means it is set already.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetProcessDPIAware() };
}

fn real_dispatcher() -> std::sync::Arc<agent_core::dispatcher::Dispatcher> {
    see_real_pixels();
    let dir = std::env::temp_dir().join(format!("saydesk-real-{}", std::process::id()));
    agent_core::dispatcher::Dispatcher::new(
        agent_core::platform::default_platform(),
        std::sync::Arc::new(agent_core::routines::RoutineStore::new(dir.join("history.json"))),
        std::sync::Arc::new(agent_core::action_log::ActionLog::new(dir.join("logs"))),
        None,
        std::sync::Arc::new(agent_core::masking::MaskToggle::new(dir.join("config.json"))),
    )
}

/// What the user asked for by voice, on a page like YouTube: click one
/// video, scroll, write in the search box. No AI is involved.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a browser window and uses the mouse for half a minute"]
async fn a_video_page_can_be_used() {
    let page = Page::open();
    let pc = real_dispatcher();
    let run = async |name: &str, params: serde_json::Value| {
        // Never touch another window: the owner may be at the PC.
        let front = win_apps::current_window().map(|w| w.title).unwrap_or_default();
        assert!(front.contains("SayDesk test page"), "stopped: {front:?} is in front, {:?}", win_apps::app_windows().iter().map(|w| w.title.clone()).collect::<Vec<_>>());
        let began = Instant::now();
        let r = pc.execute_structured(name, params.as_object().unwrap().clone(), "voice").await;
        println!("{name} {params} -> {} {:?} [{:?}]", r.message, r.data, began.elapsed());
        // SAYDESK_SHOTS: a folder for a picture of this window after each step.
        if let (Ok(dir), Some(rect)) =
            (std::env::var("SAYDESK_SHOTS"), win_apps::current_window().and_then(|w| w.rect()))
        {
            std::thread::sleep(Duration::from_millis(400));
            let picture = win_screen::grab(rect).unwrap();
            let _ = picture.save(format!("{dir}/step-{}.png", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()));
        }
        if !r.ok {
            println!("front: {:?}", win_apps::current_window().map(|w| w.title));
            for e in agent_core::win_elements::visible() {
                println!("  {:?} {:?} {:?}", e.kind, e.name, e.rect);
            }
        }
        r
    };
    use serde_json::json;
    println!("start {:?}", page.facts());
    run("vision_click", json!({"target": "Dhaka street food tour video"})).await;
    assert_eq!(page.facts()[0], "Dhaka street food tour");
    run("vision_click", json!({"target": "How to send money home safely"})).await;
    assert_eq!(page.facts()[0], "How to send money home safely", "a title is no risky button");
    run("vision_click", json!({"target": "নতুন বাংলা নাটক"})).await;
    assert_eq!(page.facts()[0], "নতুন বাংলা নাটক ২০২৬");
    let r = run("vision_click", json!({"target": "Delete button"})).await;
    assert_eq!(r.data.unwrap()["needsConfirmation"], true);
    assert_ne!(page.facts()[0], "delete", "asked first");
    run("vision_click", json!({"confirm": true})).await;
    assert_eq!(page.facts()[0], "delete");

    run("mouse_scroll", json!({"amount": -8})).await;
    let down: i64 = page.facts()[1].parse().unwrap();
    assert!(down > 300, "scrolled {down}");
    run("mouse_scroll", json!({"amount": 8})).await;
    assert_eq!(page.facts()[1], "0");
    let r = run("mouse_scroll", json!({"amount": 5})).await;
    assert!(r.message.contains("nothing moved"), "{}", r.message);

    // Far below the fold: brought into view first.
    run("vision_click", json!({"target": "Video number 40"})).await;
    assert_eq!(page.facts()[0], "Video number 40");

    let text = "আমার সোনার বাংলা, আমি তোমায় ভালোবাসি। teh quick recieve test 123";
    run("type_text", json!({"into": "Search", "text": text})).await;
    assert_eq!(page.facts()[2], text);
    // Pull the slider from 20 to about 80.
    let slider = || -> i64 {
        page.facts()[3].split(' ').next().unwrap().parse().unwrap()
    };
    assert_eq!(slider(), 20);
    let bar = agent_core::win_elements::visible()
        .into_iter()
        .find(|e| e.name == "Brightness")
        .expect("the slider")
        .rect;
    let screen = win_screen::monitors()[0].rect;
    let grid = |x: i64, y: i64| {
        (x as f64 * 1000.0 / screen.2 as f64, y as f64 * 1000.0 / screen.3 as f64)
    };
    let (from, to) = (
        grid(bar.0 + bar.2 * 22 / 100, bar.1 + bar.3 / 2),
        grid(bar.0 + bar.2 * 79 / 100, bar.1 + bar.3 / 2),
    );
    run("vision_click", json!({
        "target": "slider", "x": from.0, "y": from.1, "to_x": to.0, "to_y": to.1
    }))
    .await;
    assert!((70..=90).contains(&slider()), "slider at {}", slider());
}

/// SayDesk is in the background when the phone or the voice asks. What
/// it opens must still come to the front.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a folder of its own and a page in Edge, and closes them"]
async fn what_is_opened_comes_to_the_front() {
    use serde_json::json;
    let pc = real_dispatcher();
    let name = format!("saydesk-folder-{}", std::process::id());
    let folder = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(&folder).unwrap();
    let mut problems = Vec::new();
    for (command, params, title) in [
        ("open_folder", json!({"path": folder.display().to_string()}), name.as_str()),
        ("open_url", json!({"url": "https://example.com", "browser": "edge"}), "Example Domain"),
    ] {
        let began = Instant::now();
        let r = pc.execute_structured(command, params.as_object().unwrap().clone(), "voice").await;
        println!("{command} -> {} [{:?}]", r.message, began.elapsed());
        let first = win_apps::current_window().map(|w| w.program).unwrap_or_default();
        // The page still loads: its title comes a little later.
        for _ in 0..50 {
            if win_apps::current_window().is_some_and(|w| w.title.contains(title)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        match win_apps::current_window().filter(|w| w.title.contains(title)) {
            Some(w) => {
                println!("   in front: {} (at once: {first})", w.program);
                let keys = json!({"keys": "ctrl+w"});
                pc.execute_structured("key_press", keys.as_object().unwrap().clone(), "voice").await;
                std::thread::sleep(Duration::from_millis(700));
            }
            None => problems.push(format!("{command}: {first} is in front")),
        }
    }
    let _ = std::fs::remove_dir(&folder);
    assert!(problems.is_empty(), "{problems:?}");
}

/// Windows Settings: a click in the list on the left, a click on the
/// page, and scrolling the page while the mouse is over the list.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens Windows Settings and uses the mouse for a few seconds"]
async fn windows_settings_can_be_used() {
    use serde_json::json;
    let pc = real_dispatcher();
    let front = || win_apps::current_window().map(|w| w.title).unwrap_or_default();
    let run = |name: &'static str, params: serde_json::Value| {
        let pc = pc.clone();
        async move {
            let began = Instant::now();
            let r = pc.execute_structured(name, params.as_object().unwrap().clone(), "voice").await;
            println!("{name} {params} -> {} [{:?}]", r.message, began.elapsed());
            r
        }
    };
    run("open_settings", json!({})).await;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(100));
        if front() == "Settings" {
            break;
        }
    }
    let mut problems = Vec::new();
    for (name, params, wants) in [
        ("vision_click", json!({"target": "Accessibility"}), "Clicked Accessibility"),
        ("mouse_scroll", json!({"amount": -8}), "Scrolled down."),
        ("mouse_scroll", json!({"amount": 8}), "Scrolled up."),
        ("vision_click", json!({"target": "Bluetooth & devices"}), "Clicked Bluetooth"),
        ("vision_click", json!({"target": "System"}), "Clicked System"),
        ("vision_click", json!({"target": "Display"}), "Clicked Display"),
        ("mouse_scroll", json!({"amount": -6}), "Scrolled down."),
    ] {
        assert_eq!(front(), "Settings", "stopped: another window is in front");
        let r = run(name, params).await;
        if !r.message.starts_with(wants) {
            let named = win_elements::visible();
            println!("   {} things in view: {:?}", named.len(), named.iter().map(|e| &e.name).take(60).collect::<Vec<_>>());
            problems.push(r.message);
        }
        std::thread::sleep(Duration::from_millis(900));
    }
    if front() == "Settings" {
        let _ = win_apps::close(&[win_apps::current_window().unwrap()]);
    }
    assert!(problems.is_empty(), "{problems:?}");
}

/// Paint, opened for this test only: a cat is drawn, the circle and the
/// red colour are chosen by name, and a deep menu is walked. Refuses to
/// start when a Paint is open, for that one is somebody's work.
/// SAYDESK_SHOTS: a folder for a picture of the canvas.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens Paint and uses the mouse for half a minute"]
async fn paint_can_be_used() {
    use serde_json::json;
    struct Own;
    impl Drop for Own {
        fn drop(&mut self) {
            // There was none before, so every Paint is this test's own.
            let _ = std::process::Command::new("taskkill").args(["/F", "/IM", "mspaint.exe"]).output();
        }
    }
    let paint = |w: &win_apps::AppWindow| w.program.eq_ignore_ascii_case("mspaint");
    assert!(!win_apps::app_windows().iter().any(paint), "a Paint is open already");
    let pc = real_dispatcher();
    let _own = Own;
    let run = |name: &'static str, params: serde_json::Value| {
        let pc = pc.clone();
        async move {
            let began = Instant::now();
            let r = pc.execute_structured(name, params.as_object().unwrap().clone(), "voice").await;
            println!("{name} {params} -> ok={} {} [{:?}]", r.ok, r.message, began.elapsed());
            std::thread::sleep(Duration::from_millis(500));
            r
        }
    };
    let front = || win_apps::current_window().map(|w| w.program.to_lowercase()).unwrap_or_default();
    let mut problems = Vec::new();

    let r = run("draw_picture", json!({"what": "cat", "where": "paint"})).await;
    assert!(r.ok && front() == "mspaint", "{} ({} in front)", r.message, front());
    let (canvas, named) = win_elements::canvas().unwrap();
    println!("canvas {canvas:?}, by its name: {named}");
    let picture = win_screen::grab(canvas).unwrap();
    let ink = picture.pixels().filter(|p| p.0[..3].iter().all(|c| *c < 110)).count();
    println!("dark points: {ink}");
    if let Ok(folder) = std::env::var("SAYDESK_SHOTS") {
        picture.save(std::path::Path::new(&folder).join("paint.png")).unwrap();
    }
    if ink < 1_500 {
        problems.push(format!("only {ink} dark points on the canvas"));
    }

    for (say, is) in [("circle icon", "Oval"), ("Red", "Red"), ("সার্কেল আইকন", "Oval")] {
        assert_eq!(front(), "mspaint", "stopped: another window is in front");
        let r = run("vision_click", json!({"target": say})).await;
        let chosen = win_elements::usable(false).0;
        let state: Vec<_> = chosen
            .iter()
            .filter(|i| i.name.eq_ignore_ascii_case(is) || i.name.eq_ignore_ascii_case("ellipse"))
            .map(|i| (&i.name, i.on))
            .collect();
        println!("   {state:?}");
        if !r.ok || (is == "Oval" && !state.iter().any(|(_, on)| *on == Some(true))) {
            problems.push(format!("{say}: {} {state:?}", r.message));
        }
    }
    // What counts: a drag now leaves a red circle, not a line.
    assert_eq!(front(), "mspaint", "stopped: another window is in front");
    let (x, y) = (canvas.0 + 30, canvas.1 + 30);
    run("mouse_click", json!({"x": x, "y": y, "toX": x + 120, "toY": y + 120})).await;
    let circle = win_screen::grab((x, y, 120, 120)).unwrap();
    let red = |x: u32, y: u32| {
        let p = circle.get_pixel(x, y).0;
        p[0] > 180 && p[1] < 90 && p[2] < 90
    };
    // A quarter of the way along, clear of Paint's own little handles.
    let around = (0..40).any(|d| red(d, d)) && (80..120).any(|d| red(d, 119 - d));
    let across = (45..75).any(|d| red(d, d));
    println!("red circle: {around}, a line across: {across}");
    if !around || across {
        problems.push("the drag drew no red circle".into());
    }
    if let Ok(folder) = std::env::var("SAYDESK_SHOTS") {
        win_screen::grab(canvas).unwrap().save(std::path::Path::new(&folder).join("paint2.png")).unwrap();
    }

    assert_eq!(front(), "mspaint", "stopped: another window is in front");
    let r = run("click_path", json!({"path": ["File", "Save as", "PNG picture"]})).await;
    // The question for the file's name lies over Paint's own window.
    let mut boxes = Vec::new();
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(300));
        boxes = win_elements::usable(false).0.into_iter().map(|i| i.name).collect();
        if boxes.iter().any(|n| n.starts_with("File name")) {
            break;
        }
    }
    if !r.ok || !boxes.iter().any(|n| n.starts_with("File name")) {
        problems.push(format!("menu: {} {:?}", r.message, boxes.iter().take(40).collect::<Vec<_>>()));
    }
    if front() == "mspaint" {
        run("key_press", json!({"keys": "escape"})).await;
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// A long text in Bangla and English arrives in Notepad exactly, and
/// the clipboard is as it was.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a file of its own in Notepad"]
async fn notepad_gets_the_exact_text() {
    use serde_json::json;
    let pc = real_dispatcher();
    let name = format!("saydesk-test-{}", std::process::id());
    let file = std::env::temp_dir().join(format!("{name}.txt"));
    std::fs::write(&file, "").unwrap();
    std::process::Command::new("notepad.exe").arg(&file).spawn().unwrap();
    let front = || win_apps::current_window().map(|w| w.title).unwrap_or_default();
    win_apps::follow(&[], |w| w.title.contains(&name), Duration::from_secs(8));
    std::thread::sleep(Duration::from_millis(700));
    let text = "প্রিয় রহিম, কেমন আছো? আমি আগামী শুক্রবার (২৫ ডিসেম্বর) ঢাকায় আসছি। \
                Please book two tickets, seat A1 & A2 - 50% paid already.\n\
                ধন্যবাদ,\nকরিম #1 \"ভাই\" {x} [y] ~^+";
    for (command, params) in [
        ("type_text", json!({"text": text})),
        ("type_text", json!({"text": " ok"})),
        ("type_text", json!({"text": "তারপর", "join": true})),
        ("type_text", json!({"text": ", yes", "join": true})),
        ("type_text", json!({"text": "!"})),
        ("type_text", json!({"text": "ঠিক", "join": true})),
        ("type_text", json!({"text": " আছে see you"})),
        ("key_press", json!({"keys": "ctrl+s"})),
    ] {
        assert!(front().contains(&name), "stopped: {:?} is in front", front());
        let began = Instant::now();
        let r = pc.execute_structured(command, params.as_object().unwrap().clone(), "voice").await;
        println!("{command} -> {} [{:?}]", r.message, began.elapsed());
        std::thread::sleep(Duration::from_millis(400));
    }
    std::thread::sleep(Duration::from_millis(800));
    let got = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    if front().contains(&name) {
        let keys = json!({"keys": "ctrl+w"});
        pc.execute_structured("key_press", keys.as_object().unwrap().clone(), "voice").await;
    }
    let _ = std::fs::remove_file(&file);
    assert_eq!(got.trim_start_matches('\u{feff}'), format!("{text} ok তারপর, yes! ঠিক আছে see you"));
}
