//! What the AI draws over the screen to explain something: boxes,
//! circles, arrows and short words (`agent_core::marks`).
//!
//! Two windows, shown once outside every screen and later only moved,
//! as in pointer.rs. One is as large as the display and lets every
//! click through. The other is a small button that takes the drawing
//! away. The drawing also goes by itself when the app below it moves or
//! another one comes to the front: it would point at the wrong things.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use agent_core::marks::{Placed, Shape};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::pointer::{self, AWAY};
use crate::{DrawMark, DrawingChip, DrawingOverlay};

/// Nobody took it away.
const LONGEST: Duration = Duration::from_secs(180);
const LABEL_HEIGHT: f32 = 34.0;

struct Drawing {
    overlay: DrawingOverlay,
    chip: DrawingChip,
    watch: slint::Timer,
    /// Draws a picture line after line, as a hand does.
    pen: slint::Timer,
    open: bool,
}

thread_local! {
    static DRAWING: RefCell<Option<Rc<RefCell<Drawing>>>> = const { RefCell::new(None) };
}

fn current() -> Option<Rc<RefCell<Drawing>>> {
    DRAWING.with(|d| d.borrow().clone())
}

/// Call once, on the window thread.
pub fn attach() {
    let (Ok(overlay), Ok(chip)) = (DrawingOverlay::new(), DrawingChip::new()) else { return };
    overlay.window().set_size(slint::PhysicalSize::new(8, 8));
    crate::language::teach(&chip.global::<crate::Words>());
    chip.on_clear(clear);
    pointer::prepare(&overlay, false);
    pointer::prepare(&chip, true);
    let (watch, pen) = Default::default();
    let drawing = Drawing { overlay, chip, watch, pen, open: false };
    DRAWING.with(|d| *d.borrow_mut() = Some(Rc::new(RefCell::new(drawing))));
}

/// Draw these instead of what was there. None = take it away.
pub fn show(marks: &[Placed], screen: (i64, i64, i64, i64)) {
    clear();
    if marks.is_empty() {
        return;
    }
    let Some(drawing) = current() else { return };
    let mut drawing = drawing.borrow_mut();
    let scale = drawing.overlay.window().scale_factor().max(0.5);
    let (picture, marks): (Vec<Placed>, Vec<Placed>) =
        marks.iter().cloned().partition(|m| m.shape == Shape::Sketch);
    let rows = Rc::new(VecModel::from(lay_out(&marks, screen, scale)));
    drawing.overlay.set_marks(ModelRc::from(rows.clone()));
    if !picture.is_empty() {
        let mut left = picture.into_iter();
        // A large picture is not slower to watch than a small one.
        let at_once = left.len() / 60 + 1;
        drawing.pen.start(slint::TimerMode::Repeated, Duration::from_millis(45), move || {
            for _ in 0..at_once {
                let Some(line) = left.next() else {
                    // Not from inside its own borrow: the next tick may
                    // come while the drawing is being taken away.
                    if let Some(drawing) = current() {
                        if let Ok(drawing) = drawing.try_borrow() {
                            drawing.pen.stop();
                        }
                    }
                    return;
                };
                add_line(&rows, &line, screen, scale);
            }
        });
    }
    let window = drawing.overlay.window();
    window.set_size(slint::PhysicalSize::new(screen.2 as u32, screen.3 as u32));
    pointer::move_to(window, screen.0 as i32, screen.1 as i32);
    pointer::on_top(window, false);
    // Low in the middle, above the captions.
    let chip = drawing.chip.window();
    let (left, top, width, height) = pointer::work_area();
    pointer::move_to(
        chip,
        left + (width - (168.0 * scale) as i32) / 2,
        top + height - (72.0 * scale) as i32,
    );
    pointer::on_top(chip, true);
    drawing.open = true;
    let (began, below) = (std::time::Instant::now(), pointer::window_below());
    let mut moved = 0;
    drawing.watch.start(slint::TimerMode::Repeated, Duration::from_millis(400), move || {
        // Twice in a row, so a menu that flashes by does no harm.
        moved = if pointer::window_below() == below { 0 } else { moved + 1 };
        if moved >= 2 || began.elapsed() > LONGEST {
            clear();
        }
    });
}

/// Is something drawn now? Esc takes it away first.
pub fn clear_if_open() -> bool {
    let open = current().is_some_and(|d| d.borrow().open);
    if open {
        clear();
    }
    open
}

pub fn clear() {
    let Some(drawing) = current() else { return };
    let Ok(mut drawing) = drawing.try_borrow_mut() else { return };
    drawing.watch.stop();
    drawing.pen.stop();
    if !std::mem::take(&mut drawing.open) {
        return;
    }
    drawing.overlay.set_marks(ModelRc::default());
    for window in [drawing.overlay.window(), drawing.chip.window()] {
        pointer::move_to(window, AWAY, AWAY);
    }
    // A picture as large as the screen is not kept for nothing.
    drawing.overlay.window().set_size(slint::PhysicalSize::new(8, 8));
}

/// One more line of a picture. Lines of one colour are one path, so the
/// window has a few things to paint and not hundreds.
fn add_line(rows: &VecModel<DrawMark>, line: &Placed, screen: (i64, i64, i64, i64), scale: f32) {
    let mut path = String::new();
    for (i, (x, y)) in line.line.iter().enumerate() {
        let (x, y) = ((x - screen.0) as f32 / scale, (y - screen.1) as f32 / scale);
        path.push_str(&format!("{} {x:.1} {y:.1} ", if i == 0 { "M" } else { "L" }));
    }
    let color = color_of(&line.color);
    let row = (0..rows.row_count())
        .find(|&i| rows.row_data(i).is_some_and(|m| m.shape == "sketch" && m.color == color));
    match row.and_then(|i| Some((i, rows.row_data(i)?))) {
        Some((i, mut mark)) => {
            mark.line = format!("{}{path}", mark.line).into();
            rows.set_row_data(i, mark);
        }
        None => rows.push(DrawMark {
            shape: "sketch".into(),
            line: path.into(),
            color,
            ..Default::default()
        }),
    }
}

/// "#rrggbb"; anything else is SayDesk's own colour.
fn color_of(hex: &str) -> slint::Color {
    let value = hex.strip_prefix('#').and_then(|h| u32::from_str_radix(h, 16).ok());
    slint::Color::from_argb_encoded(0xff00_0000 | value.unwrap_or(0x0e_7c_7a))
}

/// From pixels of the screen to places inside the window, with the
/// words beside each mark and not on top of each other.
fn lay_out(marks: &[Placed], screen: (i64, i64, i64, i64), scale: f32) -> Vec<DrawMark> {
    let at = |x: i64, y: i64| ((x - screen.0) as f32 / scale, (y - screen.1) as f32 / scale);
    let (width, height) = (screen.2 as f32 / scale, screen.3 as f32 / scale);
    let mut taken: Vec<(f32, f32, f32, f32)> = Vec::new();
    marks
        .iter()
        .map(|mark| {
            let (x, y) = at(mark.rect.0, mark.rect.1);
            let (w, h) = (mark.rect.2 as f32 / scale, mark.rect.3 as f32 / scale);
            let (long, tall) = label_size(&mark.text);
            let below = y + h + 8.0;
            let (mut text_x, mut text_y) = match (mark.shape, mark.arrow) {
                (Shape::Arrow, Some((from, to))) => {
                    let (fx, fy) = at(from.0, from.1);
                    let y = if from.1 >= to.1 { fy + 6.0 } else { fy - tall - 6.0 };
                    (fx - long / 2.0, y)
                }
                (Shape::Text, _) => (x - long / 2.0, y - tall / 2.0),
                _ if below + tall < height => (x, below),
                _ => (x, y - 8.0 - tall),
            };
            text_x = text_x.min(width - long - 8.0).max(8.0);
            text_y = text_y.min(height - tall - 8.0).max(8.0);
            if !mark.text.is_empty() {
                let hits = |y: f32, other: &(f32, f32, f32, f32)| {
                    text_x < other.0 + other.2
                        && other.0 < text_x + long
                        && y < other.1 + other.3
                        && other.1 < y + tall
                };
                while let Some(other) = taken.iter().find(|other| hits(text_y, other)) {
                    text_y = other.1 + other.3 + 4.0;
                }
                taken.push((text_x, text_y, long, tall));
            }
            let line = mark.arrow.map(|(from, to)| arrow(at(from.0, from.1), at(to.0, to.1)));
            DrawMark {
                shape: mark.shape.as_str().into(),
                x,
                y,
                width: w,
                height: h,
                line: line.unwrap_or_default().into(),
                text: mark.text.as_str().into(),
                text_x,
                text_y,
                color: Default::default(),
            }
        })
        .collect()
}

/// About how large the words will be drawn.
fn label_size(text: &str) -> (f32, f32) {
    let long = text.chars().count() as f32 * 8.5;
    let lines = (long / 296.0).ceil().max(1.0);
    (long.min(296.0) + 24.0, LABEL_HEIGHT + (lines - 1.0) * 20.0)
}

/// A line with a head, as path commands.
fn arrow(from: (f32, f32), to: (f32, f32)) -> String {
    let angle = (to.1 - from.1).atan2(to.0 - from.0);
    let side = |turn: f32| {
        let a = angle + std::f32::consts::PI + turn;
        (to.0 + 16.0 * a.cos(), to.1 + 16.0 * a.sin())
    };
    let (one, two) = (side(0.5), side(-0.5));
    format!(
        "M {:.1} {:.1} L {:.1} {:.1} M {:.1} {:.1} L {:.1} {:.1} L {:.1} {:.1}",
        from.0, from.1, to.0, to.1, one.0, one.1, to.0, to.1, two.0, two.1
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(rect: (i64, i64, i64, i64), text: &str) -> Placed {
        Placed { shape: Shape::Box, rect, text: text.into(), ..Default::default() }
    }

    #[test]
    fn a_picture_is_a_few_paths() {
        let rows = VecModel::default();
        let line = |color: &str| Placed {
            shape: Shape::Sketch,
            line: vec![(1920, 0), (2020, 50)],
            color: color.into(),
            ..Default::default()
        };
        for color in ["", "#ff0000", ""] {
            add_line(&rows, &line(color), SCREEN, 1.0);
        }
        assert_eq!(rows.row_count(), 2);
        assert_eq!(rows.row_data(0).unwrap().line, "M 0.0 0.0 L 100.0 50.0 M 0.0 0.0 L 100.0 50.0 ");
        assert_eq!(rows.row_data(1).unwrap().color, slint::Color::from_rgb_u8(255, 0, 0));
    }

    const SCREEN: (i64, i64, i64, i64) = (1920, 0, 1500, 900);

    #[test]
    fn places_are_inside_the_window_of_that_display() {
        let drawn = lay_out(&[boxed((2070, 150, 300, 60), "Save")], SCREEN, 1.5);
        assert_eq!((drawn[0].x, drawn[0].y), (100.0, 100.0));
        assert_eq!((drawn[0].width, drawn[0].height), (200.0, 40.0));
        assert_eq!((drawn[0].text_x, drawn[0].text_y), (100.0, 148.0));
    }

    #[test]
    fn words_stay_on_the_screen_and_apart() {
        let low = boxed((3390, 860, 30, 30), "Down here in the corner");
        let drawn = lay_out(&[low], SCREEN, 1.0);
        assert!(drawn[0].text_y < 860.0, "above the box");
        assert!(drawn[0].text_x + label_size("Down here in the corner").0 <= 1500.0);

        let same = [boxed((2000, 100, 90, 30), "1. First"), boxed((2010, 104, 90, 30), "2. Second")];
        let drawn = lay_out(&same, SCREEN, 1.0);
        assert!(drawn[1].text_y >= drawn[0].text_y + LABEL_HEIGHT);
    }

    #[test]
    fn an_arrow_has_its_head_at_the_end() {
        let line = arrow((0.0, 0.0), (100.0, 0.0));
        assert!(line.starts_with("M 0.0 0.0 L 100.0 0.0"), "{line}");
        assert!(line.contains("M 86.0 "), "the head goes back from the point: {line}");
    }
}
