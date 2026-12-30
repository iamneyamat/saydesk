//! Marks the AI draws over the screen to explain something: a box, a
//! circle, an arrow or a few words, on a thing from the list or on a
//! place. The app draws them (`agent-app/src/marks.rs`); here is what
//! may be drawn and where it goes.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::elements::ScreenItem;

/// More than this at once explains nothing.
pub const MOST_MARKS: usize = 12;
const LONGEST_TEXT: usize = 120;
/// Space between a thing and the line around it, in pixels.
const AROUND: i64 = 6;
/// Length of an arrow that only has a thing to point at.
const ARROW: f64 = 150.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    #[serde(alias = "rect", alias = "rectangle")]
    Box,
    Circle,
    Arrow,
    #[serde(alias = "label")]
    Text,
    /// One line of a picture. An AI asks for a picture as a whole
    /// (`draw_picture`), never for this.
    #[serde(skip)]
    Sketch,
}

impl Shape {
    pub fn as_str(self) -> &'static str {
        match self {
            Shape::Box => "box",
            Shape::Circle => "circle",
            Shape::Arrow => "arrow",
            Shape::Text => "text",
            Shape::Sketch => "sketch",
        }
    }
}

/// One mark as the AI asks for it. Places are on the 0-1000 grid of the
/// screenshot.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub shape: Shape,
    /// The thing with this number in the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<usize>,
    /// The middle of the mark, or where an arrow begins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(alias = "width", skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    #[serde(alias = "height", skip_serializing_if = "Option::is_none")]
    pub h: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_y: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Filled in by the loop from the list the AI saw.
    #[serde(skip)]
    pub item: Option<Box<ScreenItem>>,
}

/// A mark with its place on the screen, in pixels.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Placed {
    pub shape: Shape,
    /// Left, top, width, height. For an arrow: around both ends.
    pub rect: (i64, i64, i64, i64),
    /// Where an arrow begins and where its point is.
    pub arrow: Option<((i64, i64), (i64, i64))>,
    pub text: String,
    /// The points of a drawn line.
    pub line: Vec<(i64, i64)>,
    /// "#rrggbb"; empty = SayDesk's own colour.
    pub color: String,
}

/// A picture made of lines, as large as `rect` allows.
pub fn sketch(strokes: &[crate::sketch::Stroke], rect: (i64, i64, i64, i64)) -> Vec<Placed> {
    crate::sketch::fit(strokes, rect)
        .into_iter()
        .zip(strokes)
        .map(|(line, stroke)| Placed {
            shape: Shape::Sketch,
            rect,
            line,
            color: stroke.color.as_deref().and_then(crate::sketch::hex_color).unwrap_or_default(),
            ..Default::default()
        })
        .collect()
}

pub fn check(marks: &[Mark]) -> Result<(), String> {
    if marks.len() > MOST_MARKS {
        return Err(format!("Draw at most {MOST_MARKS} marks at once."));
    }
    for mark in marks {
        if mark.text.chars().count() > LONGEST_TEXT {
            return Err("The words beside a mark are too long.".into());
        }
        if mark.shape == Shape::Text && mark.text.trim().is_empty() {
            return Err("A text mark needs its text.".into());
        }
        if mark.id.is_some() != mark.item.is_some() {
            return Err(format!("There is no number {} in the list.", mark.id.unwrap_or_default()));
        }
        let numbers = [mark.x, mark.y, mark.w, mark.h, mark.to_x, mark.to_y];
        if numbers.iter().flatten().any(|v| !(0.0..=1000.0).contains(v)) {
            return Err("Marks must be on the 0-1000 screenshot grid.".into());
        }
        let (from, to) = (mark.x.zip(mark.y), mark.to_x.zip(mark.to_y));
        let placed = match mark.shape {
            Shape::Arrow => mark.item.is_some() || (from.is_some() && to.is_some()),
            _ => mark.item.is_some() || from.is_some(),
        };
        if !placed {
            return Err("A mark needs a number from the list, or x and y.".into());
        }
    }
    Ok(())
}

/// Where the marks go on this display. A thing that has no place is
/// left out.
pub fn place(marks: &[Mark], screen: (i64, i64, i64, i64)) -> Vec<Placed> {
    marks.iter().filter_map(|mark| place_one(mark, screen)).collect()
}

fn place_one(mark: &Mark, screen: (i64, i64, i64, i64)) -> Option<Placed> {
    let on_screen = |(x, y): (f64, f64)| {
        (
            screen.0 + (x * screen.2 as f64 / 1000.0).round() as i64,
            screen.1 + (y * screen.3 as f64 / 1000.0).round() as i64,
        )
    };
    let from = mark.x.zip(mark.y).map(on_screen);
    let to = mark.to_x.zip(mark.to_y).map(on_screen);
    let thing = mark.item.as_ref().map(|i| i.rect);
    let text = mark.text.trim().to_string();
    if mark.shape == Shape::Arrow {
        let tip = match thing {
            Some(rect) => {
                let middle = (rect.0 + rect.2 / 2, rect.1 + rect.3 / 2);
                let from = from.unwrap_or_else(|| toward_the_middle(middle, screen));
                edge(rect, from)
            }
            None => to?,
        };
        let from = match (from, thing) {
            (Some(from), _) => from,
            (None, Some(rect)) => {
                toward_the_middle((rect.0 + rect.2 / 2, rect.1 + rect.3 / 2), screen)
            }
            (None, None) => return None,
        };
        let (left, top) = (from.0.min(tip.0), from.1.min(tip.1));
        let rect = (left, top, (from.0 - tip.0).abs(), (from.1 - tip.1).abs());
        return Some(Placed { shape: mark.shape, rect, arrow: Some((from, tip)), text, ..Default::default() });
    }
    let rect = match thing {
        Some((x, y, w, h)) => (x - AROUND, y - AROUND, w + 2 * AROUND, h + 2 * AROUND),
        None => {
            let (x, y) = from?;
            let size = |part: Option<f64>, whole: i64, usual: i64| {
                part.map_or(usual, |p| (p * whole as f64 / 1000.0).round() as i64).max(24)
            };
            let (w, h) = match mark.shape {
                Shape::Text => (0, 0),
                _ => (size(mark.w, screen.2, 90), size(mark.h, screen.3, 90)),
            };
            (x - w / 2, y - h / 2, w, h)
        }
    };
    Some(Placed { shape: mark.shape, rect, text, ..Default::default() })
}

/// An arrow comes from the side where there is room: the middle of the
/// screen.
fn toward_the_middle(at: (i64, i64), screen: (i64, i64, i64, i64)) -> (i64, i64) {
    let middle = (screen.0 + screen.2 / 2, screen.1 + screen.3 / 2);
    let (dx, dy) = ((middle.0 - at.0) as f64, (middle.1 - at.1) as f64);
    let far = dx.hypot(dy);
    if far < 1.0 {
        return (at.0, at.1 + ARROW as i64);
    }
    let long = ARROW.min(far.max(60.0));
    (at.0 + (dx / far * long) as i64, at.1 + (dy / far * long) as i64)
}

/// The place on the edge of a thing that is nearest to `from`.
fn edge(rect: (i64, i64, i64, i64), from: (i64, i64)) -> (i64, i64) {
    let (x, y, w, h) = rect;
    let inside = (x..=x + w).contains(&from.0) && (y..=y + h).contains(&from.1);
    match inside {
        true => (x + w / 2, y + h / 2),
        false => (from.0.clamp(x, x + w), from.1.clamp(y, y + h)),
    }
}

/// The same for the phone, on the 0-1000 grid of the picture it has.
pub fn to_json(marks: &[Placed], screen: (i64, i64, i64, i64)) -> Value {
    let across = |x: i64| (x - screen.0) as f64 * 1000.0 / screen.2.max(1) as f64;
    let down = |y: i64| (y - screen.1) as f64 * 1000.0 / screen.3.max(1) as f64;
    // A picture is one mark with many lines.
    let lines: Vec<Value> = marks
        .iter()
        .filter(|m| m.shape == Shape::Sketch)
        .map(|m| {
            let points: Vec<Value> =
                m.line.iter().map(|p| json!([across(p.0).round(), down(p.1).round()])).collect();
            json!({"color": m.color, "points": points})
        })
        .collect();
    let mut marks: Vec<Value> = marks
        .iter()
        .filter(|m| m.shape != Shape::Sketch)
        .map(|m| {
            let mut one = json!({
                "shape": m.shape.as_str(),
                "x": across(m.rect.0), "y": down(m.rect.1),
                "w": m.rect.2 as f64 * 1000.0 / screen.2.max(1) as f64,
                "h": m.rect.3 as f64 * 1000.0 / screen.3.max(1) as f64,
                "text": m.text,
            });
            if let Some((from, to)) = m.arrow {
                one["from"] = json!([across(from.0), down(from.1)]);
                one["to"] = json!([across(to.0), down(to.1)]);
            }
            one
        })
        .collect();
    if !lines.is_empty() {
        marks.push(json!({"shape": "sketch", "x": 0, "y": 0, "w": 1000, "h": 1000, "text": "", "lines": lines}));
    }
    json!({"type": "drawing", "marks": marks})
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i64, i64, i64, i64) = (0, 0, 2000, 1000);

    fn on(rect: (i64, i64, i64, i64), shape: Shape) -> Mark {
        let item = ScreenItem { rect, ..Default::default() };
        Mark { shape, id: Some(1), item: Some(Box::new(item)), ..Default::default() }
    }

    #[test]
    fn a_box_goes_around_the_thing() {
        let placed = place(&[on((100, 200, 50, 20), Shape::Box)], SCREEN);
        assert_eq!(placed[0].rect, (94, 194, 62, 32));
    }

    #[test]
    fn a_place_is_the_middle_of_the_mark() {
        let mark = Mark {
            x: Some(500.0),
            y: Some(500.0),
            w: Some(100.0),
            h: Some(100.0),
            ..Default::default()
        };
        assert_eq!(place(&[mark], SCREEN)[0].rect, (900, 450, 200, 100));
    }

    #[test]
    fn an_arrow_ends_at_the_edge_and_comes_from_the_free_side() {
        let placed = place(&[on((0, 0, 100, 40), Shape::Arrow)], SCREEN);
        let (from, tip) = placed[0].arrow.unwrap();
        assert!(from.0 > 100 && from.1 > 40, "{from:?}");
        assert_eq!(tip, (100, 40));
        // From a given place, and on a second screen on the left.
        let mark = Mark {
            shape: Shape::Arrow,
            x: Some(0.0),
            y: Some(0.0),
            to_x: Some(1000.0),
            to_y: Some(1000.0),
            ..Default::default()
        };
        let placed = place(&[mark], (-1920, 0, 1920, 1080));
        assert_eq!(placed[0].arrow, Some(((-1920, 0), (0, 1080))));
    }

    #[test]
    fn only_marks_that_can_be_drawn_pass() {
        assert!(check(&[]).is_ok(), "nothing = take the drawing away");
        assert!(check(&[on((0, 0, 9, 9), Shape::Circle)]).is_ok());
        assert!(check(&[Mark::default()]).is_err(), "no place");
        assert!(check(&[Mark { id: Some(9), ..Default::default() }]).is_err(), "not in the list");
        let far = Mark { x: Some(1200.0), y: Some(1.0), ..Default::default() };
        assert!(check(&[far]).is_err());
        let half = Mark { shape: Shape::Arrow, x: Some(1.0), y: Some(1.0), ..Default::default() };
        assert!(check(&[half]).is_err(), "an arrow to nowhere");
        let words = Mark { shape: Shape::Text, x: Some(1.0), y: Some(1.0), ..Default::default() };
        assert!(check(&[words]).is_err(), "a text without text");
        assert!(check(&vec![on((0, 0, 9, 9), Shape::Box); MOST_MARKS + 1]).is_err());
    }

    #[test]
    fn a_picture_goes_to_the_phone_as_one_mark() {
        let strokes = crate::sketch::from_svg(
            "<line x1='0' y1='0' x2='10' y2='0' stroke='red'/><line x1='0' y1='10' x2='10' y2='10'/>",
        )
        .unwrap();
        let placed = sketch(&strokes, (500, 250, 1000, 500));
        assert_eq!(placed[0].line, [(750, 250), (1250, 250)]);
        let sent = to_json(&placed, SCREEN);
        assert_eq!(sent["marks"].as_array().unwrap().len(), 1);
        assert_eq!(sent["marks"][0]["shape"], "sketch");
        assert_eq!(sent["marks"][0]["lines"][0]["points"][0], json!([375.0, 250.0]));
        assert_eq!(sent["marks"][0]["lines"][0]["color"], "#ed1c24");
    }

    #[test]
    fn the_phone_gets_places_on_its_own_grid() {
        let placed = place(&[on((206, 106, 188, 88), Shape::Box)], SCREEN);
        let sent = to_json(&placed, SCREEN);
        assert_eq!(sent["type"], "drawing");
        assert_eq!(sent["marks"][0]["x"], 100.0);
        assert_eq!(sent["marks"][0]["w"], 100.0);
        assert_eq!(sent["marks"][0]["h"], 100.0);
    }
}
