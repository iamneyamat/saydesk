//! The checking system: a PC made of one picture. What the mouse draws
//! appears in that picture, so these tests see what a person would see.
//! Each test is a mistake the owner met on the real PC.

use agent_core::action_log::ActionLog;
use agent_core::dispatcher::Dispatcher;
use agent_core::elements::Found;
use agent_core::masking::{CapturePrivacy, MaskToggle};
use agent_core::platform::{BoxFuture, CancelToken, Capture, Platform};
use agent_core::protocol::{CmdError, CmdResult, HandlerOutput, PcState};
use agent_core::routines::RoutineStore;
use image::{GrayImage, ImageFormat, Luma};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};

const CANVAS: (i64, i64, i64, i64) = (100, 100, 800, 600);

struct PaintPc {
    screen: Mutex<GrayImage>,
    /// False: the mouse moves but leaves no mark (the wrong tool is chosen).
    pen_works: bool,
    drawn: Mutex<Vec<(i64, i64)>>,
    clicks: Mutex<Vec<(i64, i64)>>,
    pressed: Mutex<Vec<String>>,
}

impl PaintPc {
    fn new(pen_works: bool) -> Arc<Self> {
        Arc::new(Self {
            screen: Mutex::new(GrayImage::from_pixel(1600, 900, Luma([255]))),
            pen_works,
            drawn: Mutex::default(),
            clicks: Mutex::default(),
            pressed: Mutex::default(),
        })
    }

    fn mark(&self, x: i64, y: i64) {
        let mut screen = self.screen.lock().unwrap();
        for dy in -2..=2 {
            for dx in -2..=2 {
                let (px, py) = (x + dx, y + dy);
                if (0..1600).contains(&px) && (0..900).contains(&py) {
                    screen.put_pixel(px as u32, py as u32, Luma([0]));
                }
            }
        }
    }
}

impl Platform for PaintPc {
    fn execute<'a>(&'a self, command: &'a str, params: &'a Map<String, Value>, _: CancelToken) -> BoxFuture<'a, CmdResult> {
        Box::pin(async move {
            if command == "mouse_click" {
                let at = |k: &str| params.get(k).and_then(Value::as_i64).unwrap_or(0);
                self.clicks.lock().unwrap().push((at("x"), at("y")));
            }
            Ok(HandlerOutput::msg("done"))
        })
    }
    fn pc_state(&self) -> PcState {
        PcState::Awake
    }
    fn virtual_screen(&self) -> (i64, i64, i64, i64) {
        (0, 0, 1600, 900)
    }
    fn capture<'a>(
        &'a self, _: &'a str, _: &'a str, _: u8, _: u32, _: &'a CapturePrivacy,
    ) -> BoxFuture<'a, Result<Capture, CmdError>> {
        Box::pin(async move {
            let mut bytes = std::io::Cursor::new(Vec::new());
            self.screen.lock().unwrap().write_to(&mut bytes, ImageFormat::Png).unwrap();
            Ok(Capture {
                bytes: bytes.into_inner(),
                format: "png".into(),
                width: 1600,
                height: 900,
                masked: false,
                mask_reason: None,
            })
        })
    }
    fn front_window(&self) -> Option<(i64, String)> {
        Some((1, "mspaint.exe".into()))
    }
    fn find_element<'a>(&'a self, target: &'a str, _: Option<(i64, i64)>) -> BoxFuture<'a, Option<Found>> {
        Box::pin(async move {
            self.pressed.lock().unwrap().push(target.to_string());
            Some(Found { x: 20, y: 20, name: target.to_string(), button: true })
        })
    }
    fn canvas<'a>(&'a self) -> BoxFuture<'a, Option<((i64, i64, i64, i64), bool)>> {
        Box::pin(async { Some((CANVAS, true)) })
    }
    fn draw_strokes<'a>(&'a self, strokes: &'a [Vec<(i64, i64)>], _: CancelToken) -> BoxFuture<'a, Result<(), CmdError>> {
        Box::pin(async move {
            for line in strokes {
                for pair in line.windows(2) {
                    let steps = (pair[1].0 - pair[0].0).abs().max((pair[1].1 - pair[0].1).abs()).max(1);
                    for i in 0..=steps {
                        let x = pair[0].0 + (pair[1].0 - pair[0].0) * i / steps;
                        let y = pair[0].1 + (pair[1].1 - pair[0].1) * i / steps;
                        self.drawn.lock().unwrap().push((x, y));
                        if self.pen_works {
                            self.mark(x, y);
                        }
                    }
                }
            }
            Ok(())
        })
    }
}

async fn run(pc: Arc<PaintPc>, command: &str, params: Value) -> agent_core::protocol::CommandResult {
    let dir = std::env::temp_dir().join(format!("saydesk-checks-{}", agent_core::protocol::short_id()));
    let dispatcher = Dispatcher::new(
        pc,
        Arc::new(RoutineStore::new(dir.join("history.json"))),
        Arc::new(ActionLog::new(dir.join("logs"))),
        None,
        Arc::new(MaskToggle::new(dir.join("config.json"))),
    );
    dispatcher.execute_structured(command, params.as_object().unwrap().clone(), "voice").await
}

/// "সে ওভারলে করে ফেলে বারবার": a second drawing lay on the first one.
#[tokio::test]
async fn a_second_drawing_does_not_lie_on_the_first() {
    let pc = PaintPc::new(true);
    // Something already fills the left half of the canvas.
    for x in (150..430).step_by(3) {
        for y in (150..650).step_by(3) {
            pc.mark(x, y);
        }
    }
    let r = run(pc.clone(), "draw_picture", json!({"what": "cat", "where": "paint"})).await;
    assert!(r.ok, "{}", r.message);
    let drawn = pc.drawn.lock().unwrap();
    assert!(!drawn.is_empty());
    let left_most = drawn.iter().map(|p| p.0).min().unwrap();
    assert!(left_most > 430, "drawn over the old picture: x = {left_most}");
}

/// Adding to the picture on purpose still goes on top.
#[tokio::test]
async fn on_top_is_still_possible_when_asked() {
    let pc = PaintPc::new(true);
    for x in (150..430).step_by(3) {
        for y in (150..650).step_by(3) {
            pc.mark(x, y);
        }
    }
    let r = run(pc.clone(), "draw_picture", json!({"what": "cat", "where": "paint", "on_top": true})).await;
    assert!(r.ok, "{}", r.message);
    assert!(pc.drawn.lock().unwrap().iter().any(|p| p.0 < 430));
}

/// "রং করে দেওয়া পারে না": fill colours were thrown away.
#[tokio::test]
async fn closed_shapes_are_coloured_with_the_bucket() {
    let pc = PaintPc::new(true);
    let svg = r#"<circle cx="500" cy="500" r="400" fill="orange"/><circle cx="500" cy="500" r="100" fill="blue"/>"#;
    let r = run(pc.clone(), "draw_picture", json!({"what": "sun", "where": "paint", "svg": svg})).await;
    assert!(r.ok, "{}", r.message);
    assert!(r.message.contains("Coloured 2"), "{}", r.message);
    let pressed = pc.pressed.lock().unwrap();
    for name in ["Fill with color", "Orange", "Indigo"] {
        assert!(pressed.iter().any(|p| p == name), "{name} not pressed: {pressed:?}");
    }
    let clicks = pc.clicks.lock().unwrap();
    let inside_canvas = clicks.iter().filter(|(x, y)| *x >= 100 && *y >= 100).count();
    assert_eq!(inside_canvas, 2, "one bucket drop in each shape: {clicks:?}");
}

/// "Done" was said although nothing appeared.
#[tokio::test]
async fn a_drawing_that_left_no_mark_is_not_called_done() {
    let r = run(PaintPc::new(false), "draw_picture", json!({"what": "cat", "where": "paint"})).await;
    assert!(!r.ok, "{}", r.message);
    assert_eq!(r.error.as_deref(), Some("not_drawn"));
}

/// A click that did nothing was reported as "Clicked".
#[tokio::test]
async fn a_click_that_changed_nothing_says_so() {
    let r = run(PaintPc::new(true), "vision_click", json!({"target": "Ghost", "x": 500, "y": 500})).await;
    assert!(r.message.contains("nothing on the screen changed"), "{}", r.message);
}
