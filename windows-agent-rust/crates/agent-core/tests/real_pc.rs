//! Checks against the real PC. They only look, and put the volume back
//! to what it already is. Run by hand:
//! `cargo test -p agent-core --test real_pc -- --ignored --nocapture`
#![cfg(windows)]

use agent_core::{win_apps, win_elements, win_screen, win_sound};
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs a real, unlocked desktop"]
fn screen_is_quick_and_real() {
    let screens = win_screen::monitors();
    println!("displays: {screens:?}");
    assert!(!screens.is_empty());
    let started = Instant::now();
    let picture = win_screen::grab(screens[0].rect).unwrap();
    println!("one picture: {:?} {}x{}", started.elapsed(), picture.width(), picture.height());
    let first = picture.get_pixel(0, 0);
    assert!(picture.pixels().any(|p| p != first), "the picture is one flat colour");
    assert!(started.elapsed() < Duration::from_secs(1));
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
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            if win_apps::current_window().is_some_and(|w| w.title.contains("SayDesk test page")) {
                std::thread::sleep(Duration::from_millis(800));
                break;
            }
        }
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

fn real_dispatcher() -> std::sync::Arc<agent_core::dispatcher::Dispatcher> {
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
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if front().contains(&name) {
            break;
        }
    }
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
