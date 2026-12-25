//! Whole jobs on the real PC with a real AI. The pages live in a
//! browser window of the test's own; a small local server is the judge
//! and records every click and every submit. Run by hand, one at a
//! time: they use the mouse.

use super::planner;
use agent_core::brain::*;
use agent_core::dispatcher::AskResult;
use agent_core::platform::{BoxFuture, CancelToken, Capture};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BASE: &str = "http://127.0.0.1:8791";

/// Web pages go to the test's own browser, everything else to the PC.
struct Hands<'a> {
    pc: DispatcherExecutor<'a>,
    browser: String,
    profile: std::path::PathBuf,
}

impl ActionExecutor for Hands<'_> {
    fn execute<'a>(
        &'a self,
        action: &'a BrainAction,
        screen: Option<&'a Capture>,
    ) -> BoxFuture<'a, Result<String, String>> {
        self.pc.execute(action, screen)
    }
    fn execute_with_context<'a>(
        &'a self,
        action: &'a BrainAction,
        screen: Option<&'a Capture>,
        context: &'a StepContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        if let BrainAction::OpenUrl { url } = action {
            open(&self.browser, &self.profile, url);
            return Box::pin(async move { Ok(format!("Opened {url}.")) });
        }
        Box::pin(async move {
            let began = Instant::now();
            let done = self.pc.execute_with_context(action, screen, context).await;
            println!("        hands {} ms -> {done:?}", began.elapsed().as_millis());
            done
        })
    }
    fn annotate(&self, _: &BrainAction, _: &StepContext) -> Option<Annotation> {
        None
    }
    fn handles_own_confirmation(&self, _: &BrainAction) -> bool {
        false
    }
}

/// The same, with a watch in hand.
struct Timed(Arc<dyn StepPlanner>);
impl agent_core::ProviderPlanner for Timed {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn plan<'a>(&'a self, text: &'a str) -> BoxFuture<'a, agent_core::PlanOutcome> {
        self.0.plan(text)
    }
    fn locate<'a>(
        &'a self,
        target: &'a str,
        capture: &'a Capture,
    ) -> BoxFuture<
        'a,
        Result<Option<agent_core::dispatcher::Located>, agent_core::dispatcher::ProviderError>,
    > {
        self.0.locate(target, capture)
    }
}
impl StepPlanner for Timed {
    fn identity(&self) -> BrainIdentity {
        self.0.identity()
    }
    fn sees_screen(&self) -> bool {
        self.0.sees_screen()
    }
    fn plan_step<'a>(
        &'a self,
        request: &'a StepRequest,
    ) -> BoxFuture<'a, Result<StepDecision, agent_core::dispatcher::ProviderError>> {
        Box::pin(async move {
            let began = Instant::now();
            let answer = self.0.plan_step(request).await;
            let list = request.user_prompt(true);
            println!(
                "        brain {} ms, {} things, {} letters -> {}",
                began.elapsed().as_millis(),
                request.items.len(),
                list.len(),
                match &answer {
                    Ok(a) => serde_json::to_string(a).unwrap_or_default(),
                    Err(e) => format!("{e:?}"),
                }
            );
            if std::env::var("SAYDESK_LIST").is_ok() {
                println!("{list}");
            }
            answer
        })
    }
}
struct TimedScreen<'a>(DispatcherScreen<'a>);
impl ScreenSource for TimedScreen<'_> {
    fn capture<'a>(&'a self) -> BoxFuture<'a, Result<Capture, agent_core::protocol::CmdError>> {
        self.0.capture()
    }
    fn capture_monitor<'a>(
        &'a self,
        monitor: &'a str,
    ) -> BoxFuture<'a, Result<Capture, agent_core::protocol::CmdError>> {
        Box::pin(async move {
            let began = Instant::now();
            let shot = self.0.capture_monitor(monitor).await;
            println!(
                "        picture {} ms, {} KB",
                began.elapsed().as_millis(),
                shot.as_ref().map_or(0, |s| s.bytes.len() / 1024)
            );
            shot
        })
    }
    fn foreground_title<'a>(&'a self) -> BoxFuture<'a, Option<String>> {
        self.0.foreground_title()
    }
    fn front_window<'a>(&'a self) -> BoxFuture<'a, Option<(i64, String)>> {
        self.0.front_window()
    }
    fn items<'a>(
        &'a self,
    ) -> BoxFuture<'a, (Vec<agent_core::elements::ScreenItem>, Vec<String>)> {
        Box::pin(async move {
            let began = Instant::now();
            let found = self.0.items().await;
            println!("        list {} ms", began.elapsed().as_millis());
            found
        })
    }
    fn screen_rect(&self, monitor: &str) -> (i64, i64, i64, i64) {
        self.0.screen_rect(monitor)
    }
}

fn open(browser: &str, profile: &std::path::Path, url: &str) -> std::process::Child {
    std::process::Command::new(browser)
        .arg(format!("--user-data-dir={}", profile.display()))
        .args(["--guest", "--no-first-run", "--no-default-browser-check", "--start-maximized", url])
        .spawn()
        .unwrap()
}

/// Says yes, and writes down what was asked and told.
struct Listener(Mutex<Vec<String>>, Instant);
impl PhoneChannel for Listener {
    fn progress(&self, message: &str) {
        println!("  {:5.1}s {message}", self.1.elapsed().as_secs_f32());
    }
    fn confirm<'a>(&'a self, message: &'a str, _: Duration) -> BoxFuture<'a, AskResult> {
        println!("  ASKED: {message}");
        self.0.lock().unwrap().push(message.into());
        Box::pin(async { AskResult::Approved })
    }
    fn ask_question<'a>(&'a self, question: &'a str, _: Duration) -> BoxFuture<'a, Option<String>> {
        println!("  QUESTION: {question}");
        self.0.lock().unwrap().push(question.into());
        Box::pin(async { None })
    }
}

fn get(path: &str) -> serde_json::Value {
    ureq::get(&format!("{BASE}/{path}")).call().unwrap().into_json().unwrap_or_default()
}

/// SAYDESK_GOAL: what to do. SAYDESK_BRAIN: chatgpt or claude.
/// SAYDESK_WANT: texts that must be in what the judge recorded, split
/// by "|"; a leading "!" means it must not be there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the mouse and a real AI"]
async fn real_task() {
    let goal = std::env::var("SAYDESK_GOAL").unwrap();
    let browser = std::env::var("SAYDESK_BROWSER").unwrap();
    let want = std::env::var("SAYDESK_WANT").unwrap_or_default();
    let store = super::default_store();
    let brain: Arc<dyn StepPlanner> = match std::env::var("SAYDESK_BRAIN").as_deref() {
        Ok("claude") => Arc::new(planner::ClaudeCodePlanner),
        _ => Arc::new(planner::ChatGptPlanner { secrets: store }),
    };
    let _ = ureq::get(&format!("{BASE}/reset")).call().unwrap();
    let dir = std::env::temp_dir().join(format!("saydesk-task-{}", std::process::id()));
    let profile = dir.join("browser");
    let mut child = open(&browser, &profile, &format!("{BASE}/start"));
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(100));
        if agent_core::win_apps::current_window().is_some_and(|w| w.title.contains("SayDesk test")) {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(900));
    let pc = agent_core::dispatcher::Dispatcher::new(
        agent_core::platform::default_platform(),
        Arc::new(agent_core::routines::RoutineStore::new(dir.join("history.json"))),
        Arc::new(agent_core::action_log::ActionLog::new(dir.join("logs"))),
        None,
        Arc::new(agent_core::masking::MaskToggle::new(dir.join("config.json"))),
    );
    let router = BrainRouter::new(vec![Arc::new(Timed(brain))]);
    let config = BrainConfig { max_steps: 30, save_recipes: false, ..Default::default() };
    let phone = Listener(Mutex::default(), Instant::now());
    let hands = Hands { pc: DispatcherExecutor(&pc), browser, profile };
    println!("GOAL: {goal}");
    let outcome = tokio::time::timeout(
        Duration::from_secs(170),
        run_brain_loop(
            &goal,
            &BrainDeps {
                source: GoalSource::DeskType,
                router: &router,
                screen: &TimedScreen(DispatcherScreen(&pc)),
                executor: &hands,
                phone: &phone,
                recipes: None,
                config: &config,
                cancel: &CancelToken::new(),
            },
        ),
    )
    .await;
    let took = phone.1.elapsed().as_secs_f32();
    std::thread::sleep(Duration::from_millis(400));
    let seen = get("state");
    for entry in seen.as_array().into_iter().flatten() {
        println!("  JUDGE: {} {} {}", entry["page"], entry["k"], entry["d"]);
    }
    for w in agent_core::win_apps::app_windows() {
        if w.program.to_lowercase().contains("msedge") && w.title.contains("Guest") {
            let _ = agent_core::win_apps::close(&[w]);
        }
    }
    let _ = child.kill();
    std::thread::sleep(Duration::from_millis(600));
    let _ = std::fs::remove_dir_all(&dir);
    let all = seen.to_string();
    let missed: Vec<&str> = want
        .split('|')
        .filter(|w| !w.is_empty())
        .filter(|w| match w.strip_prefix('!') {
            Some(not) => all.contains(not),
            None => !all.contains(*w),
        })
        .collect();
    match outcome {
        Ok(o) => {
            println!("END {took:.1}s steps={} {:?}: {}", o.steps_taken, o.status, o.message);
            assert!(missed.is_empty(), "not as asked: {missed:?}");
            assert!(o.status.is_success(), "{}", o.message);
        }
        Err(_) => panic!("not finished in time; missing {missed:?}"),
    }
}
