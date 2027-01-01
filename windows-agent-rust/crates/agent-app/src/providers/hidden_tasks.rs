//! Long jobs with a real AI in a browser nobody sees. A small server of
//! the test (`SAYDESK_SITE`) is the judge and records every click. The
//! user's own screen is never looked at and the mouse never moves, so
//! this can run while somebody works. What stands between the sentence
//! and the click is the real thing: dispatcher, loop, memory, offers.

use super::planner;
use agent_core::brain::*;
use agent_core::dispatcher::{AskResult, Dispatcher};
use agent_core::elements::{ElementKind, Found, Pressed, ScreenItem};
use agent_core::platform::{BoxFuture, CancelToken, Capture, FillText, Platform};
use agent_core::protocol::{CmdError, CmdResult, CommandRequest, HandlerOutput, PcState};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: (i64, i64) = (1366, 768);

type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;

struct Browser {
    socket: Mutex<(Socket, u64)>,
    child: Mutex<std::process::Child>,
    profile: std::path::PathBuf,
    done: Mutex<Vec<String>>,
    /// The test's own "PC": folders only this test works in.
    desk: std::path::PathBuf,
    site: String,
}

impl Browser {
    /// Facebook of the test, never the real one. Nothing else outside.
    fn place(&self, url: &str) -> String {
        let plain = url.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
        if url.starts_with(&self.site) {
            url.to_string()
        } else if plain.starts_with("messenger.com") || plain.starts_with("m.me") || plain.starts_with("facebook.com/messages") {
            format!("{}/fb/messages", self.site)
        } else if plain.starts_with("facebook.com") || plain.starts_with("m.facebook.com") || plain.starts_with("fb.com") {
            format!("{}/fb", self.site)
        } else {
            format!("{}/outside", self.site)
        }
    }
    /// A folder of the test's PC by its name or path.
    fn folder(&self, name: &str) -> Option<std::path::PathBuf> {
        let name = name.trim().trim_end_matches(['/', '\\']);
        let whole = std::path::Path::new(name);
        if whole.is_absolute() {
            return (whole.starts_with(&self.desk) && whole.is_dir()).then(|| whole.to_path_buf());
        }
        agent_core::platform::shared::nearest_folder(&self.desk, &name.to_lowercase(), Instant::now() + Duration::from_secs(3))
    }
    fn make(&self, params: &Map<String, Value>, file: bool) -> CmdResult {
        use agent_core::platform::shared;
        let mut params = params.clone();
        let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("").replace('\\', "/");
        let parent = params.get("parent").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (before, last) = name.rsplit_once('/').unwrap_or(("", &name));
        let wanted = [parent.as_str(), before].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/");
        let wanted = if wanted.is_empty() { "Documents".to_string() } else { wanted };
        let folder = self.folder(&wanted)
            .ok_or_else(|| CmdError::new("folder_not_found", format!("I found no folder called '{wanted}'.")))?;
        params.insert("name".into(), last.into());
        params.insert("parent".into(), folder.display().to_string().into());
        if file { shared::create_file(&params) } else { shared::create_folder(&params) }
    }
    fn start(program: &str, site: &str, desk: std::path::PathBuf) -> Self {
        let url = format!("{site}/start");
        let profile = std::env::temp_dir().join(format!("saydesk-hidden-{}", std::process::id()));
        let child = std::process::Command::new(program)
            .args(["--headless=new", "--remote-debugging-port=0", "--no-first-run", "--disable-extensions"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(url)
            .spawn()
            .unwrap();
        let mut port = String::new();
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            if let Ok(text) = std::fs::read_to_string(profile.join("DevToolsActivePort")) {
                port = text.lines().next().unwrap_or_default().to_string();
                break;
            }
        }
        let mut address = None;
        for _ in 0..50 {
            let tabs: Value = ureq::get(&format!("http://127.0.0.1:{port}/json/list")).call().unwrap().into_json().unwrap();
            address = tabs.as_array().unwrap().iter()
                .find(|t| t["type"] == "page" && t["url"].as_str().is_some_and(|u| u.starts_with("http")))
                .and_then(|t| t["webSocketDebuggerUrl"].as_str().map(str::to_string));
            if address.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (socket, _) = tungstenite::connect(address.unwrap()).unwrap();
        let browser = Self { socket: Mutex::new((socket, 0)), child: Mutex::new(child), profile, done: Mutex::default(), desk, site: site.to_string() };
        browser.ask("Emulation.setDeviceMetricsOverride", json!({"width": SIZE.0, "height": SIZE.1, "deviceScaleFactor": 1, "mobile": false}));
        browser
    }

    fn ask(&self, method: &str, params: Value) -> Value {
        let mut guard = self.socket.lock().unwrap();
        guard.1 += 1;
        let id = guard.1;
        let text = json!({"id": id, "method": method, "params": params}).to_string();
        guard.0.send(tungstenite::Message::Text(text)).unwrap();
        loop {
            let tungstenite::Message::Text(text) = guard.0.read().unwrap() else { continue };
            let answer: Value = serde_json::from_str(&text).unwrap();
            if answer["id"] == id {
                return answer["result"].clone();
            }
        }
    }
    fn js(&self, code: &str) -> Value {
        self.ask("Runtime.evaluate", json!({"expression": code, "returnByValue": true, "awaitPromise": true}))["result"]["value"].clone()
    }
    fn settle(&self) {
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(60));
            if self.js("document.readyState") == "complete" {
                break;
            }
        }
    }
    fn click(&self, x: i64, y: i64) {
        for kind in ["mousePressed", "mouseReleased"] {
            self.ask("Input.dispatchMouseEvent", json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}));
        }
        self.settle();
    }
    fn key(&self, keys: &str) {
        let last = keys.to_lowercase();
        let last = last.rsplit('+').next().unwrap_or("").trim();
        let (name, code) = match last {
            "enter" => ("Enter", 13), "tab" => ("Tab", 9), "esc" | "escape" => ("Escape", 27),
            "pagedown" => ("PageDown", 34), "pageup" => ("PageUp", 33), "end" => ("End", 35), "home" => ("Home", 36),
            _ => return,
        };
        let text = if name == "Enter" { "\r" } else { "" };
        self.ask("Input.dispatchKeyEvent", json!({"type": "keyDown", "key": name, "code": name, "windowsVirtualKeyCode": code, "text": text}));
        self.ask("Input.dispatchKeyEvent", json!({"type": "keyUp", "key": name, "code": name, "windowsVirtualKeyCode": code}));
        self.settle();
    }
    fn items(&self) -> Vec<ScreenItem> {
        let found = self.js(r#"[...document.querySelectorAll('a,button,input,select,textarea')].map(e=>{
            const r=e.getBoundingClientRect(); if(r.width<2||r.bottom<4||r.top>innerHeight-4) return null;
            const t=e.type||'', tag=e.tagName;
            const own=e.closest('label'); let before=e.previousElementSibling;
            const name=(own?own.innerText:'')||e.getAttribute('aria-label')||(tag=='A'||tag=='BUTTON'?e.innerText:'')||(before&&before.tagName=='LABEL'?before.innerText:'')||e.name||e.id;
            const kind=tag=='A'?'Link':tag=='BUTTON'?'Button':tag=='SELECT'?'Choice':(t=='checkbox'||t=='radio')?'Check':'Field';
            return {name:name.trim(),kind,x:Math.round(r.left),y:Math.round(r.top),w:Math.round(r.width),h:Math.round(r.height),
              value:kind=='Field'?e.value:kind=='Choice'?(e.selectedOptions[0]||{}).text:null,on:kind=='Check'?e.checked:null,focused:document.activeElement===e}}).filter(Boolean)"#);
        found.as_array().into_iter().flatten().map(|f| {
            let n = |key: &str| f[key].as_i64().unwrap_or(0);
            ScreenItem {
                name: f["name"].as_str().unwrap_or("").into(),
                kind: match f["kind"].as_str().unwrap_or("") {
                    "Link" => ElementKind::Link, "Button" => ElementKind::Button, "Choice" => ElementKind::Choice,
                    "Check" => ElementKind::Check, _ => ElementKind::Field,
                },
                rect: (n("x"), n("y"), n("w"), n("h")),
                value: f["value"].as_str().map(str::to_string),
                on: f["on"].as_bool(),
                focused: f["focused"] == true,
                window: 1,
                ..Default::default()
            }
        }).collect()
    }
    fn again(&self, item: &ScreenItem) -> Option<ScreenItem> {
        self.items().into_iter()
            .filter(|i| i.name == item.name && i.kind == item.kind)
            .min_by_key(|i| (i.rect.0 - item.rect.0).abs() + (i.rect.1 - item.rect.1).abs())
    }
    fn stop(&self) {
        self.ask("Browser.close", json!({}));
        std::thread::sleep(Duration::from_millis(500));
        let _ = self.child.lock().unwrap().kill();
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

impl Platform for Browser {
    fn execute<'a>(&'a self, command: &'a str, params: &'a Map<String, Value>, _: CancelToken) -> BoxFuture<'a, CmdResult> {
        Box::pin(async move {
            self.done.lock().unwrap().push(command.to_string());
            let text = |key: &str| params.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let number = |key: &str| params.get(key).and_then(|v| v.as_f64()).unwrap_or(0.0) as i64;
            match command {
                "mouse_click" => self.click(number("x"), number("y")),
                "open_url" => {
                    self.ask("Page.navigate", json!({"url": self.place(&text("url"))}));
                    self.settle();
                }
                "type_text" => {
                    // As on a real PC: letters need a box to go into.
                    if self.js("/^(INPUT|TEXTAREA)$/.test(document.activeElement.tagName)") != true {
                        return Err(CmdError::new("no_text_box", "Nothing was written: the cursor is in no text box. Say which box to write in."));
                    }
                    self.ask("Input.insertText", json!({"text": text("text")})); }
                "key_press" => self.key(&text("keys")),
                "mouse_scroll" => { self.js(&format!("scrollBy(0,{})", -100 * number("amount"))); }
                "open_app" if text("name").to_lowercase().contains("chrome") => {
                    self.ask("Page.navigate", json!({"url": format!("{}/newtab", self.site)}));
                    self.settle();
                }
                "open_folder" => {
                    let folder = self.folder(&text("path"))
                        .ok_or_else(|| CmdError::new("folder_not_found", format!("I found no folder called '{}'.", text("path"))))?;
                    let part = folder.strip_prefix(&self.desk).unwrap().display().to_string().replace('\\', "/").replace(' ', "%20");
                    self.ask("Page.navigate", json!({"url": format!("{}/explorer?{part}", self.site)}));
                    self.settle();
                    return Ok(HandlerOutput::msg(format!("Folder opened: {}", folder.display())));
                }
                "create_file" => return self.make(params, true),
                "create_folder" => return self.make(params, false),
                "open_app" => return Err(CmdError::new("app_not_found", "No such app.")),
                other => return Err(CmdError::new("not_supported", format!("{other} is not possible in this browser."))),
            }
            Ok(HandlerOutput::msg("Done."))
        })
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn virtual_screen(&self) -> (i64, i64, i64, i64) {
        (0, 0, SIZE.0, SIZE.1)
    }
    fn find_folder(&self, name: &str) -> Option<std::path::PathBuf> {
        self.folder(name)
    }
    fn front_window(&self) -> Option<(i64, String)> {
        Some((1, self.js("document.title").as_str().unwrap_or("browser").to_string()))
    }
    fn capture<'a>(
        &'a self, _: &'a str, _: &'a str, _: u8, _: u32, _: &'a agent_core::masking::CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async move {
            use base64::Engine;
            let shot = self.ask("Page.captureScreenshot", json!({"format": "jpeg", "quality": 70}));
            let bytes = base64::engine::general_purpose::STANDARD.decode(shot["data"].as_str().unwrap()).unwrap();
            Ok(Capture { bytes, format: "jpeg".into(), width: SIZE.0 as u32, height: SIZE.1 as u32, masked: false, mask_reason: None })
        })
    }
    fn screen_items<'a>(&'a self, _: bool) -> BoxFuture<'a, (Vec<ScreenItem>, Vec<String>)> {
        Box::pin(async move {
            let words = self.js("document.body.innerText").as_str().unwrap_or("").lines().map(str::to_string).filter(|l| !l.trim().is_empty()).collect();
            (self.items(), words)
        })
    }
    fn press_item<'a>(&'a self, item: &'a ScreenItem, _: bool) -> BoxFuture<'a, Result<Pressed, String>> {
        Box::pin(async move {
            let now = self.again(item).ok_or("It is not there any more.")?;
            let (x, y) = now.center();
            Ok(Pressed::NeedsMouse(Found { x, y, name: now.name.clone(), button: now.kind == ElementKind::Button }))
        })
    }
    fn fill_item<'a>(&'a self, item: &'a ScreenItem, fill: &'a FillText, _: &'a Map<String, Value>) -> BoxFuture<'a, CmdResult> {
        Box::pin(async move {
            self.done.lock().unwrap().push("fill".into());
            let now = self.again(item).ok_or_else(|| CmdError::new("not_found", "That box is not there any more."))?;
            let (x, y) = now.center();
            let at = format!("document.elementFromPoint({x},{y})");
            if now.kind == ElementKind::Choice {
                let chosen = self.js(&format!(
                    "(()=>{{const e={at};const o=[...e.options].find(o=>o.text.toLowerCase()==={}.toLowerCase());if(!o)return [...e.options].map(o=>o.text).join(', ');e.value=o.value;e.dispatchEvent(new Event('change',{{bubbles:true}}));return true}})()",
                    json!(fill.text)
                ));
                return match chosen == true {
                    true => Ok(HandlerOutput::msg(format!("Chose \"{}\".", fill.text))),
                    false => Err(CmdError::new("not_found", format!("The list has no entry \"{}\". It has: {}", fill.text, chosen.as_str().unwrap_or_default()))),
                };
            }
            if fill.append != Some(true) {
                self.js(&format!("(()=>{{const e={at};e.focus();e.select()}})()"));
            } else {
                self.js(&format!("{at}.focus()"));
            }
            self.ask("Input.insertText", json!({"text": fill.text}));
            if fill.enter {
                self.key("enter");
            }
            Ok(HandlerOutput::msg("Written, the text is in the box."))
        })
    }
}

struct Clocked(Arc<dyn StepPlanner>, Mutex<Vec<(u128, bool)>>);
impl agent_core::ProviderPlanner for Clocked {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn plan<'a>(&'a self, text: &'a str) -> BoxFuture<'a, agent_core::PlanOutcome> {
        self.0.plan(text)
    }
}
impl StepPlanner for Clocked {
    fn identity(&self) -> BrainIdentity {
        self.0.identity()
    }
    fn is_connected(&self) -> bool {
        true
    }
    fn sees_screen(&self) -> bool {
        self.0.sees_screen()
    }
    fn plan_step<'a>(&'a self, request: &'a StepRequest) -> BoxFuture<'a, Result<StepDecision, agent_core::dispatcher::ProviderError>> {
        Box::pin(async move {
            let began = Instant::now();
            let answer = self.0.plan_step(request).await;
            let took = began.elapsed().as_millis();
            self.1.lock().unwrap().push((took, answer.is_ok()));
            let said = match &answer {
                Ok(a) => format!("{} then {} {}", serde_json::to_string(&a.action).unwrap(), a.then.len(), a.note.as_deref().unwrap_or("")),
                Err(e) => format!("{e:?}"),
            };
            println!("   AI {took} ms, told {} old jobs: {}", request.memory.len(), said.chars().take(260).collect::<String>());
            answer
        })
    }
}

struct Yes;
impl PhoneChannel for Yes {
    fn progress(&self, message: &str) {
        println!("  {message}");
    }
    fn confirm<'a>(&'a self, message: &'a str, _: Duration) -> BoxFuture<'a, AskResult> {
        println!("  ASKED: {message}");
        Box::pin(async { AskResult::Approved })
    }
    fn ask_question<'a>(&'a self, question: &'a str, _: Duration) -> BoxFuture<'a, Option<String>> {
        println!("  QUESTION: {question}");
        Box::pin(async { std::env::var("SAYDESK_ANSWER").ok().filter(|a| !a.is_empty()) })
    }
}

/// SAYDESK_BRAIN: chatgpt or claude. SAYDESK_SAY: what is said, one
/// after the other, split by "||". SAYDESK_WANT: as in `real_tasks`.
/// SAYDESK_ANSWER: what the user says when asked something.
/// SAYDESK_SENT: "person=how the message begins", split by "|", all
/// that went out. SAYDESK_DESK: the folder that plays the PC.
/// SAYDESK_SECONDS: the longest time for one of them, 150 if not given.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a real AI and a hidden browser"]
async fn hidden_task() {
    let site = std::env::var("SAYDESK_SITE").unwrap();
    let program = std::env::var("SAYDESK_BROWSER").unwrap();
    let want = std::env::var("SAYDESK_WANT").unwrap_or_default();
    let brain: Arc<dyn StepPlanner> = match std::env::var("SAYDESK_BRAIN").as_deref() {
        Ok("claude") => Arc::new(planner::ClaudeCodePlanner),
        Ok("gemini") => Arc::new(planner::GeminiPlanner {
            api_key: super::default_store().get(super::secret_store::KEY_GEMINI).expect("no Gemini key is saved on this PC"),
        }),
        _ => Arc::new(planner::ChatGptPlanner { secrets: super::default_store() }),
    };
    // SAYDESK_STRONG: another model for the hard jobs, to compare.
    for brain in ["chatgpt_strong", "claude_code_strong"] {
        super::set_model_choice(brain, &std::env::var("SAYDESK_STRONG").unwrap_or_default());
    }
    let clock = Arc::new(Clocked(brain, Mutex::default()));
    ureq::get(&format!("{site}/reset")).call().unwrap();
    let desk = std::path::PathBuf::from(std::env::var("SAYDESK_DESK").unwrap_or_else(|_| std::env::temp_dir().join("saydesk-desk").display().to_string()));
    let _ = std::fs::remove_dir_all(&desk);
    for folder in ["Documents", "Downloads", "Desktop", "Work", "Projects/Client B"] {
        std::fs::create_dir_all(desk.join(folder)).unwrap();
    }
    let browser = Arc::new(Browser::start(&program, &site, desk.clone()));
    let dir = std::env::temp_dir().join(format!("saydesk-hidden-pc-{}", std::process::id()));
    let pc = Dispatcher::new(
        browser.clone(),
        Arc::new(agent_core::routines::RoutineStore::new(dir.join("history.json"))),
        Arc::new(agent_core::action_log::ActionLog::new(dir.join("logs"))),
        None,
        Arc::new(agent_core::masking::MaskToggle::new(dir.join("config.json"))),
    );
    let mut settings = agent_core::config::AgentConfig::default();
    settings.extra.insert("cloudScreenConsent".into(), true.into());
    pc.sync_settings_from_config(&settings);
    pc.set_desk_asker(Some(Arc::new(Yes)));
    let control = BrainControl::default();
    control.set_probe(Arc::new(Nobody));
    let config = BrainConfig { control, save_recipes: false, ..Default::default() };
    pc.set_brain(Some(BrainRuntime::new(
        BrainRouter::new(vec![clock.clone()]),
        Arc::new(InMemoryRecipeStore::default()),
        config,
    )));
    let mut failed = Vec::new();
    for said in std::env::var("SAYDESK_SAY").unwrap().split("||") {
        println!("USER: {said}");
        let began = Instant::now();
        let longest = std::env::var("SAYDESK_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
        let result = tokio::time::timeout(Duration::from_secs(longest), pc.execute(CommandRequest::new_text(said.trim()), "desk-type")).await;
        match result {
            Ok(r) => {
                println!("END {:.1}s ok={} {} | offers {:?}", began.elapsed().as_secs_f32(), r.ok, r.message, pc.memory().offers());
                if !r.ok {
                    failed.push(r.message);
                }
            }
            Err(_) => failed.push("not finished in time".into()),
        }
    }
    let seen: Value = ureq::get(&format!("{site}/state")).call().unwrap().into_json().unwrap();
    for entry in seen.as_array().into_iter().flatten() {
        println!("  JUDGE: {} {} {}", entry["page"], entry["k"], entry["d"]);
    }
    let mut files = Vec::new();
    let mut folders = vec![desk.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let name = path.strip_prefix(&desk).unwrap().display().to_string().replace('\\', "/");
            if path.is_dir() {
                files.push(format!("{name}/"));
                folders.push(path);
            } else {
                files.push(format!("{name}={}", std::fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    println!("  FILES: {files:?}");
    browser.stop();
    let _ = std::fs::remove_dir_all(&desk);
    let _ = std::fs::remove_dir_all(&dir);
    let times: Vec<u128> = clock.1.lock().unwrap().iter().map(|t| t.0).collect();
    println!("AI answers: {} in {:?} ms", times.len(), times);
    // The messages that went out, in order, each to one person, no more.
    let sent: Vec<String> = seen.as_array().into_iter().flatten().filter(|e| e["k"] == "sent")
        .filter_map(|e| serde_json::from_str::<Value>(e["d"].as_str()?).ok())
        .map(|d| format!("{}={}", d["to"].as_str().unwrap_or("?"), d["text"].as_str().unwrap_or("?")))
        .collect();
    println!("  SENT: {sent:?}");
    if let Ok(right) = std::env::var("SAYDESK_SENT") {
        let right: Vec<&str> = right.split('|').filter(|s| !s.is_empty()).collect();
        // Small differences in writing ("Assalamu") are for the reader.
        assert_eq!(sent.len(), right.len(), "messages sent");
        for (sent, right) in sent.iter().zip(right) {
            assert!(sent.to_lowercase().starts_with(&right.to_lowercase()) && sent.chars().count() <= right.chars().count() + 6, "{sent} is not {right}");
        }
    }
    let all = format!("{seen} {}", files.join(" ")).replace('\u{feff}', "").replace("\r\n", "\n");
    let missed: Vec<&str> = want.split('|').filter(|w| !w.is_empty())
        .filter(|w| match w.strip_prefix('!') { Some(not) => all.contains(not), None => !all.contains(*w) })
        .collect();
    assert!(missed.is_empty() && failed.is_empty(), "not as asked: {missed:?} {failed:?}");
}

struct Nobody;
impl UserActivityProbe for Nobody {
    fn snapshot(&self) -> agent_core::platform::InputSnapshot {
        Default::default()
    }
}
