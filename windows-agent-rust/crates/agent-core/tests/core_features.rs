//! Core feature parity: timers/reminders, keyboard-shortcut catalog,
//! private mode + autonomy gate, custom instructions, undo of
//! reversible file actions, usage counters.

use agent_core::action_log::ActionLog;
use agent_core::config::{AgentConfig, AutonomyLevel, UsageCounters};
use agent_core::dispatcher::{
    gate_ask_message, key_combos_for, AskResult, ConfirmHub, Dispatcher, PlanOutcome, ProviderPlanner,
};
use agent_core::masking::MaskToggle;
use agent_core::parser::parse;
use agent_core::platform::{BoxFuture, CancelToken, Capture, Platform, StubPlatform};
use agent_core::protocol::{CmdError, CmdResult, CommandRequest, Frame, HandlerOutput, PcState};
use agent_core::routines::RoutineStore;
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

// ---------- parser ----------

fn parsed(text: &str) -> (String, Map<String, Value>) {
    let p = parse(text).unwrap_or_else(|| panic!("{text:?} did not parse"));
    (p.command, p.params)
}

#[test]
fn timer_parser_english_bangla_banglish() {
    let (cmd, params) = parsed("set a timer for 10 minutes");
    assert_eq!(cmd, "timer_set");
    assert_eq!(params["seconds"], 600);

    let (cmd, params) = parsed("১০ মিনিটের timer দাও");
    assert_eq!(cmd, "timer_set");
    assert_eq!(params["seconds"], 600);

    let (cmd, params) = parsed("10 minuter timer dao");
    assert_eq!(cmd, "timer_set");
    assert_eq!(params["seconds"], 600);

    let (_, params) = parsed("set a timer for 1 hour 30 minutes");
    assert_eq!(params["seconds"], 5400);

    let (_, params) = parsed("আধা ঘণ্টার timer দাও");
    assert_eq!(params["seconds"], 1800);

    let (cmd, params) = parsed("remind me in 5 minutes to drink water");
    assert_eq!(cmd, "timer_set");
    assert_eq!(params["seconds"], 300);
    assert_eq!(params["text"], "drink water");

    let (cmd, params) = parsed("৫ মিনিট পর মনে করিয়ে দাও ওষুধ খেতে");
    assert_eq!(cmd, "timer_set");
    assert_eq!(params["seconds"], 300);
    assert_eq!(params["text"], "ওষুধ খেতে");

    assert_eq!(parsed("timer list").0, "timer_list");
    assert_eq!(parsed("কী কী timer আছে").0, "timer_list");
    assert_eq!(parsed("cancel timer").0, "timer_cancel");
    let (cmd, params) = parsed("cancel timer 2");
    assert_eq!(cmd, "timer_cancel");
    assert_eq!(params["id"], 2);
    assert_eq!(parsed("timer বন্ধ করো").0, "timer_cancel");

    // No duration, no guess.
    assert!(parse("timer দাও").is_none());
    // A clock time is not a duration.
    assert!(parse("alarm at 7").is_none());
}

#[test]
fn shortcut_parser() {
    for (text, command) in [
        ("next tab", "next_tab"),
        ("পরের tab", "next_tab"),
        ("porer tab", "next_tab"),
        ("previous tab", "previous_tab"),
        ("আগের tab", "previous_tab"),
        ("new tab", "new_tab"),
        ("নতুন tab খোলো", "new_tab"),
        ("close tab", "close_tab"),
        ("close the tab", "close_tab"),
        ("tabটা বন্ধ করো", "close_tab"),
        ("paste it here", "paste"),
        ("tab বন্ধ করো", "close_tab"),
        ("zoom in", "zoom_in"),
        ("zoom বাড়াও", "zoom_in"),
        ("zoom out", "zoom_out"),
        ("zoom কমাও", "zoom_out"),
        ("zoom reset", "zoom_reset"),
        ("bold করো", "bold_selection"),
        ("make it bold", "bold_selection"),
        ("italic করো", "italic_selection"),
        ("underline করো", "underline_selection"),
        ("select all", "select_all"),
        ("সব select করো", "select_all"),
        ("copy করো", "copy"),
        ("paste করো", "paste"),
        ("cut করো", "cut"),
        ("redo করো", "redo"),
        ("undo", "undo_last"),
        ("আগের কাজটা ফেরত নাও", "undo_last"),
        ("find in page", "find_in_page"),
        ("page-এ খোঁজো", "find_in_page"),
        ("refresh করো", "refresh_page"),
        ("go back", "browser_back"),
        ("আগের page-এ যাও", "browser_back"),
        ("go forward", "browser_forward"),
        ("পরের page-এ যাও", "browser_forward"),
        ("minimize করো", "minimize_window"),
        ("maximize করো", "maximize_window"),
        ("task view", "task_view"),
        ("সব window দেখাও", "task_view"),
        ("screenshot clipboard-এ নাও", "screenshot_to_clipboard"),
        ("copy screenshot", "screenshot_to_clipboard"),
        ("usage", "usage_status"),
        // Existing behavior kept: show desktop is not minimize-one,
        // plain screenshot is not screenshot-to-clipboard.
        ("সব minimize করো", "show_desktop"),
        ("স্ক্রিনশট নাও", "screenshot"),
    ] {
        assert_eq!(parsed(text).0, command, "{text:?}");
    }
    let (cmd, params) = parsed("find hello in page");
    assert_eq!(cmd, "find_in_page");
    assert_eq!(params["query"], "hello");
}

#[test]
fn shortcut_key_combos() {
    assert_eq!(key_combos_for("next_tab"), Some(&["ctrl+tab"][..]));
    assert_eq!(key_combos_for("previous_tab"), Some(&["ctrl+shift+tab"][..]));
    assert_eq!(key_combos_for("zoom_in"), Some(&["ctrl+equals"][..]));
    assert_eq!(key_combos_for("zoom_reset"), Some(&["ctrl+0"][..]));
    assert_eq!(key_combos_for("bold_selection"), Some(&["ctrl+b"][..]));
    assert_eq!(key_combos_for("close_tab"), Some(&["ctrl+w"][..]));
    assert_eq!(key_combos_for("task_view"), Some(&["win+tab"][..]));
    assert_eq!(key_combos_for("screenshot_to_clipboard"), Some(&["printscreen"][..]));
    assert_eq!(key_combos_for("minimize_window"), Some(&["alt+space", "n"][..]));
    assert_eq!(key_combos_for("open_app"), None);
}

// ---------- config ----------

#[test]
fn config_new_fields_roundtrip_and_repair() {
    let dir = std::env::temp_dir().join(format!("rpca-cfg-feat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        r#"{"pairingCode":"SHORT123","privateMode":true,
            "autonomyLevel":"ask-every-action",
            "customInstructions":"  Always open email in the browser.  ",
            "usage":{"date":"2000-01-01","commandsToday":9,"liveSessionsToday":3}}"#,
    )
    .unwrap();
    let cfg = AgentConfig::load(&path);
    assert!(cfg.private_mode);
    assert!(!cfg.cloud_providers_allowed());
    assert_eq!(cfg.autonomy_level, AutonomyLevel::AskEveryAction);
    assert_eq!(cfg.custom_instructions, "Always open email in the browser.");
    let prompt = cfg.custom_instructions_for_prompt().unwrap();
    assert!(prompt.contains("Always open email in the browser."));
    // Stale usage date reads as zero for today.
    assert_eq!(cfg.usage_today().commands_today, 0);
    cfg.save(&path).unwrap();
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(raw["privateMode"], true);
    assert_eq!(raw["autonomyLevel"], "ask-every-action");
    assert_eq!(raw["customInstructions"], "Always open email in the browser.");

    // An unknown autonomy value must not break the whole config.
    std::fs::write(&path, r#"{"pairingCode":"SHORT123","autonomyLevel":"whatever"}"#).unwrap();
    let cfg = AgentConfig::load(&path);
    assert_eq!(cfg.pairing_code, "SHORT123");
    assert_eq!(cfg.autonomy_level, AutonomyLevel::AskRiskyOnly);
    assert!(cfg.custom_instructions_for_prompt().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn usage_counters_roll_over_by_day() {
    let mut usage = UsageCounters {
        date: "2000-01-01".to_string(),
        commands_today: 5,
        live_sessions_today: 2,
    };
    usage.record_command();
    assert_eq!(usage.commands_today, 1);
    assert_eq!(usage.live_sessions_today, 0);
    usage.record_live_session();
    assert_eq!(usage.live_sessions_today, 1);
    assert_eq!(usage.date, UsageCounters::today());
}

// ---------- autonomy gate ----------

#[test]
fn gate_rules_per_autonomy_level() {
    let p = Map::new();
    // Default: gated asks, ordinary commands run.
    assert!(gate_ask_message("lock", &p, AutonomyLevel::AskRiskyOnly, "phone").is_some());
    assert!(gate_ask_message("zip_path", &p, AutonomyLevel::AskRiskyOnly, "phone").is_some());
    assert!(gate_ask_message("volume", &p, AutonomyLevel::AskRiskyOnly, "phone").is_none());
    assert!(gate_ask_message("next_tab", &p, AutonomyLevel::AskRiskyOnly, "phone").is_none());
    // Ask every action: actions ask, read-only never does.
    assert!(gate_ask_message("volume", &p, AutonomyLevel::AskEveryAction, "phone").is_some());
    assert!(gate_ask_message("next_tab", &p, AutonomyLevel::AskEveryAction, "phone").is_some());
    assert!(gate_ask_message("ping", &p, AutonomyLevel::AskEveryAction, "phone").is_none());
    assert!(gate_ask_message("timer_list", &p, AutonomyLevel::AskEveryAction, "phone").is_none());
    // Never except destructive: zip/rename run, destructive asks.
    assert!(gate_ask_message("zip_path", &p, AutonomyLevel::AskNeverExceptDestructive, "phone").is_none());
    assert!(gate_ask_message("rename_path", &p, AutonomyLevel::AskNeverExceptDestructive, "phone").is_none());
    assert!(gate_ask_message("empty_recycle_bin", &p, AutonomyLevel::AskNeverExceptDestructive, "phone").is_some());
    assert!(gate_ask_message("shutdown_pc", &p, AutonomyLevel::AskNeverExceptDestructive, "phone").is_some());
    assert!(gate_ask_message("undo_last", &p, AutonomyLevel::AskNeverExceptDestructive, "phone").is_some());
    // Routines are pre-approved at every level; brain-confirmed
    // steps only re-ask under ask-every-action.
    assert!(gate_ask_message("lock", &p, AutonomyLevel::AskEveryAction, "routine").is_none());
    assert!(gate_ask_message("lock", &p, AutonomyLevel::AskRiskyOnly, "brain-confirmed").is_none());
    assert!(gate_ask_message("volume", &p, AutonomyLevel::AskEveryAction, "brain-confirmed").is_some());
}

// ---------- dispatcher with a recording fake platform ----------

#[derive(Default)]
struct FakePlatform {
    calls: Mutex<Vec<(String, Map<String, Value>)>>,
}

impl Platform for FakePlatform {
    fn execute<'a>(
        &'a self,
        command: &'a str,
        params: &'a Map<String, Value>,
        _cancel: CancelToken,
    ) -> BoxFuture<'a, CmdResult> {
        self.calls.lock().unwrap().push((command.to_string(), params.clone()));
        Box::pin(async { Ok(HandlerOutput::msg("done")) })
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn capture<'a>(
        &'a self,
        _monitor: &'a str,
        _format: &'a str,
        _quality: u8,
        _max_width: u32,
        _privacy: &agent_core::masking::CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async { Err(CmdError::new("no_capture", "fake")) })
    }
}

/// A drawing app with menus inside menus. Each click opens the next
/// one, and only what is open can be found, as on a real PC.
#[derive(Default)]
struct MenuPc {
    open: Mutex<Vec<&'static str>>,
    front: Mutex<String>,
    strokes: Mutex<usize>,
    tools: Mutex<Vec<String>>,
}

impl MenuPc {
    const MENUS: &'static [(&'static str, &'static str, i64)] = &[
        ("", "File", 10), ("", "Pencil", 20), ("", "Black", 30), ("", "Red", 40),
        ("File", "Save as", 110), ("File", "Delete file", 120),
        ("Save as", "PNG picture", 210), ("Save as", "JPEG picture", 220),
    ];
    fn seen(&self) -> Vec<(&'static str, i64)> {
        let open = self.open.lock().unwrap();
        let now = open.last().copied().unwrap_or("");
        Self::MENUS.iter().filter(|(of, ..)| *of == now || of.is_empty()).map(|(_, name, x)| (*name, *x)).collect()
    }
}

impl Platform for MenuPc {
    fn execute<'a>(&'a self, command: &'a str, params: &'a Map<String, Value>, _: CancelToken) -> BoxFuture<'a, CmdResult> {
        Box::pin(async move {
            if command == "open_app" {
                *self.front.lock().unwrap() = "mspaint.exe".into();
            }
            if command == "mouse_click" {
                let hit = self.seen().into_iter().find(|(_, x)| json!(x) == params["x"]);
                if let Some((name, _)) = hit {
                    self.open.lock().unwrap().push(name);
                    self.tools.lock().unwrap().push(name.into());
                }
            }
            Ok(HandlerOutput::msg("done"))
        })
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn capture<'a>(
        &'a self, _: &'a str, _: &'a str, _: u8, _: u32, _: &agent_core::masking::CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async { Err(CmdError::new("no_capture", "fake")) })
    }
    fn front_window(&self) -> Option<(i64, String)> {
        Some((1, self.front.lock().unwrap().clone()))
    }
    fn find_element<'a>(
        &'a self, target: &'a str, _: Option<(i64, i64)>,
    ) -> BoxFuture<'a, Option<agent_core::elements::Found>> {
        Box::pin(async move {
            let (name, x) = self.seen().into_iter().find(|(name, _)| name.eq_ignore_ascii_case(target))?;
            Some(agent_core::elements::Found { x, y: 5, name: name.into(), button: true })
        })
    }
    fn canvas<'a>(&'a self) -> BoxFuture<'a, Option<((i64, i64, i64, i64), bool)>> {
        let paint = self.front.lock().unwrap().contains("mspaint");
        Box::pin(async move { Some(((100, 100, 800, 600), paint)) })
    }
    fn draw_strokes<'a>(&'a self, strokes: &'a [Vec<(i64, i64)>], _: CancelToken) -> BoxFuture<'a, Result<(), CmdError>> {
        for (x, y) in strokes.iter().flatten() {
            assert!((100..=900).contains(x) && (100..=700).contains(y), "outside the canvas: {x},{y}");
        }
        *self.strokes.lock().unwrap() += strokes.len();
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn options_inside_options_are_reached_by_their_names() {
    let pc = Arc::new(MenuPc::default());
    let dispatcher = test_dispatcher(pc.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("File > Save as > PNG picture"), "gui").await;
    assert!(result.ok, "{}", result.message);
    assert_eq!(*pc.tools.lock().unwrap(), ["File", "Save as", "PNG picture"]);

    // Something that is not there: nothing else is pressed instead, and
    // the answer says how far it came.
    let pc = Arc::new(MenuPc::default());
    let dispatcher = test_dispatcher(pc.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("File > Export"), "gui").await;
    assert!(!result.ok);
    assert!(result.message.contains("Export") && result.message.contains("File"), "{}", result.message);
    assert_eq!(*pc.tools.lock().unwrap(), ["File"]);

    // The last one deletes: it is found, but not pressed without a yes.
    let pc = Arc::new(MenuPc::default());
    let dispatcher = test_dispatcher(pc.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("File > Delete file"), "gui").await;
    assert_eq!(result.data.as_ref().unwrap()["needsConfirmation"], true, "{}", result.message);
    assert_eq!(*pc.tools.lock().unwrap(), ["File"]);

    // And not on the way to something harmless either.
    let pc = Arc::new(MenuPc::default());
    let dispatcher = test_dispatcher(pc.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("File > Delete file > Yes"), "gui").await;
    assert_eq!(result.data.as_ref().unwrap()["needsConfirmation"], true, "{}", result.message);
    assert_eq!(*pc.tools.lock().unwrap(), ["File"]);
}

/// "Show me, do not click" holds for the way through menus and for
/// drawing too.
#[tokio::test]
async fn show_only_presses_nothing_in_menus_and_paint() {
    let pc = Arc::new(MenuPc::default());
    let dispatcher = test_dispatcher(pc.clone(), None);
    dispatcher.apply_settings_update(json!({"annotateOnly": true}).as_object().unwrap());
    let result = dispatcher.execute(CommandRequest::new_text("File > Save as > PNG picture"), "gui").await;
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.data.unwrap()["shown"], true);
    let result = dispatcher.execute(CommandRequest::new_text("paint খুলে একটা বিড়াল আঁকো"), "gui").await;
    assert!(result.ok, "{}", result.message);
    assert!(pc.tools.lock().unwrap().is_empty(), "nothing was pressed");
    assert_eq!(*pc.strokes.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_cat_is_drawn_in_paint_and_on_the_screen() {
    let pc = Arc::new(MenuPc::default());
    let dispatcher = test_dispatcher(pc.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("paint খুলে একটা বিড়াল আঁকো"), "gui").await;
    assert!(result.ok, "{}", result.message);
    assert!(*pc.strokes.lock().unwrap() > 5, "a cat has more than a few lines");
    assert_eq!(pc.tools.lock().unwrap()[0], "Pencil");

    // Over the screen the mouse is not used at all.
    let pc = Arc::new(MenuPc::default());
    let dispatcher = test_dispatcher(pc.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("স্ক্রিনে একটা বিড়াল আঁকো"), "gui").await;
    assert!(result.ok, "{}", result.message);
    assert_eq!(result.data.unwrap()["where"], "screen");
    assert_eq!(*pc.strokes.lock().unwrap(), 0);
}

#[tokio::test]
async fn switched_off_nothing_runs_until_it_is_switched_on() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), None);
    let told = Arc::new(Mutex::new(Vec::new()));
    let heard = told.clone();
    dispatcher.set_power_sink(Some(Arc::new(move |on| {
        heard.lock().unwrap().push(on);
        (!on).then(|| "Call me by the clock.".to_string())
    })));
    let off = dispatcher.execute(CommandRequest::new_text("SayDesk বন্ধ হও"), "phone").await;
    assert!(off.ok && off.message == "Call me by the clock.", "{}", off.message);
    for text in ["next tab", "volume up"] {
        let result = dispatcher.execute(CommandRequest::new_text(text), "phone").await;
        assert_eq!(result.error.as_deref(), Some("asleep"), "{text}: {}", result.message);
    }
    assert!(platform.calls.lock().unwrap().is_empty());
    let on = dispatcher.execute(CommandRequest::new_text("SayDesk চালু হও"), "phone").await;
    assert!(on.ok, "{}", on.message);
    assert!(dispatcher.execute(CommandRequest::new_text("next tab"), "phone").await.ok);
    assert_eq!(*told.lock().unwrap(), [false, true]);
}

fn test_dispatcher(
    platform: Arc<dyn Platform>,
    hub: Option<Arc<ConfirmHub>>,
) -> Arc<Dispatcher> {
    let dir = std::env::temp_dir().join(format!(
        "rpca-feat-{}-{}",
        std::process::id(),
        agent_core::protocol::short_id()
    ));
    Dispatcher::new(
        platform,
        Arc::new(RoutineStore::new(dir.join("history.json"))),
        Arc::new(ActionLog::new(dir.join("logs"))),
        hub,
        Arc::new(MaskToggle::new(dir.join("config.json"))),
    )
}

fn answering_hub(approve: bool) -> Arc<ConfirmHub> {
    let hub = ConfirmHub::new();
    let (tx, mut rx) = mpsc::channel::<Frame>(64);
    hub.register_session(1, tx);
    let hub2 = hub.clone();
    tokio::spawn(async move {
        while let Some(Frame::Text(frame)) = rx.recv().await {
            let v: Value = serde_json::from_str(&frame).unwrap_or(Value::Null);
            if v["type"] == "confirm" {
                hub2.resolve(v["id"].as_str().unwrap(), approve);
            }
        }
    });
    hub
}

#[tokio::test]
async fn shortcuts_reach_platform_as_key_press() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), None);
    for text in ["next tab", "zoom in", "bold করো", "minimize করো", "screenshot clipboard-এ নাও"] {
        let result = dispatcher.execute(CommandRequest::new_text(text), "phone").await;
        assert!(result.ok, "{text}: {}", result.message);
    }
    let calls = platform.calls.lock().unwrap();
    let keys: Vec<&str> = calls
        .iter()
        .map(|(cmd, params)| match cmd.as_str() {
            "key_press" => params["keys"].as_str().unwrap(),
            other => other,
        })
        .collect();
    assert_eq!(keys, ["ctrl+tab", "ctrl+equals", "ctrl+b", "minimize_window", "printscreen"]);
}

#[tokio::test]
async fn timer_set_list_cancel_and_fire_notice() {
    let hub = ConfirmHub::new();
    let (tx, mut rx) = mpsc::channel::<Frame>(64);
    hub.register_session(1, tx);
    let dispatcher = test_dispatcher(Arc::new(FakePlatform::default()), Some(hub));
    let notices = Arc::new(Mutex::new(Vec::new()));
    let sink_notices = notices.clone();
    dispatcher.set_notice_sink(Some(Arc::new(move |msg: String| {
        sink_notices.lock().unwrap().push(msg);
    })));

    let set = dispatcher
        .execute(CommandRequest::new_text("remind me in 1 seconds to stretch"), "phone")
        .await;
    assert!(set.ok, "{}", set.message);
    assert_eq!(dispatcher.running_timers().len(), 1);

    let list = dispatcher.execute(CommandRequest::new_text("timer list"), "phone").await;
    assert!(list.ok);
    assert!(list.message.contains("stretch"), "{}", list.message);

    // The 1-second timer fires a notice frame + the desk sink.
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("timer notice in time")
        .expect("frame");
    let Frame::Text(text) = frame else { panic!("text frame") };
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["type"], "notice");
    assert!(v["message"].as_str().unwrap().contains("stretch"));
    assert_eq!(notices.lock().unwrap().len(), 1);
    assert!(dispatcher.running_timers().is_empty());

    // Cancel removes a pending timer so it never fires.
    let set = dispatcher
        .execute_structured("timer_set", json!({"seconds": 60}).as_object().unwrap().clone(), "phone")
        .await;
    assert!(set.ok);
    let cancel = dispatcher.execute(CommandRequest::new_text("cancel timer"), "phone").await;
    assert!(cancel.ok);
    assert!(dispatcher.running_timers().is_empty());
}

#[tokio::test]
async fn autonomy_gate_enforced_in_dispatcher() {
    // Ask-every-action with the phone saying no: even volume is held.
    let dispatcher = test_dispatcher(Arc::new(FakePlatform::default()), Some(answering_hub(false)));
    dispatcher.set_autonomy_level(AutonomyLevel::AskEveryAction);
    let result = dispatcher
        .execute_structured("volume", json!({"action": "up"}).as_object().unwrap().clone(), "phone")
        .await;
    assert!(!result.ok);
    assert_eq!(result.error.as_deref(), Some("permission_denied"));
    // Read-only still runs without asking.
    let ping = dispatcher.execute_structured("ping", Map::new(), "phone").await;
    assert!(ping.ok);

    // Ask-never-except-destructive: zip runs, emptying the bin asks.
    let dispatcher = test_dispatcher(Arc::new(FakePlatform::default()), Some(answering_hub(false)));
    dispatcher.set_autonomy_level(AutonomyLevel::AskNeverExceptDestructive);
    let zip = dispatcher
        .execute_structured("zip_path", json!({"path": "report.pdf"}).as_object().unwrap().clone(), "phone")
        .await;
    assert!(zip.ok, "{}", zip.message);
    let empty = dispatcher.execute_structured("empty_recycle_bin", Map::new(), "phone").await;
    assert!(!empty.ok);
    assert_eq!(empty.error.as_deref(), Some("permission_denied"));
}

struct CountingPlanner(Arc<Mutex<u32>>);
impl ProviderPlanner for CountingPlanner {
    fn name(&self) -> &str {
        "Gemini"
    }
    fn plan<'a>(&'a self, _text: &'a str) -> BoxFuture<'a, PlanOutcome> {
        *self.0.lock().unwrap() += 1;
        Box::pin(async { PlanOutcome::Cannot { message: "no".to_string() } })
    }
}

#[tokio::test]
async fn private_mode_blocks_cloud_planner_and_vision() {
    let calls = Arc::new(Mutex::new(0));
    let dispatcher = test_dispatcher(Arc::new(FakePlatform::default()), None);
    dispatcher.set_planner(Some(Arc::new(CountingPlanner(calls.clone()))));
    dispatcher.set_private_mode(true);

    let result = dispatcher
        .execute(CommandRequest::new_text("কিছু একটা অজানা কাজ করো"), "phone")
        .await;
    assert!(!result.ok);
    assert_eq!(result.error.as_deref(), Some("private_mode"));
    assert_eq!(*calls.lock().unwrap(), 0, "planner must not be called");

    // Built-in commands still work in private mode.
    let result = dispatcher.execute(CommandRequest::new_text("next tab"), "phone").await;
    assert!(result.ok, "{}", result.message);

    // Vision locate (cloud screenshot) is blocked too.
    let result = dispatcher
        .execute_structured(
            "vision_click",
            json!({"target": "Save button"}).as_object().unwrap().clone(),
            "phone",
        )
        .await;
    assert!(!result.ok);
    assert_eq!(result.error.as_deref(), Some("private_mode"));
}

#[tokio::test]
async fn usage_counters_increment_and_report() {
    let dispatcher = test_dispatcher(Arc::new(FakePlatform::default()), None);
    dispatcher.execute_structured("ping", Map::new(), "phone").await;
    dispatcher
        .execute_structured("volume", json!({"action": "up"}).as_object().unwrap().clone(), "phone")
        .await;
    dispatcher.execute(CommandRequest::new_text("next tab"), "phone").await;
    let usage = dispatcher.record_live_session_started();
    assert_eq!(usage.commands_today, 2, "ping is not counted");
    assert_eq!(usage.live_sessions_today, 1);

    let result = dispatcher.execute(CommandRequest::new_text("usage"), "phone").await;
    assert!(result.ok);
    let data = result.data.unwrap();
    assert_eq!(data["commandsToday"], 2);
    assert_eq!(data["liveSessionsToday"], 1);
}

// ---------- undo with the real (stub) file commands ----------

#[tokio::test]
async fn undo_reverses_create_rename_zip() {
    let dir = std::env::temp_dir().join(format!(
        "rpca-undo-{}-{}",
        std::process::id(),
        agent_core::protocol::short_id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let dispatcher = test_dispatcher(Arc::new(StubPlatform), None);

    // Nobody there to say yes: a rename must not happen.
    let file = dir.join("report.txt");
    std::fs::write(&file, "hello").unwrap();
    let rename = json!({"path": file.to_string_lossy(), "newName": "final.txt"});
    let result = dispatcher
        .execute_structured("rename_path", rename.as_object().unwrap().clone(), "phone")
        .await;
    assert_eq!(result.error.as_deref(), Some("permission_denied"));
    assert!(file.exists());
    dispatcher.set_desk_asker(Some(Arc::new(DeskYes(Mutex::default()))));

    // Create folder -> undo removes it.
    let folder = dir.join("Reports");
    let result = dispatcher
        .execute_structured(
            "create_folder",
            json!({"name": folder.to_string_lossy()}).as_object().unwrap().clone(),
            "phone",
        )
        .await;
    assert!(result.ok, "{}", result.message);
    assert!(folder.exists());
    let result = dispatcher.execute(CommandRequest::new_text("undo"), "phone").await;
    assert!(result.ok, "{}", result.message);
    assert!(!folder.exists(), "created folder removed by undo");

    // Rename -> undo renames back.
    let result = dispatcher
        .execute_structured(
            "rename_path",
            rename.as_object().unwrap().clone(),
            "desk",
        )
        .await;
    assert!(result.ok, "{}", result.message);
    assert!(dir.join("final.txt").exists());
    let result = dispatcher.execute_structured("undo_last", Map::new(), "phone").await;
    assert!(result.ok, "{}", result.message);
    assert!(file.exists(), "rename undone");
    assert!(!dir.join("final.txt").exists());

    // Zip (new archive) -> undo deletes the archive, original stays.
    let result = dispatcher
        .execute_structured(
            "zip_path",
            json!({"path": file.to_string_lossy()}).as_object().unwrap().clone(),
            "desk",
        )
        .await;
    assert!(result.ok, "{}", result.message);
    let archive = dir.join("report.zip");
    let bytes = std::fs::read(&archive).unwrap();
    assert!(bytes.starts_with(b"PK\x03\x04"));
    assert!(bytes.windows(10).any(|s| s == b"report.txt"));
    let result = dispatcher.execute_structured("undo_last", Map::new(), "phone").await;
    assert!(result.ok, "{}", result.message);
    assert!(!dir.join("report.zip").exists());
    assert!(file.exists());

    // A second zip must leave an existing archive, including the input itself, intact.
    std::fs::write(&archive, b"keep").unwrap();
    for input in [&file, &archive] {
        let result = dispatcher
            .execute_structured(
                "zip_path",
                json!({"path": input.to_string_lossy()}).as_object().unwrap().clone(),
                "desk",
            )
            .await;
        assert_eq!(result.error.as_deref(), Some("already_exists"));
        assert_eq!(std::fs::read(&archive).unwrap(), b"keep");
    }

    // A folder the user filled afterwards is never deleted by undo.
    let filled = dir.join("Filled");
    let result = dispatcher
        .execute_structured(
            "create_folder",
            json!({"name": filled.to_string_lossy()}).as_object().unwrap().clone(),
            "phone",
        )
        .await;
    assert!(result.ok);
    std::fs::write(filled.join("keep.txt"), "keep").unwrap();
    let result = dispatcher.execute_structured("undo_last", Map::new(), "phone").await;
    assert!(!result.ok);
    assert!(result.message.contains("not empty"), "{}", result.message);
    assert!(filled.join("keep.txt").exists());

    // A new file: undo takes it away, but not once the user wrote in it.
    for changed in [false, true] {
        let note = dir.join("note.txt");
        let result = dispatcher
            .execute_structured(
                "create_file",
                json!({"name": "note.txt", "parent": dir.to_string_lossy(), "text": "সালাম"}).as_object().unwrap().clone(),
                "phone",
            )
            .await;
        assert!(result.ok, "{}", result.message);
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "সালাম\n");
        if changed {
            std::thread::sleep(std::time::Duration::from_millis(30));
            std::fs::write(&note, "my own words").unwrap();
        }
        let result = dispatcher.execute_structured("undo_last", Map::new(), "phone").await;
        assert_eq!(result.ok, !changed, "{}", result.message);
        assert_eq!(note.exists(), changed);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn new_files_go_where_they_belong() {
    use agent_core::platform::shared::{create_file, create_folder};
    let dir = std::env::temp_dir().join(format!("saydesk-files-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Work")).unwrap();
    let make = |name: &str, parent: Option<&str>, text: &str| {
        let mut params = json!({"name": name, "text": text});
        if let Some(parent) = parent {
            params["parent"] = json!(parent);
        }
        create_file(params.as_object().unwrap())
    };
    let here = dir.to_string_lossy().to_string();
    let work = dir.join("Work").to_string_lossy().to_string();
    let fails = |result: agent_core::protocol::CmdResult| result.err().map(|e| e.code).unwrap_or_default();

    // No ending means text; a number is no ending.
    make("Notes", Some(&here), "one").unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("Notes.txt")).unwrap(), "one\n");
    make("Plan 1.5", Some(&work), "").unwrap();
    assert!(dir.join("Work/Plan 1.5.txt").exists());
    make("হিসাব.csv", Some(&work), "নাম,টাকা").unwrap();
    assert!(std::fs::read(dir.join("Work/হিসাব.csv")).unwrap().starts_with(&[0xEF, 0xBB, 0xBF]));
    make("letter.docx", Some(&here), "").unwrap();

    // Never over a file that is there; asking again for the same is fine.
    assert_eq!(fails(make("Notes", Some(&here), "two")), "already_exists");
    assert_eq!(std::fs::read_to_string(dir.join("Notes.txt")).unwrap(), "one\n");
    make("Notes", Some(&here), "one").unwrap();

    // Made empty first, filled by the next step.
    make("later.md", Some(&here), "").unwrap();
    make("later.md", Some(&here), "now").unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("later.md")).unwrap(), "now\n");

    // Nothing that runs, no way out of the folder, no odd names.
    for name in ["run.bat", "a.exe", "x.PS1", "y.js", "z.vbs", "go.lnk", "k.reg", "s.py", "table.xlsx"] {
        assert_eq!(fails(make(name, Some(&here), "")), "bad_type", "{name}");
    }
    assert_eq!(fails(make("letter2.docx", Some(&here), "words")), "bad_type");
    for name in ["..\\up.txt", "../up.txt", "a:b.txt", "what?.txt", "CON.txt", "nul.txt", "run.bat::$DATA.txt"] {
        assert_eq!(fails(make(name, Some(&here), "")), "bad_name", "{name}");
    }
    assert_eq!(fails(make("a.txt", Some(&dir.join("Nowhere").to_string_lossy()), "")), "folder_not_found");
    assert_eq!(fails(make("a.txt", Some("no such folder 7f3a91"), "")), "folder_not_found");

    let folder = |name: &str, parent: &str| {
        create_folder(json!({"name": name, "parent": parent}).as_object().unwrap())
    };
    folder("Bills", &work).unwrap();
    assert!(dir.join("Work/Bills").is_dir());
    assert_eq!(fails(folder("Bills", "no such folder 7f3a91")), "folder_not_found");
    assert_eq!(fails(folder("../Bills", &work)), "bad_name");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn undo_with_nothing_recorded_falls_back_to_ctrl_z() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("undo"), "phone").await;
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("Ctrl+Z"), "{}", result.message);
    let calls = platform.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "key_press");
    assert_eq!(calls[0].1["keys"], "ctrl+z");
}

// ---------- screen record / follow-up / demo ----------

#[test]
fn record_followup_demo_parser() {
    let (cmd, params) = parsed("record 5");
    assert_eq!(cmd, "screen_record");
    assert_eq!(params["seconds"], 5);
    assert_eq!(params["action"], "start");

    let (cmd, params) = parsed("৫ সেকেন্ড record করো");
    assert_eq!(cmd, "screen_record");
    assert_eq!(params["seconds"], 5);

    let (_, params) = parsed("screen record 10 seconds");
    assert_eq!(params["seconds"], 10);

    // Over the cap: parser clamps, dispatcher caps again.
    let (_, params) = parsed("record 600");
    assert_eq!(params["seconds"], 60);

    let (cmd, params) = parsed("stop recording");
    assert_eq!(cmd, "screen_record");
    assert_eq!(params["action"], "stop");
    assert_eq!(parsed("record বন্ধ করো").1["action"], "stop");

    for text in ["আরেকটু", "আবার", "a little more", "again"] {
        let (cmd, params) = parsed(text);
        assert_eq!(cmd, "repeat_last", "{text}");
        assert_eq!(params["direction"], "more", "{text}");
    }
    for text in ["less", "একটু কম"] {
        let (cmd, params) = parsed(text);
        assert_eq!(cmd, "repeat_last", "{text}");
        assert_eq!(params["direction"], "less", "{text}");
    }
    // Follow-up words inside a fuller command are not follow-ups.
    assert_eq!(parsed("আরো নিচে scroll করো").0, "mouse_scroll");
    assert_eq!(parsed("আবার load করো").0, "refresh_page");

    assert_eq!(parsed("demo").0, "demo");
    assert_eq!(parsed("try demo").0, "demo");
    assert_eq!(parsed("demo দেখাও").0, "demo");
}

#[tokio::test]
async fn follow_up_repeats_and_reverses_last_action() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), None);

    // Nothing to repeat yet: honest error, nothing runs.
    let result = dispatcher.execute(CommandRequest::new_text("আরেকটু"), "phone").await;
    assert!(!result.ok);
    assert_eq!(result.error.as_deref(), Some("nothing_to_repeat"));
    assert!(platform.calls.lock().unwrap().is_empty());

    // Scroll down, then "a little more" scrolls down again with
    // the same amount; "less" scrolls back up.
    let result = dispatcher
        .execute(CommandRequest::new_text("নিচে scroll করো"), "phone")
        .await;
    assert!(result.ok, "{}", result.message);
    let result = dispatcher.execute(CommandRequest::new_text("আরেকটু"), "phone").await;
    assert!(result.ok, "{}", result.message);
    let result = dispatcher.execute(CommandRequest::new_text("less"), "phone").await;
    assert!(result.ok, "{}", result.message);
    {
        let calls = platform.calls.lock().unwrap();
        let amounts: Vec<i64> = calls
            .iter()
            .map(|(cmd, params)| {
                assert_eq!(cmd, "mouse_scroll");
                params["amount"].as_i64().unwrap()
            })
            .collect();
        assert_eq!(amounts, [-5, -5, 5]);
    }

    // Volume up, more = up again, less = down.
    for text in ["শব্দ বাড়াও", "a little more", "একটু কম"] {
        let result = dispatcher.execute(CommandRequest::new_text(text), "phone").await;
        assert!(result.ok, "{text}: {}", result.message);
    }
    // Zoom in, more = zoom in, less = zoom out (key combos).
    for text in ["zoom in", "আবার", "less"] {
        let result = dispatcher.execute(CommandRequest::new_text(text), "phone").await;
        assert!(result.ok, "{text}: {}", result.message);
    }
    let calls = platform.calls.lock().unwrap();
    let tail: Vec<(&str, String)> = calls[3..]
        .iter()
        .map(|(cmd, params)| {
            (
                cmd.as_str(),
                params
                    .get("action")
                    .or_else(|| params.get("keys"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect();
    assert_eq!(
        tail,
        [
            ("volume", "up".to_string()),
            ("volume", "up".to_string()),
            ("volume", "down".to_string()),
            ("key_press", "ctrl+equals".to_string()),
            ("key_press", "ctrl+equals".to_string()),
            ("key_press", "ctrl+minus".to_string()),
        ]
    );
}

#[tokio::test]
async fn demo_shows_sample_plan_and_runs_nothing() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), None);
    let result = dispatcher.execute(CommandRequest::new_text("try demo"), "phone").await;
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("no AI, nothing changes"), "{}", result.message);
    assert!(result.message.contains("(not done)"), "{}", result.message);
    assert_eq!(result.data.unwrap()["demo"], true);
    assert!(platform.calls.lock().unwrap().is_empty(), "demo must not touch the PC");
}

#[tokio::test]
async fn screen_record_is_honest_off_windows_and_stop_is_safe() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform, None);
    // Stop with nothing running: a calm answer, not an error.
    let result = dispatcher
        .execute(CommandRequest::new_text("stop recording"), "phone")
        .await;
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("No recording"), "{}", result.message);
    // Start off Windows: honest windows_only, never a fake file.
    // (On the Windows PC this starts ffmpeg or names it missing.)
    #[cfg(not(windows))]
    {
        let result = dispatcher
            .execute(CommandRequest::new_text("record 5"), "phone")
            .await;
        assert!(!result.ok);
        assert_eq!(result.error.as_deref(), Some("windows_only"));
        assert!(result.message.contains("ffmpeg"), "{}", result.message);
    }
}

// ---------- one sentence, several steps / a missing word / who is asked ----------

fn names(platform: &FakePlatform) -> Vec<String> {
    platform.calls.lock().unwrap().iter().map(|(c, _)| c.clone()).collect()
}

#[tokio::test]
async fn one_sentence_runs_every_step_in_order() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), None);
    let result = dispatcher
        .execute(CommandRequest::new_text("notepad khule hello likho tarpor save koro"), "phone")
        .await;
    assert!(result.ok, "{}", result.message);
    assert_eq!(names(&platform), ["open_app", "type_text", "key_press"]);
    assert_eq!(platform.calls.lock().unwrap()[1].1["text"], "hello");
}

#[tokio::test]
async fn a_missing_word_is_asked_once_and_the_answer_is_used() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), None);
    let say = |text: &'static str, from: &'static str| {
        let d = dispatcher.clone();
        async move { d.execute(CommandRequest::new_text(text), from).await }
    };
    let asked = say("bondho koro", "phone").await;
    assert_eq!(asked.error.as_deref(), Some("need_answer"));
    assert_eq!(asked.message, "Which app should I close?");
    assert!(names(&platform).is_empty());
    assert!(say("notepad", "phone").await.ok);
    assert_eq!(names(&platform), ["close_app"]);
    assert_eq!(platform.calls.lock().unwrap()[0].1["name"], "notepad");

    // A new command instead of an answer is just that command.
    say("write", "phone").await;
    say("stop", "phone").await;
    say("close", "phone").await;
    assert!(say("volume 50 koro", "phone").await.ok);
    assert_eq!(names(&platform), ["close_app", "volume"]);

    // Somebody else's words are not the answer.
    say("likho", "phone").await;
    assert!(say("mute", "desk-type").await.ok);
    assert_eq!(names(&platform).last().unwrap(), "volume");
}

struct DeskYes(Mutex<Vec<String>>);
impl agent_core::brain::PhoneChannel for DeskYes {
    fn progress(&self, _message: &str) {}
    fn confirm<'a>(&'a self, message: &'a str, _t: Duration) -> BoxFuture<'a, AskResult> {
        self.0.lock().unwrap().push(message.to_string());
        Box::pin(async { AskResult::Approved })
    }
    fn ask_question<'a>(&'a self, _q: &'a str, _t: Duration) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

#[tokio::test]
async fn a_command_typed_at_the_pc_asks_at_the_pc() {
    let platform = Arc::new(FakePlatform::default());
    let dispatcher = test_dispatcher(platform.clone(), Some(ConfirmHub::new()));
    let desk = Arc::new(DeskYes(Mutex::new(Vec::new())));
    dispatcher.set_desk_asker(Some(desk.clone()));
    assert!(dispatcher.execute(CommandRequest::new_text("lock koro"), "desk-type").await.ok);
    assert_eq!(desk.0.lock().unwrap().len(), 1);

    // From the phone the desk is never asked; with no phone to ask,
    // the reason is said plainly instead of "You said no".
    let result = dispatcher.execute(CommandRequest::new_text("lock koro"), "phone").await;
    assert_eq!(result.error.as_deref(), Some("permission_denied"));
    assert!(result.message.contains("no phone is connected"), "{}", result.message);
    assert_eq!(desk.0.lock().unwrap().len(), 1);
}

// ---------- pressing without the user's mouse ----------

/// A PC whose buttons can be pressed without the mouse, if asked.
#[derive(Default)]
struct QuietPc {
    calls: Mutex<Vec<String>>,
}

impl Platform for QuietPc {
    fn execute<'a>(
        &'a self,
        command: &'a str,
        params: &'a Map<String, Value>,
        _cancel: CancelToken,
    ) -> BoxFuture<'a, CmdResult> {
        self.calls.lock().unwrap().push(format!("{command} {},{}", params["x"], params["y"]));
        Box::pin(async { Ok(HandlerOutput::msg("done")) })
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn capture<'a>(
        &'a self,
        _monitor: &'a str,
        _format: &'a str,
        _quality: u8,
        _max_width: u32,
        _privacy: &agent_core::masking::CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async { Err(CmdError::new("no_capture", "fake")) })
    }
    fn press_item<'a>(
        &'a self,
        item: &'a agent_core::elements::ScreenItem,
        quiet: bool,
    ) -> BoxFuture<'a, Result<agent_core::elements::Pressed, String>> {
        use agent_core::elements::{Found, Pressed};
        let (x, y) = item.center();
        let found = Found { name: item.name.clone(), x, y, button: true };
        self.calls.lock().unwrap().push(format!("press quiet={quiet}"));
        Box::pin(async move {
            Ok(if quiet { Pressed::Done(found) } else { Pressed::NeedsMouse(found) })
        })
    }
}

#[tokio::test]
async fn a_listed_button_is_pressed_without_the_mouse_and_the_second_time_with_it() {
    let platform = Arc::new(QuietPc::default());
    let dispatcher = test_dispatcher(platform.clone(), None);
    let item = json!({"name": "Submit", "kind": "button", "rect": [50, 300, 200, 30], "window": 7});
    let press = |more: Value| {
        let mut params = more.as_object().unwrap().clone();
        params.insert("item".into(), item.clone());
        let dispatcher = dispatcher.clone();
        async move { dispatcher.execute_structured("mouse_click", params, "brain-confirmed").await }
    };
    let done = |platform: &QuietPc| std::mem::take(&mut *platform.calls.lock().unwrap());

    let result = press(json!({})).await;
    assert!(result.ok, "{}", result.message);
    assert_eq!(done(&platform), ["press quiet=true"], "the mouse was not touched");

    // Asked for again: perhaps the quiet press was not felt.
    press(json!({})).await;
    assert_eq!(done(&platform), ["press quiet=false", "mouse_click 150,315"]);

    // Windows knows no quiet right click or double click.
    press(json!({"button": "right"})).await;
    assert_eq!(done(&platform), ["press quiet=false", "mouse_click 150,315"]);
    press(json!({"double": true})).await;
    assert_eq!(done(&platform), ["press quiet=false", "mouse_click 150,315"]);
}
