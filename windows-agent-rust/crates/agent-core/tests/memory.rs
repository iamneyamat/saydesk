//! What the user did before, from the sentence to the next offer: the
//! whole way through the dispatcher and the step loop, with a scripted
//! AI and a PC that only writes down what it was told.

use agent_core::action_log::ActionLog;
use agent_core::brain::*;
use agent_core::dispatcher::{Dispatcher, PlanOutcome, ProviderError, ProviderPlanner};
use agent_core::masking::MaskToggle;
use agent_core::platform::{BoxFuture, CancelToken, Capture, Platform};
use agent_core::protocol::{CmdError, CmdResult, CommandRequest, CommandResult, HandlerOutput, PcState};
use agent_core::routines::RoutineStore;
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct NotedPc {
    calls: Mutex<Vec<(String, Map<String, Value>)>>,
}

impl Platform for NotedPc {
    fn execute<'a>(&'a self, command: &'a str, params: &'a Map<String, Value>, _: CancelToken) -> BoxFuture<'a, CmdResult> {
        let mut calls = self.calls.lock().unwrap();
        calls.push((command.to_string(), params.clone()));
        // Every twelfth step goes wrong once, as on a real PC.
        let wrong = command != "open_app" && calls.len() % 12 == 0;
        Box::pin(async move {
            match wrong {
                true => Err(CmdError::new("failed", "The page did not answer.")),
                false => Ok(HandlerOutput::msg("done")),
            }
        })
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn capture<'a>(
        &'a self, _: &'a str, _: &'a str, _: u8, _: u32, _: &agent_core::masking::CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async { Err(CmdError::new("no_capture", "no screen here")) })
    }
}

/// Answers from a list and keeps what it was told about earlier jobs.
#[derive(Default)]
struct Script {
    answers: Mutex<VecDeque<StepDecision>>,
    asked: Mutex<Vec<(String, Vec<String>)>>,
}

impl Script {
    fn then(&self, answers: Vec<StepDecision>) {
        self.answers.lock().unwrap().extend(answers);
    }
}

impl ProviderPlanner for Script {
    fn name(&self) -> &str {
        "Script"
    }
    fn plan<'a>(&'a self, _: &'a str) -> BoxFuture<'a, PlanOutcome> {
        Box::pin(async { PlanOutcome::Cannot { message: "no".into() } })
    }
}

impl StepPlanner for Script {
    fn identity(&self) -> BrainIdentity {
        BrainIdentity { local: true, ..BrainIdentity::chatgpt() }
    }
    fn is_connected(&self) -> bool {
        true
    }
    fn plan_step<'a>(&'a self, request: &'a StepRequest) -> BoxFuture<'a, Result<StepDecision, ProviderError>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push((request.goal.clone(), request.memory.clone()));
            let next = self.answers.lock().unwrap().pop_front();
            next.ok_or_else(|| ProviderError::transport("Script", "nothing left to say"))
        })
    }
}

fn step(action: BrainAction) -> StepDecision {
    StepDecision::new(action)
}
fn open(name: &str) -> StepDecision {
    step(BrainAction::OpenApp { name: name.into() })
}
fn done(message: &str, next: &[&str]) -> StepDecision {
    StepDecision {
        next: next.iter().map(|n| n.to_string()).collect(),
        ..step(BrainAction::Done { message: message.into() })
    }
}

fn pc() -> (Arc<NotedPc>, Arc<Script>, Arc<Dispatcher>) {
    let dir = std::env::temp_dir().join(format!("saydesk-next-{}", agent_core::protocol::short_id()));
    let (platform, script) = (Arc::new(NotedPc::default()), Arc::new(Script::default()));
    let dispatcher = Dispatcher::new(
        platform.clone(),
        Arc::new(RoutineStore::new(dir.join("history.json"))),
        Arc::new(ActionLog::new(dir.join("logs"))),
        None,
        Arc::new(MaskToggle::new(dir.join("config.json"))),
    );
    let config = BrainConfig { step_delay: Duration::ZERO, retry_delay: Duration::from_millis(1), ..BrainConfig::default() };
    dispatcher.set_brain(Some(BrainRuntime::new(
        BrainRouter::new(vec![script.clone()]),
        Arc::new(InMemoryRecipeStore::default()),
        config,
    )));
    (platform, script, dispatcher)
}

async fn say(dispatcher: &Dispatcher, text: &str, source: &str) -> CommandResult {
    dispatcher.execute(CommandRequest::new_text(text), source).await
}

#[tokio::test]
async fn yes_does_what_the_ai_offered() {
    let (platform, script, dispatcher) = pc();
    script.then(vec![open("Paint"), done("The cat is ready.", &["Make the cat orange", "Delete every file"])]);
    let made = say(&dispatcher, "please prepare a nice little cat portrait for grandma", "desk-type").await;
    assert!(made.ok, "{}", made.message);
    assert_eq!(made.data.as_ref().unwrap()["next"], serde_json::json!(["Make the cat orange"]), "nothing dangerous");
    assert_eq!(dispatcher.memory().offers(), ["Make the cat orange"]);

    script.then(vec![open("Paint"), done("Orange now.", &[])]);
    let next = say(&dispatcher, "হ্যাঁ, করে দাও", "desk-voice").await;
    assert!(next.ok, "{}", next.message);
    let asked = script.asked.lock().unwrap();
    let (goal, memory) = asked.last().unwrap();
    assert_eq!(goal, "Make the cat orange");
    assert!(memory.iter().any(|m| m.contains("cat portrait") && m.contains("The cat is ready.")), "{memory:?}");
    assert_eq!(platform.calls.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_habit_is_offered_without_any_ai() {
    let (_, script, dispatcher) = pc();
    for _ in 0..2 {
        assert!(say(&dispatcher, "open notepad", "phone").await.ok);
        assert!(say(&dispatcher, "open calculator", "phone").await.ok);
    }
    let third = say(&dispatcher, "open notepad", "phone").await;
    assert!(third.message.ends_with("Next? Say \"yes\": open calculator"), "{}", third.message);
    let no = say(&dispatcher, "না", "phone").await;
    assert_eq!((no.ok, no.message.as_str()), (true, "OK."));
    assert!(script.asked.lock().unwrap().is_empty(), "the AI was not needed");
}

#[tokio::test]
async fn switched_off_nothing_is_remembered() {
    let (_, _, dispatcher) = pc();
    dispatcher.set_private_mode(true);
    say(&dispatcher, "open notepad", "phone").await;
    assert!(dispatcher.memory().is_empty(), "private mode");
    dispatcher.set_private_mode(false);
    let mut settings = agent_core::config::AgentConfig::default();
    settings.extra.insert("keepTimeline".into(), false.into());
    dispatcher.sync_settings_from_config(&settings);
    say(&dispatcher, "open notepad", "phone").await;
    assert!(dispatcher.memory().is_empty(), "switched off");
}

#[tokio::test]
async fn a_job_of_sixty_steps_ends_and_is_known_to_the_next_one() {
    let (platform, script, dispatcher) = pc();
    let shops = ["Rice", "Oil", "Salt", "Sugar", "Tea", "Milk"];
    let mut way = vec![open("Notepad")];
    for part in 0..59 {
        way.push(match part % 3 {
            0 => step(BrainAction::OpenUrl { url: format!("https://shop{part}.example/price") }),
            1 => step(BrainAction::KeyPress { keys: "ctrl+c".into() }),
            _ => step(BrainAction::TypeText { text: format!("{} {part}", shops[part % shops.len()]) }),
        });
    }
    way.push(done("All prices are in the note.", &["Send the note to my phone"]));
    script.then(way);
    let goal = "collect the price of everything on my shopping list from twenty shops and write it all in one note";
    let long = say(&dispatcher, goal, "desk-type").await;
    assert!(long.ok, "{}", long.message);
    assert_eq!(platform.calls.lock().unwrap().len(), 60, "every step was done, also after the ones that failed");
    assert_eq!(dispatcher.memory().offers(), ["Send the note to my phone"]);

    script.then(vec![done("It is the third line.", &[])]);
    say(&dispatcher, "tell me which line of it has the salt price in a word", "desk-type").await;
    let asked = script.asked.lock().unwrap();
    let told = asked.last().unwrap().1.join("\n");
    assert!(told.contains("shopping list") && told.contains("All prices are in the note"), "{told}");
    assert!(!told.contains("this way before"), "a way with failures is no example: {told}");
}
