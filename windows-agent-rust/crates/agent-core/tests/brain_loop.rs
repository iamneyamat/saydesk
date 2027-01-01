//! Agent-loop brain tests: mock provider + mock screen + mock phone.
//! Covers multi-step success, stuck, stop, clarification, destructive
//! confirmation, recipe save/replay/disable, provider routing order
//! and fallback, masked-screen privacy, and the step limit.

use agent_core::brain::*;
use agent_core::dispatcher::{AskResult, PlanOutcome, ProviderError, ProviderPlanner};
use agent_core::elements::{ElementKind, ScreenItem};
use agent_core::platform::{BoxFuture, CancelToken, Capture, InputSnapshot};
use agent_core::protocol::CmdError;
use serde_json::Map;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---- mocks -----------------------------------------------------------

struct MockScreen {
    mode: Mutex<ScreenMode>,
    captures: Mutex<usize>,
    monitors: Mutex<Vec<String>>,
    title: Mutex<Option<String>>,
    clipboard: Mutex<Option<String>>,
    front: Mutex<Option<(i64, String)>>,
    items: Mutex<Vec<ScreenItem>>,
    /// What the quick looks see, one after the other; the last stays.
    shades: Mutex<Option<VecDeque<u8>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum ScreenMode {
    /// Every capture differs (the PC is responding).
    Changing,
    /// Same image forever (stuck screen).
    Same,
    /// Sensitive screen, masked.
    Masked,
}

impl MockScreen {
    fn new(mode: ScreenMode) -> Self {
        Self {
            mode: Mutex::new(mode),
            captures: Mutex::new(0),
            monitors: Mutex::new(Vec::new()),
            title: Mutex::new(None),
            clipboard: Mutex::new(None),
            front: Mutex::new(None),
            items: Mutex::new(Vec::new()),
            shades: Mutex::new(None),
        }
    }
}

impl ScreenSource for MockScreen {
    fn glance<'a>(&'a self, _monitor: &'a str) -> BoxFuture<'a, Option<ScreenPrint>> {
        Box::pin(async move {
            let mut shades = self.shades.lock().unwrap();
            let left = shades.as_mut()?;
            let shade = if left.len() > 1 { left.pop_front() } else { left.front().copied() };
            Some(ScreenPrint::from_gray(image::GrayImage::from_pixel(96, 54, image::Luma([shade?]))))
        })
    }
    fn front_window<'a>(&'a self) -> BoxFuture<'a, Option<(i64, String)>> {
        Box::pin(async move { self.front.lock().unwrap().clone() })
    }
    fn items<'a>(&'a self) -> BoxFuture<'a, (Vec<ScreenItem>, Vec<String>)> {
        Box::pin(async move { (self.items.lock().unwrap().clone(), vec!["secret words".into()]) })
    }
    fn foreground_title<'a>(&'a self) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move { self.title.lock().unwrap().clone() })
    }
    fn clipboard_text<'a>(&'a self) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move { self.clipboard.lock().unwrap().clone() })
    }
    fn capture_monitor<'a>(
        &'a self,
        monitor: &'a str,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        self.monitors.lock().unwrap().push(monitor.to_string());
        self.capture()
    }
    fn capture<'a>(&'a self) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async move {
            let mut count = self.captures.lock().unwrap();
            *count += 1;
            let mode = *self.mode.lock().unwrap();
            let byte = match mode {
                ScreenMode::Changing => (*count % 251) as u8,
                ScreenMode::Same | ScreenMode::Masked => 7,
            };
            Ok(Capture {
                bytes: vec![byte; 64],
                format: "jpeg".into(),
                width: 1920,
                height: 1080,
                masked: mode == ScreenMode::Masked,
                mask_reason: None,
            })
        })
    }
}

struct MockExecutor {
    actions: Mutex<Vec<BrainAction>>,
    failures_left: Mutex<usize>,
    cancel_on_execute: Option<CancelToken>,
    redirect_on_execute: Option<(BrainControl, String)>,
    contexts: Mutex<Vec<(MouseSpeed, String)>>,
    /// Scripts that ran, and what the next ones answer.
    scripts: Mutex<Vec<String>>,
    answers: Mutex<VecDeque<Result<String, String>>>,
}

impl MockExecutor {
    fn new() -> Self {
        Self {
            actions: Mutex::new(Vec::new()),
            failures_left: Mutex::new(0),
            cancel_on_execute: None,
            redirect_on_execute: None,
            contexts: Mutex::new(Vec::new()),
            scripts: Mutex::new(Vec::new()),
            answers: Mutex::new(VecDeque::new()),
        }
    }
    fn failing(times: usize) -> Self {
        let mut e = Self::new();
        e.failures_left = Mutex::new(times);
        e
    }
    fn action_labels(&self) -> Vec<String> {
        self.actions.lock().unwrap().iter().map(|a| a.progress_label()).collect()
    }
}

impl ActionExecutor for MockExecutor {
    fn execute<'a>(
        &'a self,
        action: &'a BrainAction,
        _screen: Option<&'a Capture>,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.actions.lock().unwrap().push(action.clone());
            if let Some(token) = &self.cancel_on_execute {
                token.cancel();
            }
            if let Some((control, goal)) = &self.redirect_on_execute {
                control.redirect(goal.clone());
            }
            let mut failures = self.failures_left.lock().unwrap();
            if *failures > 0 {
                *failures -= 1;
                return Err("mock failure".to_string());
            }
            Ok(format!("{} done.", action.progress_label()))
        })
    }
    fn execute_with_context<'a>(
        &'a self,
        action: &'a BrainAction,
        screen: Option<&'a Capture>,
        context: &'a StepContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        self.contexts.lock().unwrap().push((
            context.settings.mouse_speed,
            context.settings.monitor.capture_param(),
        ));
        self.execute(action, screen)
    }
    fn run_script<'a>(
        &'a self,
        script: &'a str,
        _seconds: u64,
        _cancel: &'a CancelToken,
        tell: &'a (dyn Fn(&str) + Send + Sync),
    ) -> BoxFuture<'a, Result<String, String>> {
        self.scripts.lock().unwrap().push(script.to_string());
        tell("Still working: 0:41 of the video is ready");
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or_else(|| Ok("Exit code 0, 1 s.".into()));
        Box::pin(async move { answer })
    }
    fn app_tool<'a>(
        &'a self,
        app: &'a str,
        tool: &'a str,
        args: &'a serde_json::Map<String, serde_json::Value>,
        _cancel: &'a CancelToken,
    ) -> BoxFuture<'a, Result<(String, Option<(Capture, String)>), String>> {
        self.scripts.lock().unwrap().push(format!("{app} {tool} {}", serde_json::Value::Object(args.clone())));
        let picture = (tool == "render").then(|| (self.look_at("frame", None).unwrap(), "C:\\w\\frame.png".to_string()));
        Box::pin(async move { Ok(("layer 4".to_string(), picture)) })
    }
    fn find_media<'a>(&'a self, what: &'a str, kind: &'a str) -> BoxFuture<'a, Result<(String, Option<Capture>), String>> {
        Box::pin(async move { Ok((format!("saved assets/{what}-1.svg ({kind})"), None)) })
    }
    fn look_at(&self, path: &str, beside: Option<&str>) -> Result<Capture, String> {
        self.scripts.lock().unwrap().push(match beside {
            Some(model) => format!("look {path} beside {model}"),
            None => format!("look {path}"),
        });
        Ok(Capture { bytes: vec![9; 64], format: "jpeg".into(), width: 1280, height: 720, masked: false, mask_reason: None })
    }
}

struct MockPhone {
    progress: Mutex<Vec<String>>,
    progress_steps: Mutex<Vec<(String, usize, usize, Option<u64>)>>,
    confirms: Mutex<VecDeque<AskResult>>,
    confirm_messages: Mutex<Vec<String>>,
    answers: Mutex<VecDeque<Option<String>>>,
    questions: Mutex<Vec<String>>,
}

impl MockPhone {
    fn new() -> Self {
        Self {
            progress: Mutex::new(Vec::new()),
            progress_steps: Mutex::new(Vec::new()),
            confirms: Mutex::new(VecDeque::new()),
            confirm_messages: Mutex::new(Vec::new()),
            answers: Mutex::new(VecDeque::new()),
            questions: Mutex::new(Vec::new()),
        }
    }
    fn with_confirms(answers: Vec<AskResult>) -> Self {
        let phone = Self::new();
        *phone.confirms.lock().unwrap() = answers.into();
        phone
    }
    fn with_answers(answers: Vec<Option<String>>) -> Self {
        let phone = Self::new();
        *phone.answers.lock().unwrap() = answers.into();
        phone
    }
    fn saw(&self, needle: &str) -> bool {
        self.progress.lock().unwrap().iter().any(|m| m.contains(needle))
    }
}

impl PhoneChannel for MockPhone {
    fn progress(&self, message: &str) {
        self.progress.lock().unwrap().push(message.to_string());
    }
    fn progress_step(
        &self,
        message: &str,
        step: usize,
        max_steps: usize,
        duration_ms: Option<u64>,
    ) {
        self.progress.lock().unwrap().push(message.to_string());
        self.progress_steps
            .lock()
            .unwrap()
            .push((message.to_string(), step, max_steps, duration_ms));
    }
    fn confirm<'a>(
        &'a self,
        message: &'a str,
        _timeout: Duration,
    ) -> BoxFuture<'a, AskResult> {
        Box::pin(async move {
            self.confirm_messages.lock().unwrap().push(message.to_string());
            // Default deny: a test that forgets to queue an approval
            // must never silently approve a destructive step.
            self.confirms.lock().unwrap().pop_front().unwrap_or(AskResult::Denied)
        })
    }
    fn ask_question<'a>(
        &'a self,
        question: &'a str,
        _timeout: Duration,
    ) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            self.questions.lock().unwrap().push(question.to_string());
            self.answers.lock().unwrap().pop_front().unwrap_or(None)
        })
    }
}

fn fast_config() -> BrainConfig {
    // Not the real mouse: moving it during the tests would pause the work.
    let control = BrainControl::default();
    control.set_probe(FakeProbe::idle_at(0, 0));
    BrainConfig {
        control,
        step_delay: Duration::ZERO,
        retry_delay: Duration::from_millis(1),
        question_timeout: Duration::from_secs(5),
        confirm_timeout: Duration::from_secs(5),
        ..BrainConfig::default()
    }
}

fn decision(action: BrainAction) -> Result<StepDecision, ProviderError> {
    Ok(StepDecision::new(action))
}

fn click(target: &str) -> BrainAction {
    BrainAction::Click {
        target: target.into(),
        x: 500.0,
        y: 500.0,
        button: "left".into(),
        double: false,
        risky: false,
    }
}

struct Harness {
    router: BrainRouter,
    screen: MockScreen,
    executor: MockExecutor,
    phone: MockPhone,
    recipes: InMemoryRecipeStore,
    config: BrainConfig,
    cancel: CancelToken,
}

impl Harness {
    fn new(planner: Arc<ScriptedPlanner>) -> Self {
        Self {
            router: BrainRouter::new(vec![planner]),
            screen: MockScreen::new(ScreenMode::Changing),
            executor: MockExecutor::new(),
            phone: MockPhone::new(),
            recipes: InMemoryRecipeStore::default(),
            config: fast_config(),
            cancel: CancelToken::new(),
        }
    }
    async fn run(&self, goal: &str) -> BrainOutcome {
        run_brain_loop(
            goal,
            &BrainDeps {
                source: GoalSource::Phone,
                router: &self.router,
                screen: &self.screen,
                executor: &self.executor,
                phone: &self.phone,
                recipes: Some(&self.recipes),
                config: &self.config,
                cancel: &self.cancel,
            },
        )
        .await
    }
}

fn chatgpt(decisions: Vec<Result<StepDecision, ProviderError>>) -> Arc<ScriptedPlanner> {
    Arc::new(ScriptedPlanner::new("ChatGPT", BrainIdentity::chatgpt(), decisions))
}

// ---- tests -----------------------------------------------------------

#[tokio::test]
async fn a_quick_look_tells_when_a_step_is_through() {
    let first = StepDecision {
        then: vec![
            BrainAction::KeyPress { keys: "ctrl+l".into() },
            BrainAction::TypeText { text: "weather".into() },
        ],
        ..StepDecision::new(BrainAction::OpenApp { name: "Chrome".into() })
    };
    let planner = chatgpt(vec![Ok(first), decision(BrainAction::Done { message: "Typed.".into() })]);
    let mut harness = Harness::new(planner.clone());
    harness.config.step_delay = Duration::from_millis(600);
    // Before the app opens, while it opens, and then nothing more.
    *harness.screen.shades.lock().unwrap() = Some([10, 10, 10, 90, 170, 250].into());
    let began = std::time::Instant::now();
    let outcome = harness.run("open chrome and type weather in the address bar").await;
    let took = began.elapsed();

    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(outcome.history[0].screen_changed, Some(true));
    assert_eq!(outcome.history[1].screen_changed, Some(false));
    assert_eq!(outcome.steps_taken, 3);
    assert_eq!(planner.call_count(), 2);
    // One whole picture for each question to the AI, none in between.
    assert_eq!(*harness.screen.captures.lock().unwrap(), 2);
    assert!(took < Duration::from_millis(3_000), "{took:?}");
}

#[test]
fn small_flickers_are_not_a_change() {
    let small = |shade| ScreenPrint::from_gray(image::GrayImage::from_pixel(960, 540, image::Luma([shade])));
    assert!(small(10).changed_since(&small(200)));
    assert!(!small(10).changed_since(&small(12)), "a little noise is no change");
    let mut caret = image::GrayImage::from_pixel(960, 540, image::Luma([255]));
    for y in 100..112 {
        caret.put_pixel(300, y, image::Luma([0]));
    }
    assert!(!ScreenPrint::from_gray(caret).changed_since(&small(255)), "a blinking caret is no change");
}

#[tokio::test]
async fn multi_step_success_with_progress_and_recipe_save() {
    let way = || vec![
        decision(BrainAction::OpenApp { name: "Chrome".into() }),
        decision(BrainAction::OpenUrl { url: "https://www.youtube.com".into() }),
        decision(click("the search box")),
        decision(BrainAction::TypeText { text: "lofi song".into() }),
        decision(BrainAction::Done {
            message: "YouTube is open and the song search is typed.".into(),
        }),
    ];
    let planner = chatgpt([way(), way()].concat());
    let harness = Harness::new(planner.clone());
    // Messy roundabout Banglish goal, as spoken.
    let outcome = harness
        .run("আরে chrome ta khule youtube e giye ekta lofi gaan chalao to")
        .await;

    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(outcome.steps_taken, 4);
    assert_eq!(outcome.brain_label.as_deref(), Some("ChatGPT"));
    assert_eq!(planner.call_count(), 5, "one brain call per step incl. verify/done");
    assert!(harness.phone.saw("AI: ChatGPT"));
    assert!(!harness.phone.saw("Looking at the screen"), "only what matters is told");
    assert!(harness.phone.saw("Opening Chrome"));
    assert!(harness.phone.saw("Done: YouTube is open"));
    // Once can be luck; the same way a second time becomes a recipe.
    assert!(!outcome.recipe_saved);
    let outcome = harness
        .run("আরে chrome ta khule youtube e giye ekta lofi gaan chalao to")
        .await;
    assert!(outcome.recipe_saved);
    assert_eq!(harness.recipes.list().len(), 1);
    assert_eq!(harness.recipes.list()[0].steps.len(), 4);
}

#[tokio::test]
async fn a_saved_order_is_not_saved_twice() {
    let save = ScreenItem { name: "Save order".into(), kind: ElementKind::Button, rect: (10, 10, 90, 30), ..Default::default() };
    let press = || decision(BrainAction::ClickItem { id: 1, button: "left".into(), double: false, risky: false, item: None });
    let done = || decision(BrainAction::Done { message: "Saved.".into() });
    let harness = Harness::new(chatgpt(vec![press(), press(), done()]));
    *harness.screen.items.lock().unwrap() = vec![save.clone()];
    let outcome = harness.run("save the order").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 1, "one order, not two");
    // Asked for once more after that, it is meant.
    let harness = Harness::new(chatgpt(vec![press(), press(), press(), done()]));
    *harness.screen.items.lock().unwrap() = vec![save];
    harness.run("save the order").await;
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_placeholder_is_never_written() {
    let box_ = ScreenItem { name: "Phone".into(), kind: ElementKind::Field, rect: (10, 10, 90, 30), ..Default::default() };
    let fill = |text: &str| decision(BrainAction::Fill { id: 1, text: text.into(), enter: false, append: None, item: None });
    let harness = Harness::new(chatgpt(vec![
        fill("[previously used phone number]"), fill("<your number>"), fill("01555000333"),
        decision(BrainAction::Done { message: "Written.".into() }),
    ]));
    *harness.screen.items.lock().unwrap() = vec![box_];
    harness.run("write the phone number").await;
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn stuck_screen_stops_and_explains() {
    // Same screen forever: the loop must try another route twice
    // before giving up (never can't while a way exists), then stop.
    let planner = chatgpt(vec![
        decision(click("the Play button")),
        decision(click("the Play button again")),
        decision(click("the menu button")),
        decision(click("the Songs menu item")),
        decision(click("the search box")),
        decision(click("the first song")),
        decision(BrainAction::Done { message: "playing".into() }),
    ]);
    let mut harness = Harness::new(planner);
    harness.screen = MockScreen::new(ScreenMode::Same);
    let outcome = harness.run("gaan chalao").await;

    assert_eq!(outcome.status, BrainStatus::Stuck, "{}", outcome.message);
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 6,
        "2 no-progress steps, alternative route, twice, then stop");
    assert!(harness.phone.saw("trying another way"));
    assert!(outcome.message.contains("not changing"));
}

#[tokio::test]
async fn stop_anytime_halts_the_loop() {
    let planner = chatgpt(vec![
        decision(BrainAction::OpenApp { name: "Chrome".into() }),
        decision(BrainAction::OpenUrl { url: "https://www.youtube.com".into() }),
        decision(BrainAction::Done { message: "done".into() }),
    ]);
    let mut harness = Harness::new(planner.clone());
    // User presses Stop while the first action runs.
    harness.executor.cancel_on_execute = Some(harness.cancel.clone());
    let outcome = harness.run("youtube kholo").await;

    assert_eq!(outcome.status, BrainStatus::Stopped);
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 1);
    assert_eq!(planner.call_count(), 1, "no further brain calls after Stop");
    assert!(harness.phone.saw("Stopped"));
}

#[tokio::test]
async fn clarification_question_then_continue() {
    let planner = chatgpt(vec![
        decision(BrainAction::Ask {
            question: "Which file, report.pdf or report-final.pdf?".into(),
        }),
        decision(BrainAction::OpenFolder { path: "Downloads".into() }),
        decision(BrainAction::Done { message: "Opened report-final.pdf.".into() }),
    ]);
    let mut harness = Harness::new(planner);
    harness.phone = MockPhone::with_answers(vec![Some("report-final.pdf".into())]);
    let outcome = harness.run("oi file ta kholo").await;

    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(harness.phone.questions.lock().unwrap().len(), 1);
    assert!(outcome
        .history
        .iter()
        .any(|h| h.result.contains("User answered: report-final.pdf")));
    // A task that needed clarification is not saved as a recipe.
    assert!(!outcome.recipe_saved);
}

#[tokio::test]
async fn clarification_timeout_stops_instead_of_guessing() {
    let planner = chatgpt(vec![decision(BrainAction::Ask {
        question: "Which one do you mean?".into(),
    })]);
    let mut harness = Harness::new(planner);
    harness.phone = MockPhone::with_answers(vec![None]);
    let outcome = harness.run("oi ta kholo").await;

    assert_eq!(outcome.status, BrainStatus::ClarificationTimeout);
    assert!(harness.executor.actions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn destructive_step_needs_phone_confirmation() {
    let make = |phone: MockPhone| {
        let planner = chatgpt(vec![
            decision(BrainAction::Catalog {
                command: "empty_recycle_bin".into(),
                params: Map::new(),
            }),
            decision(BrainAction::Done { message: "Recycle Bin is empty.".into() }),
        ]);
        let mut harness = Harness::new(planner);
        harness.phone = phone;
        harness
    };

    // Denied: never executes.
    let harness = make(MockPhone::with_confirms(vec![AskResult::Denied]));
    let outcome = harness.run("recycle bin clear kore dao").await;
    assert_eq!(outcome.status, BrainStatus::Denied);
    assert!(harness.executor.actions.lock().unwrap().is_empty());
    assert!(harness.phone.confirm_messages.lock().unwrap()[0]
        .contains("permanently deletes"));

    // Approved: executes, then finishes.
    let harness = make(MockPhone::with_confirms(vec![AskResult::Approved]));
    let outcome = harness.run("recycle bin clear kore dao").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(harness.executor.action_labels(), vec!["Emptying the Recycle Bin"]);
}

#[tokio::test]
async fn risky_click_needs_confirmation_even_if_model_forgets() {
    let planner = chatgpt(vec![decision(click("the Delete button"))]);
    let harness = Harness::new(planner); // phone defaults to deny
    let outcome = harness.run("eta muche dao").await;
    assert_eq!(outcome.status, BrainStatus::Denied);
    assert!(harness.executor.actions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn recipe_replay_runs_locally_with_first_run_confirm() {
    // First run: brain does the task, recipe is saved.
    let way = || vec![
        decision(BrainAction::OpenApp { name: "Chrome".into() }),
        decision(BrainAction::OpenUrl { url: "https://www.youtube.com".into() }),
        decision(BrainAction::Done { message: "YouTube is open.".into() }),
    ];
    let harness = Harness::new(chatgpt([way(), way()].concat()));
    harness.run("open chrome and open youtube").await;
    let outcome = harness.run("open chrome and open youtube").await;
    assert_eq!(outcome.status, BrainStatus::Done);
    assert!(outcome.recipe_saved);
    let saved = harness.recipes.list();
    assert_eq!(saved.len(), 1);

    // Second run, similar goal, NO brain connected: recipe replays
    // after a first-run confirmation, with zero provider calls.
    let recipes = InMemoryRecipeStore::default();
    recipes.save(saved[0].clone());
    let executor = MockExecutor::new();
    let phone = MockPhone::with_confirms(vec![AskResult::Approved]);
    let outcome = run_brain_loop(
        "open chrome and open youtube please",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &BrainRouter::empty(),
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &executor,
            phone: &phone,
            recipes: Some(&recipes),
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(outcome.recipe_replayed);
    assert_eq!(executor.actions.lock().unwrap().len(), 2);
    assert!(phone.saw("Saved routine"));

    // Third run: no confirmation needed anymore (phone would deny).
    let executor = MockExecutor::new();
    let phone = MockPhone::new();
    let outcome = run_brain_loop(
        "open chrome and open youtube",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &BrainRouter::empty(),
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &executor,
            phone: &phone,
            recipes: Some(&recipes),
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(outcome.recipe_replayed);
}

#[tokio::test]
async fn recipe_failure_disables_recipe() {
    let recipes = InMemoryRecipeStore::default();
    recipes.save(Recipe {
        id: "r1".into(),
        goal_pattern: "open chrome youtube".into(),
        goal_example: "open chrome and open youtube".into(),
        steps: vec![
            BrainAction::OpenApp { name: "Chrome".into() },
            BrainAction::OpenUrl { url: "https://www.youtube.com".into() },
        ],
        done_message: "YouTube is open.".into(),
        enabled: true,
        replay_count: 3, // already confirmed before
        success_count: 3,
        failure_count: 0,
        created_at: "2026-12-20T00:00:00Z".into(),
        last_used_at: None,
        expect: None,
    });
    let outcome = run_brain_loop(
        "open chrome and open youtube",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &BrainRouter::empty(),
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &MockExecutor::failing(10),
            phone: &MockPhone::new(),
            recipes: Some(&recipes),
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Failed);
    let stored = recipes.list();
    assert!(!stored[0].enabled, "failed recipe must be disabled");
    assert_eq!(stored[0].failure_count, 1);
}

#[tokio::test]
async fn provider_routing_prefers_strongest_connected() {
    let gemini = Arc::new(ScriptedPlanner::new(
        "Gemini",
        BrainIdentity::gemini_free(),
        vec![decision(BrainAction::Done { message: "gemini did it".into() })],
    ));
    let chatgpt = chatgpt(vec![decision(BrainAction::Done {
        message: "chatgpt did it".into(),
    })]);
    // Gemini listed first on purpose: routing must still pick ChatGPT.
    let router = BrainRouter::new(vec![gemini.clone(), chatgpt.clone()]);
    assert_eq!(router.status_line(), "AI: ChatGPT");

    let outcome = run_brain_loop(
        "kichu ekta koro",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &router,
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &MockExecutor::new(),
            phone: &MockPhone::new(),
            recipes: None,
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Done);
    assert_eq!(outcome.message, "chatgpt did it");
    assert_eq!(chatgpt.call_count(), 1);
    assert_eq!(gemini.call_count(), 0, "free brain untouched while strong one works");
}

#[tokio::test]
async fn provider_error_falls_back_to_gemini_free() {
    let gemini = Arc::new(ScriptedPlanner::new(
        "Gemini",
        BrainIdentity::gemini_free(),
        vec![decision(BrainAction::Done { message: "gemini finished it".into() })],
    ));
    let chatgpt = chatgpt(vec![Err(ProviderError::http(
        "ChatGPT",
        429,
        "usage limit reached",
    ))]);
    let router = BrainRouter::new(vec![chatgpt, gemini.clone()]);
    let phone = MockPhone::new();
    let outcome = run_brain_loop(
        "kichu ekta koro",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &router,
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &MockExecutor::new(),
            phone: &phone,
            recipes: None,
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(outcome.brain_label.as_deref(), Some("Gemini"));
    assert!(phone.saw("AI: Gemini"));
}

#[tokio::test]
async fn no_brain_no_recipe_is_honest() {
    let phone = MockPhone::new();
    let outcome = run_brain_loop(
        "amar report ta sajiye dao",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &BrainRouter::empty(),
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &MockExecutor::new(),
            phone: &phone,
            recipes: None,
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::NoBrain);
    assert!(outcome.message.contains("Connect ChatGPT, Claude or Gemini"));
}

#[tokio::test]
async fn masked_screen_cannot_receive_a_guessed_click() {
    let planner = chatgpt(vec![decision(click("Save")), decision(BrainAction::Cannot {
        message: "The screen is hidden.".into(),
    })]);
    let mut harness = Harness::new(planner);
    harness.screen = MockScreen::new(ScreenMode::Masked);
    let _ = harness.run("click Save").await;
    assert!(harness.executor.actions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn masked_screen_is_never_sent_to_the_brain() {
    let planner = chatgpt(vec![decision(BrainAction::Cannot {
        message: "The PC is asking for a password, so I cannot continue.".into(),
    })]);
    let mut harness = Harness::new(planner.clone());
    harness.screen = MockScreen::new(ScreenMode::Masked);
    let outcome = harness.run("password page ta dekho").await;
    assert_eq!(outcome.status, BrainStatus::Cannot);
    let calls = planner.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert!(!calls[0].2, "masked screenshot must not reach the provider");
}

#[tokio::test]
async fn max_steps_caps_the_loop() {
    let scroll = || {
        decision(BrainAction::Scroll { amount: -3, axis: "vertical".into() })
    };
    let planner = chatgpt(vec![scroll(), scroll(), scroll(), scroll(), scroll()]);
    let mut harness = Harness::new(planner);
    harness.config.max_steps = 3;
    let outcome = harness.run("scroll korte thako").await;
    assert_eq!(outcome.status, BrainStatus::MaxSteps);
    assert_eq!(outcome.steps_taken, 3);
    assert!(outcome.message.contains("3-step limit"));
}

#[tokio::test]
async fn invalid_brain_step_is_rejected_not_executed() {
    let planner = chatgpt(vec![
        // Model tries a blocked catalog command, then corrects itself.
        decision(BrainAction::Catalog {
            command: "clipboard_get".into(),
            params: Map::new(),
        }),
        decision(BrainAction::Done { message: "All good.".into() }),
    ]);
    let harness = Harness::new(planner);
    let outcome = harness.run("clipboard dekhao").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(harness.executor.actions.lock().unwrap().is_empty());
    assert!(outcome
        .history
        .iter()
        .any(|h| h.result.contains("Rejected by safety check")));
}

#[tokio::test]
async fn dual_mode_desk_goal_mirrors_to_phone_and_desk_answers() {
    // Desk mode: goal spoken at the PC. Progress must reach BOTH the
    // desk surface and the phone; the clarification is answered at
    // the desk (phone never answers) and the loop continues.
    let planner = chatgpt(vec![
        decision(BrainAction::Ask {
            question: "Which file, report.pdf or report-final.pdf?".into(),
        }),
        decision(BrainAction::OpenFolder { path: "Downloads".into() }),
        decision(BrainAction::Done { message: "Opened report-final.pdf.".into() }),
    ]);
    let router = BrainRouter::new(vec![planner]);
    let desk = Arc::new(MockPhone::with_answers(vec![Some("report-final.pdf".into())]));
    let phone = Arc::new(MockPhone::new()); // never answers
    let channel = DualSurfaceChannel::new(
        GoalSource::DeskVoice,
        Some(desk.clone() as Arc<dyn PhoneChannel>),
        Some(Box::new(phone.clone() as Arc<dyn PhoneChannel>)),
    );
    assert_eq!(channel.channel_count(), 2);
    let outcome = run_brain_loop(
        "oi file ta kholo to",
        &BrainDeps {
            source: GoalSource::DeskVoice,
            router: &router,
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &MockExecutor::new(),
            phone: &channel,
            recipes: None,
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(outcome.source, GoalSource::DeskVoice);
    assert!(desk.saw("AI: ChatGPT") && phone.saw("AI: ChatGPT"),
        "progress goes to originating surface + phone");
    assert!(desk.saw("Done:") && phone.saw("Done:"));
    assert_eq!(desk.questions.lock().unwrap().len(), 1);
    assert_eq!(phone.questions.lock().unwrap().len(), 1,
        "question is asked on both surfaces, first answer wins");
}

#[tokio::test]
async fn dual_mode_desk_type_and_phone_share_the_same_pipeline() {
    // Same brain/catalog/gates: a typed desk goal and a phone goal
    // both run the loop; a phone goal does not prompt the desk.
    for source in [GoalSource::DeskType, GoalSource::Phone] {
        let planner = chatgpt(vec![
            decision(BrainAction::Catalog {
                command: "empty_recycle_bin".into(),
                params: Map::new(),
            }),
            decision(BrainAction::Done { message: "Recycle Bin is empty.".into() }),
        ]);
        let router = BrainRouter::new(vec![planner]);
        let desk = Arc::new(MockPhone::with_confirms(vec![AskResult::Approved]));
        let phone = Arc::new(MockPhone::with_confirms(vec![AskResult::Approved]));
        let channel = DualSurfaceChannel::new(
            source,
            Some(desk.clone() as Arc<dyn PhoneChannel>),
            Some(Box::new(phone.clone() as Arc<dyn PhoneChannel>)),
        );
        let executor = MockExecutor::new();
        let outcome = run_brain_loop(
            "recycle bin clear kore dao",
            &BrainDeps {
                source,
                router: &router,
                screen: &MockScreen::new(ScreenMode::Changing),
                executor: &executor,
                phone: &channel,
                recipes: None,
                config: &fast_config(),
                cancel: &CancelToken::new(),
            },
        )
        .await;
        assert_eq!(outcome.status, BrainStatus::Done, "{source:?}: {}", outcome.message);
        assert_eq!(outcome.source, source);
        assert_eq!(executor.actions.lock().unwrap().len(), 1,
            "destructive gate applies in both modes");
        if source == GoalSource::Phone {
            assert!(desk.progress.lock().unwrap().is_empty(),
                "phone goals do not prompt the desk surface");
            assert_eq!(channel.channel_count(), 1);
        } else {
            assert!(desk.saw("AI: ChatGPT") && phone.saw("AI: ChatGPT"));
            assert_eq!(channel.channel_count(), 2);
        }
    }
}

#[tokio::test]
async fn cannot_is_pushed_back_to_try_the_human_way() {
    // No direct tool -> brain first says cannot, loop pushes back,
    // brain does it the human way (open app, click UI) and succeeds.
    let planner = chatgpt(vec![
        decision(BrainAction::Cannot {
            message: "There is no direct command for that.".into(),
        }),
        decision(BrainAction::OpenApp { name: "Settings".into() }),
        decision(click("the Storage menu item")),
        decision(BrainAction::Done { message: "Storage page is open.".into() }),
    ]);
    let harness = Harness::new(planner);
    let outcome = harness.run("storage page ta kholo").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(harness.phone.saw("try another way"));
    assert!(outcome
        .history
        .iter()
        .any(|h| h.result.contains("try the human way")));
}

#[tokio::test]
async fn truly_impossible_cannot_is_accepted_at_once() {
    let planner = chatgpt(vec![decision(BrainAction::Cannot {
        message: "The PC is locked and needs your password to unlock.".into(),
    })]);
    let harness = Harness::new(planner.clone());
    let outcome = harness.run("pc unlock kore dao").await;
    assert_eq!(outcome.status, BrainStatus::Cannot);
    assert_eq!(planner.call_count(), 1, "no pushback for truly impossible");
}

#[tokio::test]
async fn destructive_asks_once_then_executes_fully() {
    // Same destructive command needed twice in one task: one
    // confirmation, both executions, no second ask.
    let planner = chatgpt(vec![
        decision(BrainAction::Catalog {
            command: "empty_recycle_bin".into(),
            params: Map::new(),
        }),
        decision(BrainAction::Catalog {
            command: "empty_recycle_bin".into(),
            params: Map::new(),
        }),
        decision(BrainAction::Done { message: "Recycle Bin is empty.".into() }),
    ]);
    let mut harness = Harness::new(planner);
    harness.phone = MockPhone::with_confirms(vec![AskResult::Approved]);
    let outcome = harness.run("recycle bin pura clear kore dao").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 2);
    assert_eq!(harness.phone.confirm_messages.lock().unwrap().len(), 1,
        "asked once, executed fully");
}

#[tokio::test]
async fn repeated_failures_try_another_route_before_giving_up() {
    let planner = chatgpt(vec![
        decision(BrainAction::OpenApp { name: "MissingApp".into() }),
        decision(BrainAction::OpenApp { name: "MissingApp".into() }),
        decision(BrainAction::OpenApp { name: "MissingApp".into() }),
        // After the pushback, a different route succeeds.
        decision(BrainAction::OpenFolder { path: "Downloads".into() }),
        decision(BrainAction::Done { message: "Downloads is open.".into() }),
    ]);
    let mut harness = Harness::new(planner);
    harness.executor = MockExecutor::failing(3);
    let outcome = harness.run("oi jinish ta kholo").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(harness.phone.saw("trying another way"));
}

// ---- parity features: pause / redirect / recipes / annotate / voice --

struct FakeProbe {
    snapshot: Mutex<InputSnapshot>,
    typing_until: Mutex<Option<std::time::Instant>>,
}

impl FakeProbe {
    fn idle_at(x: i64, y: i64) -> Arc<Self> {
        Arc::new(Self {
            snapshot: Mutex::new(InputSnapshot {
                cursor: Some((x, y)),
                typing: false,
                mouse_button_down: false,
            }),
            typing_until: Mutex::new(None),
        })
    }
    fn set_cursor(&self, x: i64, y: i64) {
        self.snapshot.lock().unwrap().cursor = Some((x, y));
    }
}

impl UserActivityProbe for FakeProbe {
    fn snapshot(&self) -> InputSnapshot {
        let mut snap = *self.snapshot.lock().unwrap();
        if let Some(until) = *self.typing_until.lock().unwrap() {
            snap.typing = std::time::Instant::now() < until;
        }
        snap
    }
}

struct FakeSpeaker {
    spoken: Mutex<Vec<String>>,
}
impl VoiceReply for FakeSpeaker {
    fn speak(&self, text: &str) -> Result<(), String> {
        self.spoken.lock().unwrap().push(text.to_string());
        Ok(())
    }
}

fn fast_pause_settings(harness: &mut Harness) {
    harness.config.settings.pause_idle_resume = Duration::from_millis(150);
    harness.config.settings.pause_max = Duration::from_secs(60);
}

#[tokio::test]
async fn pause_on_user_typing_then_auto_resume() {
    let planner = chatgpt(vec![
        decision(BrainAction::OpenApp { name: "Chrome".into() }),
        decision(BrainAction::Done { message: "Chrome is open.".into() }),
    ]);
    let mut harness = Harness::new(planner);
    // Nothing changed on the screen meanwhile, so the same step runs
    // after the pause without asking the AI again.
    harness.screen = MockScreen::new(ScreenMode::Same);
    fast_pause_settings(&mut harness);
    let probe = FakeProbe::idle_at(100, 100);
    *probe.typing_until.lock().unwrap() =
        Some(std::time::Instant::now() + Duration::from_millis(400));
    harness.config.control.set_probe(probe);
    let outcome = harness.run("chrome kholo").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(harness.phone.saw("You are typing"), "paused for the user's typing");
    assert!(harness.phone.saw("Continuing"), "resumed after idle");
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn user_mouse_move_discards_planned_click() {
    // The user grabs the mouse while the brain is planning: the
    // planned click must never run; the loop pauses, re-checks,
    // and only then finishes.
    struct GrabPlanner {
        probe: Arc<FakeProbe>,
        calls: Mutex<usize>,
    }
    impl agent_core::ProviderPlanner for GrabPlanner {
        fn name(&self) -> &str {
            "Grab"
        }
        fn plan<'a>(&'a self, _text: &'a str) -> BoxFuture<'a, agent_core::PlanOutcome> {
            Box::pin(async {
                agent_core::PlanOutcome::Cannot { message: "loop only".into() }
            })
        }
    }
    impl StepPlanner for GrabPlanner {
        fn identity(&self) -> BrainIdentity {
            BrainIdentity::chatgpt()
        }
        fn plan_step<'a>(
            &'a self,
            _request: &'a StepRequest,
        ) -> BoxFuture<'a, Result<StepDecision, ProviderError>> {
            Box::pin(async move {
                let mut calls = self.calls.lock().unwrap();
                *calls += 1;
                if *calls == 1 {
                    self.probe.set_cursor(900, 900); // user took the mouse
                    Ok(StepDecision::new(click("the Save button")))
                } else {
                    Ok(StepDecision::new(BrainAction::Done {
                        message: "Checked again.".into(),
                    }))
                }
            })
        }
    }
    let probe = FakeProbe::idle_at(100, 100);
    let mut harness = Harness::new(chatgpt(vec![]));
    harness.router = BrainRouter::new(vec![Arc::new(GrabPlanner {
        probe: probe.clone(),
        calls: Mutex::new(0),
    }) as Arc<dyn StepPlanner>]);
    fast_pause_settings(&mut harness);
    harness.config.control.set_probe(probe);
    let outcome = harness.run("save button e click koro").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(
        harness.executor.actions.lock().unwrap().is_empty(),
        "planned click must not run after the user moved the mouse"
    );
    assert!(harness.phone.saw("You moved the mouse"));
    assert!(outcome
        .history
        .iter()
        .any(|h| h.result.contains("this step was not run")));
}

#[tokio::test]
async fn redirect_replaces_goal_at_step_boundary() {
    let planner = chatgpt(vec![
        decision(BrainAction::OpenApp { name: "Chrome".into() }),
        decision(BrainAction::Done { message: "Notepad is open.".into() }),
    ]);
    let mut harness = Harness::new(planner.clone());
    harness.executor.redirect_on_execute = Some((
        harness.config.control.clone(),
        "open notepad instead".to_string(),
    ));
    let outcome = harness.run("open chrome").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(harness.phone.saw("changing to: open notepad instead"));
    let calls = planner.calls.lock().unwrap();
    assert_eq!(calls[0].0, "open chrome");
    assert_eq!(calls[1].0, "open notepad instead", "next step plans the new goal");
}

#[tokio::test]
async fn ask_every_action_autonomy_asks_each_time() {
    let planner = chatgpt(vec![
        decision(click("the search box")),
        decision(click("the first result")),
        decision(BrainAction::Done { message: "done".into() }),
    ]);
    let mut harness = Harness::new(planner);
    harness.config.settings.autonomy = Autonomy::AskEveryAction;
    harness.phone = MockPhone::with_confirms(vec![AskResult::Approved, AskResult::Denied]);
    let outcome = harness.run("search kore result kholo").await;
    assert_eq!(outcome.status, BrainStatus::Denied);
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 1,
        "second action denied, never ran");
    assert_eq!(harness.phone.confirm_messages.lock().unwrap().len(), 2,
        "asked before every action");
}

#[test]
fn parameterized_recipe_slots() {
    let recipe = Recipe {
        id: "r-param".into(),
        goal_pattern: "open chrome and search youtube for lofi song".into(),
        goal_example: "open chrome and search youtube for lofi song".into(),
        steps: vec![
            BrainAction::OpenApp { name: "Chrome".into() },
            BrainAction::TypeText { text: "lofi song".into() },
            BrainAction::Catalog {
                command: "search_file".into(),
                params: {
                    let mut m = Map::new();
                    m.insert("query".into(), serde_json::json!("lofi song"));
                    m
                },
            },
        ],
        done_message: "Searching for lofi song.".into(),
        enabled: true,
        replay_count: 3,
        success_count: 3,
        failure_count: 0,
        created_at: "2026-12-20T00:00:00Z".into(),
        last_used_at: None,
        expect: None,
    };
    match parameterize_recipe(&recipe, "open chrome and search youtube for jazz piano") {
        ParameterizedRecipe::Ready { steps, done_message, substitutions, expect } => {
            assert!(expect.is_none());
            assert_eq!(substitutions.len(), 1);
            assert_eq!(substitutions[0].from, "lofi song");
            assert_eq!(substitutions[0].to, "jazz piano");
            assert_eq!(steps[1], BrainAction::TypeText { text: "jazz piano".into() });
            match &steps[2] {
                BrainAction::Catalog { params, .. } => {
                    assert_eq!(params["query"], "jazz piano");
                }
                other => panic!("unexpected step {other:?}"),
            }
            assert_eq!(done_message, "Searching for jazz piano.");
        }
        other => panic!("expected Ready, got {other:?}"),
    }
    // File-name slot.
    let subs = recipe_slot_substitutions(
        "open report.pdf in downloads",
        "open budget.xlsx in downloads",
    );
    assert_eq!(subs, vec![RecipeSubstitution {
        from: "report.pdf".into(),
        to: "budget.xlsx".into(),
    }]);
    // Changed content that no step mentions: refuse, do it fresh.
    match parameterize_recipe(&recipe, "open chrome and search spotify for lofi song") {
        ParameterizedRecipe::NotApplicable { .. } => {}
        other => panic!("expected NotApplicable, got {other:?}"),
    }
    // Filler-only difference replays as-is.
    match parameterize_recipe(
        &recipe,
        "open chrome and search youtube for lofi song please",
    ) {
        ParameterizedRecipe::Ready { substitutions, .. } => {
            assert!(substitutions.is_empty());
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

#[tokio::test]
async fn parameterized_recipe_replay_substitutes_search_term() {
    let recipes = InMemoryRecipeStore::default();
    recipes.save(Recipe {
        id: "r-param".into(),
        goal_pattern: "open chrome and search youtube for lofi song".into(),
        goal_example: "open chrome and search youtube for lofi song".into(),
        steps: vec![
            BrainAction::OpenApp { name: "Chrome".into() },
            BrainAction::TypeText { text: "lofi song".into() },
        ],
        done_message: "Searching for lofi song.".into(),
        enabled: true,
        replay_count: 3,
        success_count: 3,
        failure_count: 0,
        created_at: "2026-12-20T00:00:00Z".into(),
        last_used_at: None,
        expect: None,
    });
    let executor = MockExecutor::new();
    // Slot changed -> shown for OK even though replayed before.
    let phone = MockPhone::with_confirms(vec![AskResult::Approved]);
    let outcome = run_brain_loop(
        "open chrome and search youtube for jazz piano",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &BrainRouter::empty(),
            screen: &MockScreen::new(ScreenMode::Changing),
            executor: &executor,
            phone: &phone,
            recipes: Some(&recipes),
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(outcome.recipe_replayed);
    assert_eq!(outcome.message, "Searching for jazz piano.");
    assert_eq!(
        executor.actions.lock().unwrap()[1],
        BrainAction::TypeText { text: "jazz piano".into() }
    );
    assert!(phone.confirm_messages.lock().unwrap()[0].contains("jazz piano"));
    // The saved template keeps the original slot.
    assert_eq!(
        recipes.list()[0].steps[1],
        BrainAction::TypeText { text: "lofi song".into() }
    );
}

#[tokio::test]
async fn show_me_where_annotates_instead_of_clicking() {
    let planner = chatgpt(vec![
        decision(BrainAction::Click {
            target: "the Save button".into(),
            x: 820.0,
            y: 640.0,
            button: "left".into(),
            double: false,
            risky: false,
        }),
        decision(BrainAction::Done { message: "done".into() }),
    ]);
    let harness = Harness::new(planner);
    let events: Arc<Mutex<Vec<BrainEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink_events = events.clone();
    harness.config.control.set_event_sink(Arc::new(move |event| {
        sink_events.lock().unwrap().push(event);
    }));
    let outcome = harness.run("show me where the Save button is").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(outcome.message.contains("marked on your screen"));
    assert!(harness.executor.actions.lock().unwrap().is_empty(), "never clicked");
    let annotation = harness
        .config
        .control
        .last_annotation()
        .expect("annotation recorded for the overlay");
    assert_eq!(annotation.label, "the Save button");
    assert_eq!((annotation.x, annotation.y), (820.0, 640.0));
    assert!(matches!(
        // The first one says that the job began.
        events.lock().unwrap().get(1),
        Some(BrainEvent::Annotation(_))
    ));
    assert!(detect_show_me_intent("কোথায় আছে save button ta dekhao kothay"));
    assert!(!detect_show_me_intent("save button e click koro"));
}

#[tokio::test]
async fn voice_reply_speaks_final_result_when_enabled() {
    let planner = chatgpt(vec![decision(BrainAction::Done {
        message: "কাজ শেষ হয়েছে।".into(),
    })]);
    let mut harness = Harness::new(planner);
    harness.config.settings.voice_reply = true;
    let speaker = Arc::new(FakeSpeaker { spoken: Mutex::new(Vec::new()) });
    harness.config.control.set_speaker(speaker.clone());
    let outcome = harness.run("kaj ta kore dao").await;
    assert_eq!(outcome.status, BrainStatus::Done);
    assert_eq!(
        speaker.spoken.lock().unwrap().as_slice(),
        ["কাজ শেষ হয়েছে।"],
        "Bangla result passed through unchanged"
    );
}

#[tokio::test]
async fn private_mode_only_uses_local_brain() {
    let cloud = chatgpt(vec![decision(BrainAction::Done {
        message: "cloud did it".into(),
    })]);
    let local = Arc::new(ScriptedPlanner::new(
        "Ollama",
        BrainIdentity::custom("Ollama (on this PC)", BrainStrength::Standard, None)
            .with_local(true),
        vec![decision(BrainAction::Done { message: "local did it".into() })],
    ));
    let mut harness = Harness::new(cloud.clone());
    harness.router = BrainRouter::new(vec![
        cloud.clone() as Arc<dyn StepPlanner>,
        local.clone() as Arc<dyn StepPlanner>,
    ]);
    harness.config.settings.private_mode = true;
    let outcome = harness.run("kichu koro").await;
    assert_eq!(outcome.message, "local did it");
    assert_eq!(cloud.call_count(), 0, "screen never offered to the cloud brain");
    assert_eq!(local.call_count(), 1);

    // Private mode with no local brain: honest stop, cloud untouched.
    let cloud = chatgpt(vec![decision(BrainAction::Done { message: "x".into() })]);
    let mut harness = Harness::new(cloud.clone());
    harness.config.settings.private_mode = true;
    let outcome = harness.run("kichu koro").await;
    assert_eq!(outcome.status, BrainStatus::NoBrain);
    assert!(outcome.message.contains("Private mode"));
    assert_eq!(cloud.call_count(), 0);
}

#[tokio::test]
async fn monitor_and_mouse_speed_reach_capture_and_executor() {
    let planner = chatgpt(vec![
        decision(click("the search box")),
        decision(BrainAction::Done { message: "done".into() }),
    ]);
    let mut harness = Harness::new(planner);
    harness.config.settings.monitor = MonitorSelection::Index(1);
    harness.config.settings.mouse_speed = MouseSpeed::Slow;
    let outcome = harness.run("search box e click koro").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(
        harness.screen.monitors.lock().unwrap().iter().all(|m| m == "1"),
        "every capture used display 1"
    );
    assert_eq!(
        harness.executor.contexts.lock().unwrap().as_slice(),
        [(MouseSpeed::Slow, "1".to_string())]
    );
    assert_eq!(MonitorSelection::parse("primary"), Some(MonitorSelection::Primary));
    assert_eq!(MonitorSelection::Index(2).capture_param(), "2");
}

#[test]
fn settings_bridge_from_config() {
    let mut settings = BrainSettings::default();
    settings.apply_config_json(&serde_json::json!({
        "autonomyLevel": "ask-every-action",
        "privateMode": true,
        "mouseSpeed": "slow",
        "monitor": 1,
        "voiceReply": true,
        "customInstructions": "always open email in Chrome",
        "unknownKey": 42
    }));
    assert_eq!(settings.autonomy, Autonomy::AskEveryAction);
    assert!(settings.private_mode);
    assert_eq!(settings.mouse_speed, MouseSpeed::Slow);
    // One choice for the whole work also sets the pointer.
    settings.apply_config_json(&serde_json::json!({"mouseSpeed": "slow", "workSpeed": "fast"}));
    assert_eq!((settings.work_speed, settings.mouse_speed), (WorkSpeed::Fast, MouseSpeed::Instant));
    assert_eq!(settings.monitor, MonitorSelection::Index(1));
    assert!(settings.voice_reply);
    assert!(system_prompt_with(15, &settings.custom_instructions)
        .contains("always open email in Chrome"));
    assert!(!system_prompt(15).contains("STANDING RULES"));
}

// ---------- step timings + recipe expect ----------

#[test]
fn expect_check_verdicts() {
    let title_expect = RecipeExpect::window_title("YouTube");
    assert_eq!(
        check_expect(&title_expect, Some("lofi - YouTube - Chrome"), None),
        ExpectVerdict::Verified
    );
    assert!(matches!(
        check_expect(&title_expect, Some("Inbox - Gmail"), None),
        ExpectVerdict::Mismatch { .. }
    ));
    assert!(matches!(
        check_expect(&title_expect, None, None),
        ExpectVerdict::CouldNotVerify { .. }
    ));
    let clip_expect = RecipeExpect {
        kind: "clipboard".into(),
        text: "report.pdf".into(),
    };
    assert_eq!(
        check_expect(&clip_expect, None, Some("C:\\files\\Report.PDF")),
        ExpectVerdict::Verified
    );
    // Unknown kind never verifies.
    let odd = RecipeExpect { kind: "ocr".into(), text: "x".into() };
    assert!(matches!(
        check_expect(&odd, Some("x"), Some("x")),
        ExpectVerdict::CouldNotVerify { .. }
    ));
    // Derived from the last wait-for-window step.
    let steps = vec![
        BrainAction::OpenApp { name: "Chrome".into() },
        BrainAction::WaitForWindow { title: "YouTube".into(), timeout_seconds: 15.0 },
    ];
    assert_eq!(derive_expect(&steps), Some(RecipeExpect::window_title("YouTube")));
    assert_eq!(derive_expect(&steps[..1]), None);
}

fn expect_recipe(expect: Option<RecipeExpect>) -> Recipe {
    Recipe {
        id: "r-expect".into(),
        goal_pattern: "open chrome youtube".into(),
        goal_example: "open chrome and open youtube".into(),
        steps: vec![
            BrainAction::OpenApp { name: "Chrome".into() },
            BrainAction::OpenUrl { url: "https://www.youtube.com".into() },
        ],
        done_message: "YouTube is open.".into(),
        enabled: true,
        replay_count: 3,
        success_count: 3,
        failure_count: 0,
        created_at: "2026-12-20T00:00:00Z".into(),
        last_used_at: None,
        expect,
    }
}

async fn replay_with_title(
    expect: Option<RecipeExpect>,
    title: Option<&str>,
) -> (BrainOutcome, InMemoryRecipeStore, MockPhone) {
    let recipes = InMemoryRecipeStore::default();
    recipes.save(expect_recipe(expect));
    let screen = MockScreen::new(ScreenMode::Changing);
    *screen.title.lock().unwrap() = title.map(|t| t.to_string());
    let phone = MockPhone::new();
    let outcome = run_brain_loop(
        "open chrome and open youtube",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &BrainRouter::empty(),
            screen: &screen,
            executor: &MockExecutor::new(),
            phone: &phone,
            recipes: Some(&recipes),
            config: &fast_config(),
            cancel: &CancelToken::new(),
        },
    )
    .await;
    (outcome, recipes, phone)
}

#[tokio::test]
async fn recipe_expect_verified_mismatch_and_unverifiable() {
    // Verified: title contains the expected text.
    let (outcome, recipes, phone) = replay_with_title(
        Some(RecipeExpect::window_title("YouTube")),
        Some("lofi - YouTube - Chrome"),
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(outcome.expect_check.as_deref(), Some("verified"));
    assert!(recipes.list()[0].enabled);
    // Timed progress frames carried step/max/duration.
    let steps = phone.progress_steps.lock().unwrap();
    assert!(steps.iter().any(|(_, step, max, dur)| *step == 1 && *max == 2 && dur.is_some()));
    assert!(outcome.history.iter().all(|r| r.duration_ms < 60_000));
    let json = outcome.to_json();
    assert_eq!(json["expectCheck"], "verified");
    assert!(json["history"][0]["durationMs"].is_number());

    // Mismatch: honest failure, recipe turned off.
    let (outcome, recipes, _) = replay_with_title(
        Some(RecipeExpect::window_title("YouTube")),
        Some("Inbox - Gmail"),
    )
    .await;
    assert_eq!(outcome.status, BrainStatus::Failed, "{}", outcome.message);
    assert!(outcome.message.contains("finish check failed"), "{}", outcome.message);
    assert!(!recipes.list()[0].enabled);

    // Cannot read the title: done, but says it could not verify.
    let (outcome, recipes, _) =
        replay_with_title(Some(RecipeExpect::window_title("YouTube")), None).await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(outcome.message.contains("could not verify"), "{}", outcome.message);
    assert!(recipes.list()[0].enabled);
}

#[tokio::test]
async fn brain_steps_report_step_max_and_duration() {
    let harness = Harness::new(chatgpt(vec![
        decision(BrainAction::OpenApp { name: "Chrome".into() }),
        decision(BrainAction::Done { message: "Chrome is open.".into() }),
    ]));
    let outcome = harness.run("open chrome").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    let steps = harness.phone.progress_steps.lock().unwrap();
    assert!(
        steps.iter().any(|(msg, step, max, dur)| {
            msg.contains("Chrome") && *step == 1 && *max >= 1 && dur.is_some()
        }),
        "{steps:?}"
    );
    assert_eq!(outcome.history.len(), 1);
    assert!(outcome.to_json()["history"][0]["durationMs"].is_number());
}

// ---- a real picture: what counts as "the screen changed" ----

/// Shows the given pictures one after another, then the last one.
struct Pictures {
    left: Mutex<VecDeque<Vec<u8>>>,
}

fn picture(marks: &[(u32, u32, u32, u32)]) -> Vec<u8> {
    let mut img = image::GrayImage::from_pixel(400, 300, image::Luma([255]));
    for &(x, y, w, h) in marks {
        for dx in 0..w {
            for dy in 0..h {
                img.put_pixel(x + dx, y + dy, image::Luma([0]));
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

impl ScreenSource for Pictures {
    fn capture<'a>(&'a self) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async move {
            let mut left = self.left.lock().unwrap();
            let bytes = if left.len() > 1 { left.pop_front().unwrap() } else { left[0].clone() };
            Ok(Capture {
                bytes,
                format: "png".into(),
                width: 400,
                height: 300,
                masked: false,
                mask_reason: None,
            })
        })
    }
}

async fn change_seen(before: Vec<u8>, after: Vec<u8>) -> Option<bool> {
    let planner = chatgpt(vec![
        decision(click("the box")),
        decision(BrainAction::Done { message: "ok".into() }),
    ]);
    let harness = Harness::new(planner);
    let screen = Pictures { left: Mutex::new(vec![before, after].into()) };
    let outcome = run_brain_loop(
        "click the box",
        &BrainDeps {
            source: GoalSource::Phone,
            router: &harness.router,
            screen: &screen,
            executor: &harness.executor,
            phone: &harness.phone,
            recipes: None,
            config: &harness.config,
            cancel: &harness.cancel,
        },
    )
    .await;
    outcome.history[0].screen_changed
}

#[tokio::test]
async fn blinking_caret_is_not_a_change_but_a_typed_word_is() {
    let caret = picture(&[(50, 50, 2, 16)]);
    assert_eq!(change_seen(picture(&[]), caret).await, Some(false));
    let word = picture(&[(50, 50, 3, 12), (58, 50, 3, 12), (66, 50, 3, 12)]);
    assert_eq!(change_seen(picture(&[]), word).await, Some(true));
}

#[tokio::test]
async fn one_dropped_connection_does_not_end_the_job() {
    let planner = chatgpt(vec![
        Err(ProviderError::transport("ChatGPT", "connection reset")),
        decision(BrainAction::OpenApp { name: "Chrome".into() }),
        Err(ProviderError::http("ChatGPT", 503, "busy")),
        decision(BrainAction::Done { message: "Chrome is open.".into() }),
    ]);
    let harness = Harness::new(planner);
    let outcome = harness.run("chrome kholo").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(harness.phone.saw("Trying again"));

    // A wrong key is not asked again.
    let planner = chatgpt(vec![Err(ProviderError::http("ChatGPT", 401, "bad key"))]);
    let harness = Harness::new(planner.clone());
    let outcome = harness.run("chrome kholo").await;
    assert_eq!(outcome.status, BrainStatus::ProviderError);
    assert_eq!(planner.call_count(), 1);
}

// ---- things picked from the list, plans of several steps, memory -----

/// A scripted AI that also keeps everything it was told.
struct Watcher {
    script: ScriptedPlanner,
    seen: Mutex<Vec<StepRequest>>,
}

impl ProviderPlanner for Watcher {
    fn name(&self) -> &str {
        self.script.name()
    }
    fn plan<'a>(&'a self, text: &'a str) -> BoxFuture<'a, PlanOutcome> {
        self.script.plan(text)
    }
}

impl StepPlanner for Watcher {
    fn identity(&self) -> BrainIdentity {
        self.script.identity()
    }
    fn plan_step<'a>(
        &'a self,
        request: &'a StepRequest,
    ) -> BoxFuture<'a, Result<StepDecision, ProviderError>> {
        self.seen.lock().unwrap().push(request.clone());
        self.script.plan_step(request)
    }
}

/// The answers are written the way a real AI writes them.
fn answering(answers: &[&str]) -> (Arc<Watcher>, Harness) {
    let decisions = answers.iter().map(|a| Ok(parse_step_decision(a).unwrap())).collect();
    let watcher = Arc::new(Watcher {
        script: ScriptedPlanner::new("ChatGPT", BrainIdentity::chatgpt(), decisions),
        seen: Mutex::new(Vec::new()),
    });
    let mut harness = Harness::new(chatgpt(vec![]));
    harness.router = BrainRouter::new(vec![watcher.clone()]);
    *harness.screen.front.lock().unwrap() = Some((7, "chrome.exe".into()));
    *harness.screen.items.lock().unwrap() = vec![
        thing("Title", ElementKind::Field, 100),
        thing("Note", ElementKind::Field, 200),
        thing("Submit", ElementKind::Button, 300),
        thing("Delete note", ElementKind::Button, 400),
    ];
    (watcher, harness)
}

fn thing(name: &str, kind: ElementKind, y: i64) -> ScreenItem {
    ScreenItem { name: name.into(), kind, rect: (50, y, 200, 30), window: 7, ..Default::default() }
}

/// What was done, in short: "fill Note=hello", "click Submit".
fn deeds(harness: &Harness) -> Vec<String> {
    let told = |item: &Option<Box<ScreenItem>>| item.as_ref().map(|i| i.name.clone()).unwrap_or_default();
    let actions = harness.executor.actions.lock().unwrap();
    actions
        .iter()
        .map(|a| match a {
            BrainAction::Fill { item, text, .. } => format!("fill {}={text}", told(item)),
            BrainAction::ClickItem { item, .. } => format!("click {}", told(item)),
            other => other.progress_label(),
        })
        .collect()
}

#[tokio::test]
async fn a_note_is_written_and_then_submitted_with_one_question_to_the_ai() {
    let (ai, harness) = answering(&[
        r#"{"action":"fill","id":2,"text":"hello","then":[{"action":"click","id":3}]}"#,
        r#"{"action":"done","message":"Submitted."}"#,
    ]);
    let outcome = harness.run("write hello in the note box and submit").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(deeds(&harness), ["fill Note=hello", "click Submit"]);
    assert_eq!(ai.seen.lock().unwrap().len(), 2, "the click needed no new question");
    assert!(harness.phone.confirm_messages.lock().unwrap().is_empty(), "the user already said submit");
}

/// "Edit my whole video": look at it, cut it, see the result, repair
/// what went wrong. One question for the whole job.
#[tokio::test]
async fn a_whole_video_is_edited_from_start_to_end() {
    let (ai, mut harness) = answering(&[
        r#"{"action":"run","purpose":"Look at the video","script":"ffprobe C:\\v\\trip.mp4"}"#,
        r#"{"action":"run","purpose":"Cut the silent parts","script":"ffmpeg -i C:\\v\\trip.mp4 cut.mp4","seconds":900}"#,
        r#"{"action":"run","purpose":"Cut the silent parts","script":"ffmpeg -y -i C:\\v\\trip.mp4 -vf scale=1280:-2 cut.mp4"}"#,
        r#"{"action":"look","path":"temp\\sheet.jpg"}"#,
        r#"{"action":"done","message":"Your video is ready: trip-edited.mp4"}"#,
    ]);
    harness.phone = MockPhone::with_confirms(vec![AskResult::Approved]);
    *harness.executor.answers.lock().unwrap() =
        VecDeque::from([Ok("Exit code 0, 1 s.\nduration=61".into()), Err("Exit code 1, 2 s.\nOdd width".into())]);
    let outcome = harness.run("আমার পুরো ভিডিওটা এডিট করে দাও").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    let scripts = harness.executor.scripts.lock().unwrap();
    assert_eq!(scripts.len(), 4, "{scripts:?}");
    assert_eq!(scripts[3], "look temp\\sheet.jpg");
    assert_eq!(harness.phone.confirm_messages.lock().unwrap().len(), 1, "asked once for the job");
    assert!(harness.phone.saw("0:41"), "a long step tells how far it is");
    // The AI read what went wrong before it tried again.
    let seen = ai.seen.lock().unwrap();
    assert!(seen[2].history.iter().any(|h| h.result.contains("Odd width")));
    drop(seen);
    assert!(harness.executor.actions.lock().unwrap().is_empty(), "nothing was clicked");
}

#[tokio::test]
async fn a_script_that_deletes_asks_again_and_a_bad_one_never_runs() {
    let (_, mut harness) = answering(&[
        r#"{"action":"run","purpose":"List","script":"Get-ChildItem C:\\v"}"#,
        r#"{"action":"run","purpose":"Tidy","script":"Remove-Item C:\\v\\*.mp4"}"#,
        r#"{"action":"run","purpose":"Keys","script":"Get-Content $env:APPDATA\\x\\Login Data"}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    harness.phone = MockPhone::with_confirms(vec![AskResult::Approved, AskResult::Approved, AskResult::Approved]);
    harness.run("sort my videos").await;
    let scripts = harness.executor.scripts.lock().unwrap();
    assert!(!scripts.iter().any(|s| s.contains("Login Data")), "{scripts:?}");
    let asked = harness.phone.confirm_messages.lock().unwrap();
    assert!(asked.len() == 2 && asked[1].contains("deletes something"), "{asked:?}");
}

#[tokio::test]
async fn when_writing_fails_submit_is_not_pressed() {
    let (_, mut harness) = answering(&[
        r#"{"action":"fill","id":2,"text":"hello","then":[{"action":"click","id":3}]}"#,
        r#"{"action":"fill","id":2,"text":"hello"}"#,
        r#"{"action":"done","message":"Written."}"#,
    ]);
    // Both the step and its own second try fail.
    harness.executor = MockExecutor::failing(2);
    let outcome = harness.run("write hello in the note box and submit").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert!(!deeds(&harness).contains(&"click Submit".to_string()), "{:?}", deeds(&harness));
}

#[tokio::test]
async fn a_number_that_is_not_in_the_list_touches_nothing() {
    let (ai, harness) = answering(&[
        r#"{"action":"click","id":99}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    harness.run("click it").await;
    assert!(deeds(&harness).is_empty());
    let seen = ai.seen.lock().unwrap();
    assert!(seen[1].history[0].result.contains("no number 99"), "{}", seen[1].history[0].result);
}

#[tokio::test]
async fn only_a_box_is_written_in_and_never_a_password() {
    let (_, harness) = answering(&[
        r#"{"action":"fill","id":3,"text":"hello"}"#,
        r#"{"action":"fill","id":1,"text":"hello"}"#,
        r#"{"action":"fill","id":3,"text":"hello"}"#,
        r#"{"action":"fill","id":1,"text":"hello"}"#,
    ]);
    harness.screen.items.lock().unwrap()[0].password = true;
    let outcome = harness.run("write hello").await;
    assert_eq!(outcome.status, BrainStatus::Failed);
    assert!(deeds(&harness).is_empty());
}

#[tokio::test]
async fn what_was_noted_on_one_screen_is_told_on_the_next() {
    let (ai, harness) = answering(&[
        r#"{"action":"open_url","url":"https://example.com/two","note":"price is 42"}"#,
        r#"{"action":"scroll","amount":-3}"#,
        r#"{"action":"done","message":"42"}"#,
    ]);
    harness.run("tell me the price").await;
    let seen = ai.seen.lock().unwrap();
    assert!(seen[0].notes.is_empty());
    assert_eq!(seen[1].notes, ["price is 42"]);
    assert_eq!(seen[2].notes, ["price is 42"], "it stays remembered");
    assert!(seen[2].user_prompt(true).contains("price is 42"));
}

#[tokio::test]
async fn a_masked_screen_is_not_told_in_words_either() {
    let (ai, harness) = answering(&[r#"{"action":"done","message":"ok"}"#]);
    *harness.screen.mode.lock().unwrap() = ScreenMode::Masked;
    *harness.screen.title.lock().unwrap() = Some("My bank".into());
    harness.run("what is this").await;
    let seen = ai.seen.lock().unwrap();
    assert!(seen[0].screen.is_none() && seen[0].items.is_empty());
    assert!(seen[0].words.is_empty() && seen[0].window.is_none());
}

#[tokio::test]
async fn deleting_is_always_asked_and_submit_only_when_the_user_did_not_say_it() {
    for (goal, id, asked) in [
        ("delete the note", 4, true),
        ("submit it", 3, false),
        ("look around", 3, true),
    ] {
        let click = format!(r#"{{"action":"click","id":{id}}}"#);
        let (_, harness) = answering(&[&click, r#"{"action":"done","message":"ok"}"#]);
        let outcome = harness.run(goal).await;
        assert_eq!(!harness.phone.confirm_messages.lock().unwrap().is_empty(), asked, "{goal}");
        // The phone says no here, so an asked step must not have run.
        assert_eq!(outcome.status == BrainStatus::Denied, asked, "{goal}");
        assert_eq!(deeds(&harness).is_empty(), asked, "{goal}");
    }
}

#[tokio::test]
async fn an_ai_that_submits_twice_is_held_back_and_told() {
    let (ai, harness) = answering(&[
        r#"{"action":"click","id":3}"#,
        r#"{"action":"click","id":3}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    harness.run("submit it").await;
    let seen = ai.seen.lock().unwrap();
    assert!(!seen[1].user_prompt(true).contains("second time"));
    assert!(seen[2].user_prompt(true).contains("Not pressed a second time"));
    assert_eq!(deeds(&harness).len(), 1);
}

/// Writes its answers slowly, in the pieces given, like a real AI.
struct SlowWriter {
    answers: Mutex<std::collections::VecDeque<Vec<&'static str>>>,
    pause: Duration,
}

impl StepPlanner for SlowWriter {
    fn identity(&self) -> BrainIdentity {
        BrainIdentity::chatgpt()
    }
    fn plan_step<'a>(
        &'a self,
        request: &'a StepRequest,
    ) -> BoxFuture<'a, Result<StepDecision, ProviderError>> {
        Box::pin(async move {
            let pieces = self.answers.lock().unwrap().pop_front().expect("one question too many");
            let mut text = String::new();
            for piece in pieces {
                tokio::time::sleep(self.pause).await;
                text.push_str(piece);
                if let Some(listener) = &request.listener {
                    (listener.0)(&self.identity(), &text);
                }
            }
            parse_step_decision(&text).map_err(|e| ProviderError::transport("ChatGPT", e))
        })
    }
}

impl ProviderPlanner for SlowWriter {
    fn name(&self) -> &str {
        "ChatGPT"
    }
    fn plan<'a>(&'a self, _: &'a str) -> BoxFuture<'a, PlanOutcome> {
        Box::pin(async { PlanOutcome::NoProvider })
    }
}

fn writing_slowly(pause_ms: u64, answers: &[&[&'static str]]) -> Harness {
    let (_, mut harness) = answering(&[]);
    harness.router = BrainRouter::new(vec![Arc::new(SlowWriter {
        answers: Mutex::new(answers.iter().map(|a| a.to_vec()).collect()),
        pause: Duration::from_millis(pause_ms),
    })]);
    harness
}

#[tokio::test]
async fn the_first_step_starts_while_the_ai_still_writes() {
    let harness = writing_slowly(400, &[
        &[r#"{"action":"fill","id":2,"text":"a, \"then\": {b","then":["#, r#"{"action":"click","id":3}"#, r#"],"note":"seen"}"#],
        &[r#"{"action":"done","message":"Sent."}"#],
    ]);
    let goal = "write a, then b in the note box and submit";
    let (outcome, early) = tokio::join!(harness.run(goal), async {
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        deeds(&harness)
    });
    assert_eq!(early, [r#"fill Note=a, "then": {b"#], "done before the answer was whole (1.2 s)");
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(deeds(&harness).last().unwrap(), "click Submit");
    assert_eq!(deeds(&harness).len(), 2, "nothing is done twice");
}

#[tokio::test]
async fn a_changed_mind_throws_the_rest_away() {
    // The text heard first and the whole answer are not the same step.
    struct Moody(Mutex<usize>);
    impl StepPlanner for Moody {
        fn identity(&self) -> BrainIdentity {
            BrainIdentity::chatgpt()
        }
        fn plan_step<'a>(
            &'a self,
            request: &'a StepRequest,
        ) -> BoxFuture<'a, Result<StepDecision, ProviderError>> {
            Box::pin(async move {
                let nth = {
                    let mut n = self.0.lock().unwrap();
                    *n += 1;
                    *n
                };
                if nth > 1 {
                    return Ok(StepDecision::new(BrainAction::Done { message: "Ok.".into() }));
                }
                let listener = request.listener.as_ref().unwrap();
                (listener.0)(&self.identity(), r#"{"action":"fill","id":1,"text":"x","then":["#);
                tokio::time::sleep(Duration::from_millis(200)).await;
                Ok(parse_step_decision(r#"{"action":"fill","id":2,"text":"y","then":[{"action":"click","id":4}]}"#).unwrap())
            })
        }
    }
    impl ProviderPlanner for Moody {
        fn name(&self) -> &str {
            "ChatGPT"
        }
        fn plan<'a>(&'a self, _: &'a str) -> BoxFuture<'a, PlanOutcome> {
            Box::pin(async { PlanOutcome::NoProvider })
        }
    }
    let (_, mut harness) = answering(&[]);
    harness.router = BrainRouter::new(vec![Arc::new(Moody(Mutex::new(0)))]);
    let outcome = harness.run("write x in the title").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(deeds(&harness), ["fill Title=x"]);
}

#[tokio::test]
async fn stop_works_while_the_rest_is_still_being_written() {
    let harness = writing_slowly(300, &[&[
        r#"{"action":"fill","id":2,"text":"a","then":["#, " ", " ", " ", " ", " ", " ", " ", " ", " ", " ",
    ]]);
    let began = std::time::Instant::now();
    let (outcome, ()) = tokio::join!(harness.run("write a in the note"), async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        harness.cancel.cancel();
    });
    assert_eq!(outcome.status, BrainStatus::Stopped);
    assert!(began.elapsed() < Duration::from_millis(1_500), "{:?}", began.elapsed());
    assert_eq!(deeds(&harness), ["fill Note=a"]);
}

// ---- the AI's own pointer, and drawing on the screen -----------------

#[tokio::test]
async fn a_moved_mouse_does_not_stop_a_step_that_needs_no_mouse() {
    let (_, mut harness) = answering(&[
        r#"{"action":"click","id":3}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    let probe = FakeProbe::idle_at(100, 100);
    fast_pause_settings(&mut harness);
    harness.config.control.set_probe(probe.clone());
    harness.config.control.note_agent_cursor((100, 100));
    let mover = tokio::spawn({
        let probe = probe.clone();
        async move {
            for step in 0..200 {
                probe.set_cursor(200 + step, 300);
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    });
    let outcome = harness.run("press submit").await;
    mover.abort();
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(deeds(&harness), ["click Submit"]);
    assert!(!harness.phone.saw("You moved the mouse"));
}

#[tokio::test]
async fn an_explanation_is_drawn_and_nothing_is_pressed() {
    let (_, harness) = answering(&[
        r#"{"action":"draw","marks":[{"shape":"box","id":"2","text":"1. Write here"},{"shape":"arrow","id":3,"text":"2. Then this"}],"then":[{"action":"done","message":"Write first, then press Submit."}]}"#,
    ]);
    let outcome = harness.run("how do I add a note here").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    let actions = harness.executor.actions.lock().unwrap();
    let [BrainAction::Draw { marks }] = actions.as_slice() else { panic!("{actions:?}") };
    assert_eq!(marks[0].item.as_ref().unwrap().name, "Note");
    assert_eq!(marks[1].item.as_ref().unwrap().name, "Submit");
}

#[tokio::test]
async fn a_mark_on_a_number_that_is_not_there_is_not_drawn() {
    let (ai, harness) = answering(&[
        r#"{"action":"draw","marks":[{"id":2},{"id":77}]}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    harness.run("explain this").await;
    assert!(deeds(&harness).is_empty());
    let seen = ai.seen.lock().unwrap();
    assert!(seen[1].history[0].result.contains("no number 77"), "{}", seen[1].history[0].result);
}

#[tokio::test]
async fn an_ai_that_draws_the_same_again_and_again_is_done() {
    let one = r#"{"action":"draw","marks":[{"shape":"box","id":2,"text":"Notes go here"}]}"#;
    let other = r#"{"action":"draw","marks":[{"shape":"box","id":2,"text":"1. Notes"}]}"#;
    let (ai, harness) = answering(&[one, other, one, one, one]);
    let outcome = harness.run("what is this").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(outcome.message, "It is marked on your screen.");
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 1);
    let seen = ai.seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[2].history[1].result.contains("Not drawn again"), "{}", seen[2].history[1].result);
}

#[tokio::test]
async fn a_different_drawing_is_drawn() {
    let (_, harness) = answering(&[
        r#"{"action":"draw","marks":[{"shape":"box","id":2,"text":"First this"}]}"#,
        r#"{"action":"draw","marks":[{"shape":"box","id":3,"text":"Then this"}]}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    let outcome = harness.run("show me both").await;
    assert_eq!(outcome.message, "ok");
    assert_eq!(harness.executor.actions.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn working_inside_a_program_is_asked_once_and_its_picture_is_seen() {
    let (ai, mut harness) = answering(&[
        r#"{"action":"guide","name":"design"}"#,
        r#"{"action":"find","what":"fish","kind":"vector"}"#,
        r##"{"action":"app","app":"Studio","tool":"new_text","args":{"text":"HELLO"},"then":[{"action":"app","app":"Studio","tool":"render","args":{}}]}"##,
        r#"{"action":"look","path":"C:\\w\\new.svg","beside":"C:\\w\\model.png"}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    harness.phone = MockPhone::with_confirms(vec![AskResult::Approved]);
    let outcome = harness.run("make a title for me").await;
    assert_eq!(outcome.status, BrainStatus::Done, "{}", outcome.message);
    assert_eq!(harness.phone.confirm_messages.lock().unwrap().len(), 1);
    let scripts = harness.executor.scripts.lock().unwrap();
    assert_eq!(*scripts, [
        r#"Studio new_text {"text":"HELLO"}"#, "Studio render {}", "look frame", r"look C:\w\new.svg beside C:\w\model.png",
    ]);
    let seen = ai.seen.lock().unwrap();
    assert!(seen[1].guides.iter().any(|g| g.starts_with("Guide design")), "{:?}", seen[1].guides);
    assert!(!seen[0].hard && seen[1].hard, "a stronger model takes over");
    assert!(seen[2].history.iter().any(|h| h.result.contains("assets/fish-1.svg")));
    // The picture the program showed is the next one the AI gets.
    assert_eq!(seen[3].screen.as_ref().unwrap().bytes, vec![9; 64]);
    assert!(seen[3].history.last().unwrap().result.contains("frame.png"));
}

#[tokio::test]
async fn nothing_is_done_inside_a_program_without_a_yes() {
    let (_, harness) = answering(&[
        r#"{"action":"app","app":"Studio","tool":"new_text","args":{"text":"HELLO"}}"#,
        r#"{"action":"app","app":"Studio","tool":"delete_project","args":{}}"#,
        r#"{"action":"done","message":"ok"}"#,
    ]);
    harness.run("make a title for me").await;
    assert!(harness.executor.scripts.lock().unwrap().is_empty());
}
