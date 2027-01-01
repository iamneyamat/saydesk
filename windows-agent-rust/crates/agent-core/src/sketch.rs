//! Pictures made of lines: "draw a cat". A picture is a small piece of
//! SVG, written by an AI or taken from the ones here, and becomes a list
//! of strokes. The same strokes are drawn with the mouse in Paint or
//! laid over the screen.

/// One line without lifting the pen, on the picture's own grid.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stroke {
    pub points: Vec<(f64, f64)>,
    /// As written in the picture ("red", "#ff8800"), if it says one.
    pub color: Option<String>,
    /// The colour inside a closed shape, if the picture asks for one.
    pub fill: Option<String>,
}

const MOST_STROKES: usize = 400;
const MOST_POINTS: usize = 40_000;
const LONGEST_SVG: usize = 60_000;

/// Read the shapes of an SVG. Texts and pictures inside are left out: a
/// pen cannot draw them. A fill colour is kept for the paint bucket.
pub fn from_svg(text: &str) -> Result<Vec<Stroke>, String> {
    if text.len() > LONGEST_SVG {
        return Err("The picture is too large. Use fewer lines.".into());
    }
    if text.contains("transform=") {
        return Err("Write the picture without transform: only plain coordinates.".into());
    }
    let mut out = Vec::new();
    // Only the path data, without any tag.
    if !text.contains('<') {
        path(text, None, &mut out)?;
    }
    let mut inherited: Option<String> = None;
    let mut inherited_fill: Option<String> = None;
    for tag in text.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap_or("");
        let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_lowercase();
        let color = attribute(tag, "stroke")
            .or_else(|| style(tag, "stroke"))
            .filter(|c| c != "none" && c != "currentColor");
        let fill = attribute(tag, "fill")
            .or_else(|| style(tag, "fill"))
            .filter(|c| c != "currentColor");
        if name == "svg" || name == "g" {
            inherited = color.or(inherited);
            inherited_fill = fill.or(inherited_fill);
            continue;
        }
        // "none" on a shape wins over the colour of its group.
        let fill = fill.or_else(|| inherited_fill.clone()).filter(|c| c != "none");
        let first = out.len();
        let color = color.or_else(|| inherited.clone());
        let n = |key: &str| attribute(tag, key).and_then(|v| number(&v));
        let mut add = |points: Vec<(f64, f64)>| {
            if points.len() > 1 {
                out.push(Stroke { points, color: color.clone(), fill: None });
            }
        };
        match name.as_str() {
            "path" => {
                let d = attribute(tag, "d").ok_or("A path has no d.")?;
                path(&d, color.clone(), &mut out)?;
            }
            "circle" | "ellipse" => {
                let r = n("r");
                let (rx, ry) = (n("rx").or(r), n("ry").or(r));
                let (Some(rx), Some(ry)) = (rx, ry) else { return Err("A circle has no size.".into()) };
                let (cx, cy) = (n("cx").unwrap_or(0.0), n("cy").unwrap_or(0.0));
                add(oval(cx, cy, rx, ry));
            }
            "line" => add(vec![
                (n("x1").unwrap_or(0.0), n("y1").unwrap_or(0.0)),
                (n("x2").unwrap_or(0.0), n("y2").unwrap_or(0.0)),
            ]),
            "polyline" | "polygon" => {
                let list = numbers(&attribute(tag, "points").unwrap_or_default());
                let mut points: Vec<(f64, f64)> = list.chunks_exact(2).map(|p| (p[0], p[1])).collect();
                if name == "polygon" && points.len() > 2 {
                    points.push(points[0]);
                }
                add(points);
            }
            "rect" => {
                let (x, y) = (n("x").unwrap_or(0.0), n("y").unwrap_or(0.0));
                let (Some(w), Some(h)) = (n("width"), n("height")) else {
                    return Err("A rect has no size.".into());
                };
                add(vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]);
            }
            _ => {}
        }
        if name != "line" {
            for stroke in &mut out[first..] {
                stroke.fill = fill.clone();
            }
        }
    }
    let points: usize = out.iter().map(|s| s.points.len()).sum();
    if out.is_empty() {
        return Err("The picture has no lines. Use path, circle, ellipse, line, polyline, polygon or rect.".into());
    }
    if out.len() > MOST_STROKES || points > MOST_POINTS {
        return Err("The picture has too many lines. Use fewer.".into());
    }
    if out.iter().flat_map(|s| &s.points).any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return Err("The picture has a broken number.".into());
    }
    Ok(out)
}

fn attribute(tag: &str, key: &str) -> Option<String> {
    let mut from = 0;
    while let Some(at) = tag[from..].find(key) {
        let start = from + at;
        let rest = tag[start + key.len()..].trim_start();
        let alone = start == 0
            || tag[..start].chars().next_back().is_some_and(|c| c.is_whitespace() || c == '"' || c == '\'');
        if let (true, Some(value)) = (alone, rest.strip_prefix('=')) {
            let value = value.trim_start();
            let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            return value[1..].split(quote).next().map(|v| v.trim().to_string());
        }
        from = start + key.len();
    }
    None
}

fn style(tag: &str, key: &str) -> Option<String> {
    attribute(tag, "style")?.split(';').find_map(|part| {
        let (name, value) = part.split_once(':')?;
        (name.trim() == key).then(|| value.trim().to_string())
    })
}

fn number(text: &str) -> Option<f64> {
    text.trim().trim_end_matches("px").parse().ok()
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(|c: char| c.is_whitespace() || c == ',').filter_map(|n| n.parse().ok()).collect()
}

fn oval(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<(f64, f64)> {
    (0..=40)
        .map(|i| {
            let a = i as f64 / 40.0 * std::f64::consts::TAU;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

/// The numbers of a path may stand together ("10-20", ".5.5", and the
/// two flags of an arc as "01").
struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn blank(&mut self) {
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.at += 1;
        }
    }
    fn command(&mut self) -> Option<u8> {
        self.blank();
        let c = *self.text.get(self.at)?;
        c.is_ascii_alphabetic().then(|| {
            self.at += 1;
            c
        })
    }
    fn more(&mut self) -> bool {
        self.blank();
        self.text.get(self.at).is_some_and(|c| c.is_ascii_digit() || b"+-.".contains(c))
    }
    fn number(&mut self) -> Result<f64, String> {
        self.blank();
        let start = self.at;
        let (mut dot, mut digits) = (false, false);
        while let Some(&c) = self.text.get(self.at) {
            match c {
                b'0'..=b'9' => digits = true,
                b'+' | b'-' if self.at == start || b"eE".contains(&self.text[self.at - 1]) => {}
                b'.' if !dot => dot = true,
                b'e' | b'E' if digits => dot = true,
                _ => break,
            }
            self.at += 1;
        }
        std::str::from_utf8(&self.text[start..self.at])
            .ok()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| "A path has a number that cannot be read.".to_string())
    }
    fn flag(&mut self) -> Result<bool, String> {
        self.blank();
        let c = self.text.get(self.at).copied();
        self.at += 1;
        match c {
            Some(b'0') => Ok(false),
            Some(b'1') => Ok(true),
            _ => Err("An arc has a flag that is not 0 or 1.".into()),
        }
    }
}

fn path(d: &str, color: Option<String>, out: &mut Vec<Stroke>) -> Result<(), String> {
    let mut read = Reader { text: d.as_bytes(), at: 0 };
    let mut pen = (0.0, 0.0);
    let mut start = pen;
    // The last control point, for the short curve commands.
    let mut handle: Option<(u8, (f64, f64))> = None;
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut last = 0u8;
    loop {
        let letter = match read.command() {
            Some(c) => c,
            // More numbers after a command repeat it; after a move they
            // are lines.
            None if read.more() && last != 0 => match last {
                b'M' => b'L',
                b'm' => b'l',
                b'z' | b'Z' => return Err("A path goes on after its end.".into()),
                c => c,
            },
            None if read.at >= read.text.len() => break,
            None => return Err("A path has a sign that cannot be read.".into()),
        };
        last = letter;
        let base = if letter.is_ascii_lowercase() { pen } else { (0.0, 0.0) };
        let kind = letter.to_ascii_uppercase();
        let pair = |read: &mut Reader| -> Result<(f64, f64), String> {
            Ok((base.0 + read.number()?, base.1 + read.number()?))
        };
        let mirrored = |handle: &Option<(u8, (f64, f64))>, of: u8| match handle {
            Some((k, h)) if *k == of => (2.0 * pen.0 - h.0, 2.0 * pen.1 - h.1),
            _ => pen,
        };
        let mut next_handle = None;
        if kind != b'M' && kind != b'Z' && points.is_empty() {
            points.push(pen);
        }
        match kind {
            b'M' => {
                finish(&mut points, &color, out);
                pen = pair(&mut read)?;
                start = pen;
                points.push(pen);
            }
            b'L' => {
                pen = pair(&mut read)?;
                points.push(pen);
            }
            b'H' => {
                pen.0 = base.0 + read.number()?;
                points.push(pen);
            }
            b'V' => {
                pen.1 = base.1 + read.number()?;
                points.push(pen);
            }
            b'C' | b'S' => {
                let one = if kind == b'C' { pair(&mut read)? } else { mirrored(&handle, b'C') };
                let two = pair(&mut read)?;
                let end = pair(&mut read)?;
                curve(pen, one, two, end, &mut points);
                next_handle = Some((b'C', two));
                pen = end;
            }
            b'Q' | b'T' => {
                let one = if kind == b'Q' { pair(&mut read)? } else { mirrored(&handle, b'Q') };
                let end = pair(&mut read)?;
                let part = |a: (f64, f64)| (a.0 + (one.0 - a.0) * 2.0 / 3.0, a.1 + (one.1 - a.1) * 2.0 / 3.0);
                curve(pen, part(pen), part(end), end, &mut points);
                next_handle = Some((b'Q', one));
                pen = end;
            }
            b'A' => {
                let (rx, ry, turn) = (read.number()?, read.number()?, read.number()?);
                let (large, sweep) = (read.flag()?, read.flag()?);
                let end = pair(&mut read)?;
                arc(pen, end, (rx.abs(), ry.abs()), turn.to_radians(), large, sweep, &mut points);
                pen = end;
            }
            b'Z' => {
                if !points.is_empty() {
                    points.push(start);
                }
                finish(&mut points, &color, out);
                pen = start;
            }
            _ => return Err(format!("A path has the unknown command {}.", letter as char)),
        }
        handle = next_handle;
        if points.len() > MOST_POINTS || out.len() > MOST_STROKES {
            return Err("The picture has too many lines. Use fewer.".into());
        }
    }
    finish(&mut points, &color, out);
    Ok(())
}

fn finish(points: &mut Vec<(f64, f64)>, color: &Option<String>, out: &mut Vec<Stroke>) {
    let points = std::mem::take(points);
    if points.len() > 1 {
        out.push(Stroke { points, color: color.clone(), fill: None });
    }
}

fn curve(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64), out: &mut Vec<(f64, f64)>) {
    const PARTS: usize = 18;
    for i in 1..=PARTS {
        let t = i as f64 / PARTS as f64;
        let u = 1.0 - t;
        let (e, f, g, h) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push((e * a.0 + f * b.0 + g * c.0 + h * d.0, e * a.1 + f * b.1 + g * c.1 + h * d.1));
    }
}

/// The arc of the SVG rules (appendix B.2.4), from its two ends.
fn arc(
    from: (f64, f64),
    to: (f64, f64),
    (mut rx, mut ry): (f64, f64),
    turn: f64,
    large: bool,
    sweep: bool,
    out: &mut Vec<(f64, f64)>,
) {
    if rx < 1e-6 || ry < 1e-6 || from == to {
        out.push(to);
        return;
    }
    let (sin, cos) = turn.sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let grow = (x / rx).powi(2) + (y / ry).powi(2);
    if grow > 1.0 {
        rx *= grow.sqrt();
        ry *= grow.sqrt();
    }
    let below = (rx * y).powi(2) + (ry * x).powi(2);
    let mut root = (((rx * ry).powi(2) - below) / below).max(0.0).sqrt();
    if large == sweep {
        root = -root;
    }
    let (cx, cy) = (root * rx * y / ry, -root * ry * x / rx);
    let middle = (
        cos * cx - sin * cy + (from.0 + to.0) / 2.0,
        sin * cx + cos * cy + (from.1 + to.1) / 2.0,
    );
    let begin = ((y - cy) / ry).atan2((x - cx) / rx);
    let mut sweep_by = ((-y - cy) / ry).atan2((-x - cx) / rx) - begin;
    let whole = std::f64::consts::TAU;
    if sweep && sweep_by < 0.0 {
        sweep_by += whole;
    } else if !sweep && sweep_by > 0.0 {
        sweep_by -= whole;
    }
    let parts = ((sweep_by.abs() / whole * 40.0).ceil() as usize).max(4);
    for i in 1..=parts {
        let (s, c) = (begin + sweep_by * i as f64 / parts as f64).sin_cos();
        out.push((
            cos * rx * c - sin * ry * s + middle.0,
            sin * rx * c + cos * ry * s + middle.1,
        ));
    }
}

/// Put a picture into a place of the screen: as large as fits, in the
/// middle, nothing stretched.
pub fn fit(strokes: &[Stroke], rect: (i64, i64, i64, i64)) -> Vec<Vec<(i64, i64)>> {
    let all = || strokes.iter().flat_map(|s| &s.points);
    let (left, right) = all().fold((f64::MAX, f64::MIN), |m, p| (m.0.min(p.0), m.1.max(p.0)));
    let (top, bottom) = all().fold((f64::MAX, f64::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
    let (width, height) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let scale = (rect.2 as f64 / width).min(rect.3 as f64 / height);
    let x0 = rect.0 as f64 + (rect.2 as f64 - width * scale) / 2.0;
    let y0 = rect.1 as f64 + (rect.3 as f64 - height * scale) / 2.0;
    strokes
        .iter()
        .map(|stroke| {
            let mut line: Vec<(i64, i64)> = Vec::new();
            for (x, y) in &stroke.points {
                let at = (
                    (x0 + (x - left) * scale).round() as i64,
                    (y0 + (y - top) * scale).round() as i64,
                );
                // Points on top of each other only cost time.
                if line.last().is_none_or(|l| (l.0 - at.0).abs() + (l.1 - at.1).abs() >= 3) {
                    line.push(at);
                }
            }
            if let (Some(&(x, y)), Some(end)) = (stroke.points.last(), line.last_mut()) {
                *end = (
                    (x0 + (x - left) * scale).round() as i64,
                    (y0 + (y - top) * scale).round() as i64,
                );
            }
            // A dot is still a mark.
            if line.len() == 1 {
                line.push((line[0].0 + 2, line[0].1));
            }
            line
        })
        .collect()
}

/// The colours of Paint's own row.
const COLORS: &[(&str, (i32, i32, i32), &[&str])] = &[
    ("White", (255, 255, 255), &["white", "সাদা"]),
    ("Black", (0, 0, 0), &["black", "কালো"]),
    ("Gray", (127, 127, 127), &["gray", "grey", "ধূসর"]),
    ("Dark red", (136, 0, 21), &["darkred", "maroon"]),
    ("Red", (237, 28, 36), &["red", "crimson", "লাল"]),
    ("Orange", (255, 127, 39), &["orange", "darkorange", "কমলা"]),
    ("Yellow", (255, 242, 0), &["yellow", "gold", "হলুদ"]),
    ("Green", (34, 177, 76), &["green", "darkgreen", "forestgreen", "সবুজ"]),
    ("Turquoise", (0, 162, 232), &["turquoise", "skyblue", "deepskyblue", "cyan", "teal", "আকাশি"]),
    ("Indigo", (63, 72, 204), &["blue", "indigo", "navy", "royalblue", "নীল"]),
    ("Purple", (163, 73, 164), &["purple", "violet", "magenta", "বেগুনি"]),
    ("Brown", (185, 122, 87), &["brown", "saddlebrown", "sienna", "বাদামি"]),
    ("Rose", (255, 174, 201), &["pink", "rose", "hotpink", "গোলাপি"]),
];

fn rgb(color: &str) -> Option<(i32, i32, i32)> {
    let color = color.trim().to_lowercase();
    if let Some(hex) = color.strip_prefix('#') {
        let part = |s: &str| i32::from_str_radix(s, 16).ok();
        return match hex.len() {
            3 if hex.is_ascii() => {
                let one = |i: usize| part(&hex[i..=i]).map(|v| v * 17);
                Some((one(0)?, one(1)?, one(2)?))
            }
            6 if hex.is_ascii() => Some((part(&hex[0..2])?, part(&hex[2..4])?, part(&hex[4..6])?)),
            _ => None,
        };
    }
    COLORS.iter().find(|(_, _, names)| names.contains(&color.as_str())).map(|(_, rgb, _)| *rgb)
}

/// The nearest colour Paint has a button for, by its name there.
pub fn paint_color(color: &str) -> Option<&'static str> {
    let (r, g, b) = rgb(color)?;
    COLORS
        .iter()
        .min_by_key(|(_, c, _)| (c.0 - r).pow(2) + (c.1 - g).pow(2) + (c.2 - b).pow(2))
        .map(|(name, _, _)| *name)
}

/// As "#rrggbb" for the drawing over the screen.
pub fn hex_color(color: &str) -> Option<String> {
    rgb(color).map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"))
}

// ---------------- pictures SayDesk knows -----------------------------------

/// Names people say, and the picture.
const PICTURES: &[(&[&str], &str)] = &[
    (&["cat", "kitten", "বিড়াল", "বিড়ালের", "বেড়াল", "বিলাই", "biral", "bilai"], CAT),
    (&["dog", "puppy", "কুকুর", "কুকুরের", "kukur"], DOG),
    (&["rabbit", "bunny", "খরগোশ", "খরগোশের", "khorgosh"], RABBIT),
    (&["bird", "পাখি", "পাখির", "pakhi"], BIRD),
    (&["fish", "মাছ", "মাছের", "mach"], FISH),
    (&["butterfly", "প্রজাপতি", "প্রজাপতির", "projapoti"], BUTTERFLY),
    (&["house", "home", "বাড়ি", "বাড়ির", "ঘর", "ঘরের", "bari", "ghor"], HOUSE),
    (&["tree", "গাছ", "গাছের", "gach"], TREE),
    (&["flower", "rose", "ফুল", "ফুলের", "গোলাপ", "ful", "phul"], FLOWER),
    (&["sun", "সূর্য", "সূর্যের", "surjo"], SUN),
    (&["moon", "চাঁদ", "চাঁদের", "chad"], MOON),
    (&["cloud", "মেঘ", "মেঘের", "megh"], CLOUD),
    (&["heart", "love", "হার্ট", "লাভ", "হৃদয়", "ভালোবাসা"], HEART),
    (&["star", "তারা", "তারার", "স্টার", "tara"], STAR),
    (&["smiley", "smile", "emoji", "face", "হাসি", "হাসিমুখ", "মুখ", "স্মাইলি"], SMILEY),
    (&["car", "গাড়ি", "গাড়ির", "কার", "gari"], CAR),
    (&["boat", "ship", "নৌকা", "নৌকার", "জাহাজ", "nouka"], BOAT),
    (&["person", "man", "boy", "human", "মানুষ", "মানুষের", "ছেলে", "manush"], PERSON),
    (&["apple", "আপেল", "আপেলের"], APPLE),
    (&["circle", "oval", "বৃত্ত", "গোল", "সার্কেল", "সার্কল"], r#"<circle cx="500" cy="500" r="400"/>"#),
    (&["square", "box", "বর্গ", "স্কয়ার", "চারকোনা"], r#"<rect x="100" y="100" width="800" height="800"/>"#),
    (&["rectangle", "আয়তক্ষেত্র", "রেক্টেঙ্গেল"], r#"<rect x="50" y="200" width="900" height="560"/>"#),
    (&["triangle", "ত্রিভুজ", "ট্রায়াঙ্গেল"], r#"<polygon points="500,100 920,860 80,860"/>"#),
    (&["line", "লাইন", "দাগ", "রেখা"], r#"<line x1="50" y1="500" x2="950" y2="500"/>"#),
];

/// Words around the name that change nothing about the picture.
const AROUND: &[&str] = &[
    "a", "an", "the", "of", "one", "picture", "image", "drawing", "sketch", "outline", "shape", "figure",
    "simple", "nice", "beautiful", "small", "big", "cute", "please", "me", "for",
    "একটা", "একটি", "এক", "ছবি", "ছবিটা", "অবয়ব", "আকৃতি", "শেপ", "স্কেচ", "সুন্দর", "ছোট", "বড়", "কিউট",
    "সহজ", "মতো", "দেখতে", "প্লিজ", "আমাকে", "আমার", "জন্য", "এর", "টা", "টি", "ekta", "chobi", "sundor",
    "choto", "boro", "er",
];

fn clean(word: &str) -> String {
    word.to_lowercase()
        .replace("\u{09AF}\u{09BC}", "\u{09DF}")
        .replace("\u{09A1}\u{09BC}", "\u{09DC}")
        .replace("\u{09A2}\u{09BC}", "\u{09DD}")
}

fn picture_named(word: &str) -> Option<&'static str> {
    PICTURES
        .iter()
        .find(|(names, _)| {
            names.iter().any(|n| {
                let n = clean(n);
                n == word || ["টা", "টি", "s", "কে"].iter().any(|end| word.strip_suffix(end) == Some(n.as_str()))
            })
        })
        .map(|(_, svg)| *svg)
}

/// The picture for these words. `exact`: only when nothing else was
/// said about it, so "a cat with a hat" goes to an AI; without it the
/// first thing that is known.
pub fn known(what: &str, exact: bool) -> Option<&'static str> {
    let what = clean(what);
    let words: Vec<&str> = what
        .split(|c: char| c.is_whitespace() || ",.।!?\"'“”‘’:-".contains(c))
        .filter(|w| !w.is_empty() && !AROUND.iter().any(|a| clean(a) == *w))
        .collect();
    match exact {
        true => match words.as_slice() {
            [one] => picture_named(one),
            _ => None,
        },
        false => words.iter().find_map(|w| picture_named(w)),
    }
}

/// For the AI: what it need not draw itself.
pub fn known_names() -> String {
    PICTURES.iter().map(|(names, _)| names[0]).collect::<Vec<_>>().join(", ")
}

const CAT: &str = r#"
<path d="M300 330 L282 128 Q350 160 412 226 Q500 204 588 226 Q650 160 718 128 L700 330 Q738 420 690 492 Q622 582 500 582 Q378 582 310 492 Q262 420 300 330 Z"/>
<path d="M322 262 L314 186 L368 226"/><path d="M678 262 L686 186 L632 226"/>
<ellipse cx="402" cy="388" rx="34" ry="40"/><ellipse cx="598" cy="388" rx="34" ry="40"/>
<path d="M402 356 Q420 388 402 420 Q384 388 402 356"/><path d="M598 356 Q616 388 598 420 Q580 388 598 356"/>
<path d="M474 456 Q500 448 526 456 L500 486 Z"/>
<path d="M500 486 L500 506 Q474 546 436 520"/><path d="M500 506 Q526 546 564 520"/>
<path d="M352 470 Q270 440 186 444"/><path d="M350 494 Q264 490 176 508"/><path d="M356 518 Q276 540 200 574"/>
<path d="M648 470 Q730 440 814 444"/><path d="M650 494 Q736 490 824 508"/><path d="M644 518 Q724 540 800 574"/>
<path d="M368 556 Q284 676 276 800 Q272 896 336 922 L664 922 Q728 896 724 800 Q716 676 632 556"/>
<path d="M436 700 Q428 800 432 868"/><path d="M564 700 Q572 800 568 868"/>
<path d="M392 922 Q386 868 442 866 Q496 868 500 922 Q504 868 558 866 Q614 868 608 922"/>
<path d="M722 846 Q846 884 880 770 Q900 660 838 626 Q792 616 794 662 Q836 700 812 756 Q786 800 724 778"/>"#;

const DOG: &str = r#"
<path d="M340 250 Q500 170 660 250 Q712 340 690 452 Q650 580 500 590 Q350 580 310 452 Q288 340 340 250 Z"/>
<path d="M346 246 Q250 200 206 300 Q176 420 232 492 Q290 500 312 420"/>
<path d="M654 246 Q750 200 794 300 Q824 420 768 492 Q710 500 688 420"/>
<circle cx="418" cy="360" r="26"/><circle cx="582" cy="360" r="26"/><circle cx="424" cy="356" r="9"/><circle cx="588" cy="356" r="9"/>
<path d="M448 436 Q500 412 552 436 Q548 484 500 490 Q452 484 448 436 Z"/>
<path d="M500 490 L500 516 Q460 552 416 520"/><path d="M500 516 Q540 552 584 520"/>
<path d="M470 540 Q470 612 500 616 Q530 612 530 540"/>
<path d="M366 556 Q300 660 300 800 Q296 900 350 922 L650 922 Q704 900 700 800 Q700 660 634 556"/>
<path d="M392 574 Q500 640 608 574"/><circle cx="500" cy="634" r="22"/>
<path d="M430 740 L430 868"/><path d="M570 740 L570 868"/>
<path d="M384 922 Q378 868 434 866 Q490 868 496 922 Q510 868 564 866 Q622 868 616 922"/>
<path d="M700 800 Q800 790 826 690 Q838 640 806 640 Q770 720 696 720"/>"#;

const RABBIT: &str = r#"
<path d="M400 330 Q300 120 360 60 Q440 60 470 300"/><path d="M600 330 Q700 120 640 60 Q560 60 530 300"/>
<path d="M412 290 Q360 150 380 110 Q420 140 440 290"/><path d="M588 290 Q640 150 620 110 Q580 140 560 290"/>
<ellipse cx="500" cy="420" rx="160" ry="140"/><circle cx="440" cy="400" r="20"/><circle cx="560" cy="400" r="20"/>
<path d="M482 452 L518 452 L500 474 Z"/><path d="M500 474 L500 492 Q476 516 450 500"/><path d="M500 492 Q524 516 550 500"/>
<path d="M430 470 L300 450"/><path d="M430 484 L300 496"/><path d="M570 470 L700 450"/><path d="M570 484 L700 496"/>
<path d="M400 530 Q290 640 300 780 Q310 920 500 924 Q690 920 700 780 Q710 640 600 530"/>
<ellipse cx="410" cy="910" rx="74" ry="30"/><ellipse cx="590" cy="910" rx="74" ry="30"/>
<path d="M430 680 Q420 760 470 770 Q490 740 480 690"/><path d="M570 680 Q580 760 530 770 Q510 740 520 690"/>
<circle cx="722" cy="820" r="42"/>"#;

const BIRD: &str = r#"
<path d="M240 420 Q250 280 390 270 Q500 270 540 370 Q640 420 760 400 Q820 390 940 330 Q880 560 700 660 Q520 740 380 660 Q250 580 240 420 Z"/>
<path d="M244 390 L120 420 L246 450"/><circle cx="350" cy="380" r="22"/><circle cx="356" cy="376" r="7"/>
<path d="M430 470 Q560 440 690 500 Q620 600 500 590 Q430 560 430 470 Z"/><path d="M480 510 Q560 500 620 520"/><path d="M490 550 Q540 548 580 552"/>
<path d="M460 700 L450 830 M400 850 L450 830 L500 850 M450 830 L450 866"/><path d="M560 694 L570 830 M520 850 L570 830 L620 850 M570 830 L570 866"/>"#;

const FISH: &str = r#"
<path d="M120 500 Q300 260 560 320 Q680 350 760 460 L900 330 Q860 500 900 670 L760 540 Q680 650 560 680 Q300 740 120 500 Z"/>
<circle cx="260" cy="460" r="28"/><circle cx="254" cy="456" r="9"/><path d="M360 350 Q430 500 360 650"/>
<path d="M130 510 Q180 540 210 530"/><path d="M430 318 Q500 210 610 250 Q600 300 580 326"/><path d="M450 688 Q500 770 580 750 Q580 710 560 680"/>
<path d="M450 440 Q490 470 450 500"/><path d="M530 420 Q570 450 530 480"/><path d="M530 520 Q570 550 530 580"/><path d="M450 540 Q490 570 450 600"/><path d="M620 460 Q660 490 620 520"/>
<circle cx="90" cy="380" r="18"/><circle cx="60" cy="310" r="26"/>"#;

const BUTTERFLY: &str = r#"
<ellipse cx="500" cy="540" rx="26" ry="200"/><circle cx="500" cy="316" r="36"/>
<path d="M486 284 Q450 180 380 170"/><path d="M514 284 Q550 180 620 170"/>
<path d="M478 440 Q360 200 190 230 Q70 270 130 430 Q190 560 476 540"/><path d="M522 440 Q640 200 810 230 Q930 270 870 430 Q810 560 524 540"/>
<path d="M476 560 Q250 560 220 700 Q220 850 360 830 Q460 790 482 660"/><path d="M524 560 Q750 560 780 700 Q780 850 640 830 Q540 790 518 660"/>
<circle cx="250" cy="370" r="50"/><circle cx="750" cy="370" r="50"/><circle cx="330" cy="700" r="40"/><circle cx="670" cy="700" r="40"/>"#;

const HOUSE: &str = r#"
<path d="M100 470 L500 140 L900 470"/><path d="M180 404 L180 880 L820 880 L820 404"/>
<path d="M690 296 L690 170 L770 170 L770 362"/>
<path d="M430 880 L430 620 L570 620 L570 880"/><circle cx="548" cy="756" r="9"/>
<rect x="240" y="520" width="130" height="130"/><path d="M305 520 L305 650 M240 585 L370 585"/>
<rect x="630" y="520" width="130" height="130"/><path d="M695 520 L695 650 M630 585 L760 585"/>
<circle cx="500" cy="380" r="52"/><path d="M60 880 L940 880"/>
<path d="M730 130 Q760 90 730 60 Q700 30 740 0"/>"#;

const TREE: &str = r#"
<path d="M440 900 Q470 760 450 600"/><path d="M560 900 Q530 760 550 600"/><path d="M400 912 Q440 900 440 900 L560 900 Q600 912 600 912"/>
<path d="M450 640 Q300 700 230 600 Q100 580 140 450 Q90 330 220 290 Q250 150 400 180 Q500 80 610 180 Q760 150 790 290 Q910 340 860 450 Q900 580 770 600 Q700 700 550 640 Q500 660 450 640 Z"/>
<path d="M500 700 L430 560"/><path d="M510 680 L590 540"/>
<circle cx="330" cy="400" r="22"/><circle cx="520" cy="300" r="22"/><circle cx="680" cy="420" r="22"/><circle cx="460" cy="500" r="22"/>"#;

const FLOWER: &str = r#"
<circle cx="500" cy="330" r="70"/>
<path d="M448 284 Q400 130 500 110 Q600 130 552 284"/><path d="M560 294 Q690 200 740 290 Q750 390 570 340"/>
<path d="M566 360 Q710 420 660 510 Q570 560 528 396"/><path d="M472 396 Q430 560 340 510 Q290 420 434 360"/>
<path d="M430 340 Q250 390 260 290 Q310 200 440 294"/>
<path d="M500 420 Q520 680 490 930"/><path d="M506 720 Q600 580 740 620 Q690 760 502 780"/><path d="M500 800 Q400 680 270 720 Q320 860 496 860"/>
<path d="M506 750 Q600 690 690 652"/><path d="M498 830 Q410 780 320 750"/>"#;

const SUN: &str = r#"
<circle cx="500" cy="500" r="200"/>
<path d="M500 250 L500 90"/><path d="M500 750 L500 910"/><path d="M250 500 L90 500"/><path d="M750 500 L910 500"/>
<path d="M323 323 L210 210"/><path d="M677 323 L790 210"/><path d="M323 677 L210 790"/><path d="M677 677 L790 790"/>
<path d="M404 270 L350 130"/><path d="M596 270 L650 130"/><path d="M404 730 L350 870"/><path d="M596 730 L650 870"/>
<path d="M270 404 L130 350"/><path d="M270 596 L130 650"/><path d="M730 404 L870 350"/><path d="M730 596 L870 650"/>
<circle cx="430" cy="460" r="16"/><circle cx="570" cy="460" r="16"/><path d="M400 550 Q500 640 600 550"/>"#;

const MOON: &str = r#"
<path d="M620 120 Q300 160 280 500 Q300 840 620 880 Q440 740 440 500 Q440 260 620 120 Z"/>
<path d="M760 260 L780 310 L834 312 L792 346 L806 398 L760 368 L714 398 L728 346 L686 312 L740 310 Z"/>
<path d="M820 600 L832 632 L866 634 L840 656 L848 690 L820 670 L792 690 L800 656 L774 634 L808 632 Z"/>"#;

const CLOUD: &str = r#"
<path d="M260 680 Q110 670 120 550 Q140 440 260 450 Q280 300 430 300 Q540 300 590 390 Q700 340 780 430 Q900 440 890 560 Q880 680 750 680 Z"/>
<path d="M330 760 L300 840"/><path d="M500 760 L470 840"/><path d="M670 760 L640 840"/>"#;

const HEART: &str = r#"<path d="M500 860 Q120 580 130 340 Q150 150 320 150 Q450 150 500 290 Q550 150 680 150 Q850 150 870 340 Q880 580 500 860 Z"/>"#;

const STAR: &str = r#"<polygon points="500,80 606,366 910,378 672,566 754,860 500,692 246,860 328,566 90,378 394,366"/>"#;

const SMILEY: &str = r#"
<circle cx="500" cy="500" r="400"/><ellipse cx="370" cy="400" rx="40" ry="60"/><ellipse cx="630" cy="400" rx="40" ry="60"/>
<path d="M270 580 Q500 860 730 580"/><path d="M240 570 Q270 560 290 600"/><path d="M760 570 Q730 560 710 600"/>"#;

const CAR: &str = r#"
<path d="M80 640 Q80 520 200 510 L300 360 Q320 330 370 330 L640 330 Q690 330 720 370 L810 500 Q920 510 920 620 L920 700 L850 700"/>
<path d="M80 640 L80 700 L170 700"/><path d="M370 700 L650 700"/>
<circle cx="270" cy="700" r="96"/><circle cx="270" cy="700" r="42"/><circle cx="750" cy="700" r="96"/><circle cx="750" cy="700" r="42"/>
<path d="M330 500 L390 390 L500 390 L500 500 Z"/><path d="M540 500 L540 390 L650 390 L730 500 Z"/>
<path d="M520 510 L520 690"/><path d="M560 560 L610 560"/><circle cx="880" cy="580" r="22"/><path d="M80 590 L120 590"/>"#;

const BOAT: &str = r#"
<path d="M140 640 L860 640 Q800 830 700 830 L300 830 Q200 830 140 640 Z"/><path d="M480 640 L480 130"/>
<path d="M500 150 Q800 300 780 580 L500 580 Z"/><path d="M460 220 Q260 380 250 580 L460 580 Z"/>
<path d="M480 130 L580 110 L480 90"/>
<path d="M60 890 Q120 850 180 890 Q240 930 300 890 Q360 850 420 890 Q480 930 540 890 Q600 850 660 890 Q720 930 780 890 Q840 850 900 890"/>"#;

const PERSON: &str = r#"
<circle cx="500" cy="200" r="120"/><path d="M386 170 Q420 70 520 76 Q620 90 616 180 Q560 130 480 140 Q420 146 386 170"/>
<circle cx="456" cy="206" r="10"/><circle cx="544" cy="206" r="10"/><path d="M450 250 Q500 290 550 250"/>
<path d="M470 318 L470 350 Q360 360 340 440 L300 620 L350 630 L396 490 L396 660 L380 920 L470 920 L500 700 L530 920 L620 920 L604 660 L604 490 L650 630 L700 620 L660 440 Q640 360 530 350 L530 318"/>
<path d="M470 350 L500 390 L530 350"/><path d="M396 660 L604 660"/>
<path d="M380 920 L340 950 L470 950 L470 920"/><path d="M620 920 L660 950 L530 950 L530 920"/>"#;

const APPLE: &str = r#"
<path d="M500 300 Q400 210 280 270 Q150 350 180 560 Q230 840 400 880 Q460 890 500 860 Q540 890 600 880 Q770 840 820 560 Q850 350 720 270 Q600 210 500 300 Z"/>
<path d="M500 300 Q490 200 540 120"/><path d="M526 200 Q600 90 720 130 Q680 240 526 200 Z"/><path d="M260 420 Q240 520 280 620"/>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_can_be_drawn() {
        for (names, svg) in PICTURES {
            let strokes = from_svg(svg).unwrap_or_else(|e| panic!("{}: {e}", names[0]));
            assert!(strokes.iter().all(|s| s.points.len() > 1), "{}", names[0]);
            let inside = strokes
                .iter()
                .flat_map(|s| &s.points)
                .all(|p| (-5.0..=1005.0).contains(&p.0) && (-5.0..=1005.0).contains(&p.1));
            assert!(inside, "{} leaves the paper", names[0]);
        }
        assert!(from_svg(CAT).unwrap().len() > 15, "a cat, not five lines");
    }

    #[test]
    fn a_picture_is_known_by_its_name() {
        assert_eq!(known("a cat", true), Some(CAT));
        assert_eq!(known("একটা বিড়ালের অবয়ব", true), Some(CAT));
        assert_eq!(known("বিড়ালের ছবি", true), Some(CAT), "the other spelling of the letter");
        assert_eq!(known("সুন্দর একটা বাড়ি", true), Some(HOUSE));
        assert_eq!(known("a cat with a red hat", true), None, "an AI draws the hat");
        assert_eq!(known("a cat with a red hat", false), Some(CAT));
        assert_eq!(known("a map of Dhaka", false), None);
    }

    #[test]
    fn paths_are_read_the_way_browsers_read_them() {
        let one = |d: &str| from_svg(d).unwrap();
        assert_eq!(one("M10 10 20 20h10v-5z")[0].points, [
            (10.0, 10.0), (20.0, 20.0), (30.0, 20.0), (30.0, 15.0), (10.0, 10.0)
        ]);
        assert_eq!(one("m1-2l.5.5")[0].points, [(1.0, -2.0), (1.5, -1.5)]);
        assert_eq!(one("M0 0L9 9M20 20L30 30").len(), 2, "the pen is lifted");
        let end = |d: &str| *one(d)[0].points.last().unwrap();
        assert_eq!(end("M0 0C0 50 100 50 100 0S200-50 200 0"), (200.0, 0.0));
        assert_eq!(end("M0 0Q50 50 100 0T200 0"), (200.0, 0.0));
        // Half a circle: its top is one radius away.
        let half = &one("M0 0A50 50 0 0 1 100 0")[0].points;
        let top = half.iter().fold(0.0f64, |m, p| m.min(p.1));
        assert!((top + 50.0).abs() < 0.5, "{top}");
        assert!((half.last().unwrap().0 - 100.0).abs() < 1e-6);
        assert_eq!(one("M0 0a5 5 0 0110 0")[0].points.len(), half.len(), "flags without a space");
        for bad in ["", "hello", "M0 0 L", "<svg></svg>", "<path d='M0 0 X 9'/>", "<g transform='scale(2)'/>"] {
            assert!(from_svg(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn colours_are_kept_and_named_as_in_paint() {
        let strokes = from_svg(
            "<svg stroke='#ff0000'><path d='M0 0L9 9'/><circle style='fill:none; stroke: blue' cx='5' cy='5' r='2'/></svg>",
        )
        .unwrap();
        assert_eq!(strokes[0].color.as_deref(), Some("#ff0000"));
        assert_eq!(strokes[1].color.as_deref(), Some("blue"));
        assert_eq!(paint_color("#ff0000"), Some("Red"));
        assert_eq!(paint_color("#f80"), Some("Orange"));
        assert_eq!(paint_color("চকচকে"), None);
        assert_eq!(hex_color("কমলা").as_deref(), Some("#ff7f27"));
    }

    #[test]
    fn a_picture_fits_its_place_and_keeps_its_form() {
        let line = fit(&from_svg("<circle cx='5' cy='5' r='5'/>").unwrap(), (100, 100, 400, 200));
        let xs: Vec<i64> = line[0].iter().map(|p| p.0).collect();
        let ys: Vec<i64> = line[0].iter().map(|p| p.1).collect();
        assert_eq!((xs.iter().min(), xs.iter().max()), (Some(&200), Some(&400)));
        assert_eq!((ys.iter().min(), ys.iter().max()), (Some(&100), Some(&300)));
    }

    /// Look at the pictures: `cargo test -p agent-core --lib sheet -- --ignored`
    /// writes them to %SKETCH_SHEET%.
    #[test]
    #[ignore]
    fn sheet_of_all_pictures() {
        let Ok(path) = std::env::var("SKETCH_SHEET") else { return };
        let (across, size) = (6i64, 260i64);
        let rows = (PICTURES.len() as i64 + across - 1) / across;
        let mut sheet = image::RgbImage::from_pixel((across * size) as u32, (rows * size) as u32, image::Rgb([255; 3]));
        for (i, (_, svg)) in PICTURES.iter().enumerate() {
            let at = (i as i64 % across * size + 20, i as i64 / across * size + 20, size - 40, size - 40);
            for line in fit(&from_svg(svg).unwrap(), at) {
                for pair in line.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let parts = (a.0 - b.0).abs().max((a.1 - b.1).abs()).max(1);
                    for p in 0..=parts {
                        let (x, y) = (a.0 + (b.0 - a.0) * p / parts, a.1 + (b.1 - a.1) * p / parts);
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1)] {
                            sheet.put_pixel((x + dx) as u32, (y + dy) as u32, image::Rgb([20, 20, 40]));
                        }
                    }
                }
            }
        }
        sheet.save(path).unwrap();
    }
}
