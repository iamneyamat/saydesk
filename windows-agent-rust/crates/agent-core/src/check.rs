//! Looking before and after a step, so that "done" means done.
//!
//! All of it is plain arithmetic on a picture of the screen: no AI call,
//! nothing leaves the PC.

use image::GrayImage;

/// A place in a picture: left, top, width, height.
pub type Area = (u32, u32, u32, u32);

const COLUMNS: u32 = 32;
const ROWS: u32 = 24;
/// How far from the paper's grey a point must be to count as ink.
const INK: u8 = 40;

/// The largest part of a canvas with nothing drawn in it, in the pixels
/// of the given picture. `None` when what is free is too small to draw in
/// (less than 3/10 of the width or of the height).
pub fn free_place(canvas: &GrayImage) -> Option<Area> {
    let (w, h) = canvas.dimensions();
    if w < COLUMNS || h < ROWS {
        return Some((0, 0, w, h));
    }
    // The paper is the grey that is seen most.
    let mut seen = [0u32; 256];
    for p in canvas.pixels() {
        seen[p.0[0] as usize] += 1;
    }
    let paper = (0..256).max_by_key(|&v| seen[v]).unwrap_or(255) as u8;
    // The outermost 2/100 often hold a frame or a shadow of the app.
    let (mx, my) = (w / 50, h / 50);
    let (inner_w, inner_h) = (w - 2 * mx, h - 2 * my);
    let inked = |column: u32, row: u32| {
        let (x0, x1) = (mx + inner_w * column / COLUMNS, mx + inner_w * (column + 1) / COLUMNS);
        let (y0, y1) = (my + inner_h * row / ROWS, my + inner_h * (row + 1) / ROWS);
        (y0..y1).any(|y| (x0..x1).any(|x| canvas.get_pixel(x, y).0[0].abs_diff(paper) > INK))
    };
    // Largest empty rectangle of cells, row by row.
    let mut tall = [0u32; COLUMNS as usize];
    let mut best: (u32, Area) = (0, (0, 0, 0, 0));
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let t = &mut tall[column as usize];
            *t = if inked(column, row) { 0 } else { *t + 1 };
        }
        for left in 0..COLUMNS {
            let mut height = u32::MAX;
            for right in left..COLUMNS {
                height = height.min(tall[right as usize]);
                let size = height * (right - left + 1);
                if size > best.0 {
                    best = (size, (left, row + 1 - height, right - left + 1, height));
                }
            }
        }
    }
    let (size, (column, row, columns, rows)) = best;
    if size == COLUMNS * ROWS {
        return Some((0, 0, w, h));
    }
    if columns * 10 < COLUMNS * 3 || rows * 10 < ROWS * 3 {
        return None;
    }
    Some((
        mx + inner_w * column / COLUMNS,
        my + inner_h * row / ROWS,
        inner_w * columns / COLUMNS,
        inner_h * rows / ROWS,
    ))
}

fn inside(point: (f64, f64), shape: &[(i64, i64)]) -> bool {
    let mut inside = false;
    for edge in shape.windows(2) {
        let (ax, ay) = (edge[0].0 as f64, edge[0].1 as f64);
        let (bx, by) = (edge[1].0 as f64, edge[1].1 as f64);
        if (ay > point.1) != (by > point.1) && point.0 < ax + (point.1 - ay) / (by - ay) * (bx - ax) {
            inside = !inside;
        }
    }
    inside
}

fn distance(point: (f64, f64), a: (i64, i64), b: (i64, i64)) -> f64 {
    let (ax, ay, bx, by) = (a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64);
    let (dx, dy) = (bx - ax, by - ay);
    let along = ((point.0 - ax) * dx + (point.1 - ay) * dy) / (dx * dx + dy * dy).max(1.0);
    let along = along.clamp(0.0, 1.0);
    (point.0 - ax - along * dx).hypot(point.1 - ay - along * dy)
}

fn closed(line: &[(i64, i64)]) -> bool {
    match (line.first(), line.last()) {
        (Some(a), Some(b)) => line.len() > 3 && (a.0 - b.0).abs() + (a.1 - b.1).abs() <= 4,
        _ => false,
    }
}

fn bounds(line: &[(i64, i64)]) -> (i64, i64, i64, i64) {
    line.iter().fold((i64::MAX, i64::MAX, i64::MIN, i64::MIN), |m, p| {
        (m.0.min(p.0), m.1.min(p.1), m.2.max(p.0), m.3.max(p.1))
    })
}

/// Where to drop the paint bucket to colour the shape `at` of `lines`:
/// inside it, outside the shapes that lie within it (an eye in a head),
/// and as far from every line as can be. `None` when the shape is open
/// or too thin to hit.
pub fn fill_point(lines: &[Vec<(i64, i64)>], at: usize) -> Option<(i64, i64)> {
    let shape = lines.get(at).filter(|l| closed(l))?;
    let (left, top, right, bottom) = bounds(shape);
    let holes: Vec<&Vec<(i64, i64)>> = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| {
            let b = bounds(l);
            *i != at && closed(l) && b.0 > left && b.1 > top && b.2 < right && b.3 < bottom
        })
        .map(|(_, l)| l)
        .collect();
    let mut best: Option<(f64, (i64, i64))> = None;
    const STEPS: i64 = 40;
    for i in 1..STEPS {
        for j in 1..STEPS {
            let p = (left + (right - left) * i / STEPS, top + (bottom - top) * j / STEPS);
            let at_f = (p.0 as f64, p.1 as f64);
            if !inside(at_f, shape) || holes.iter().any(|h| inside(at_f, h)) {
                continue;
            }
            let near = lines
                .iter()
                .flat_map(|l| l.windows(2))
                .map(|e| distance(at_f, e[0], e[1]))
                .fold(f64::MAX, f64::min);
            if best.is_none_or(|(d, _)| near > d) {
                best = Some((near, p));
            }
        }
    }
    best.filter(|(d, _)| *d >= 3.0).map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    fn paper() -> GrayImage {
        GrayImage::from_pixel(640, 480, Luma([255]))
    }

    fn ink(picture: &mut GrayImage, (x, y, w, h): Area) {
        for row in y..y + h {
            for column in x..x + w {
                picture.put_pixel(column, row, Luma([0]));
            }
        }
    }

    fn square(x: i64, y: i64, side: i64) -> Vec<(i64, i64)> {
        vec![(x, y), (x + side, y), (x + side, y + side), (x, y + side), (x, y)]
    }

    #[test]
    fn an_empty_canvas_is_free_all_over() {
        assert_eq!(free_place(&paper()), Some((0, 0, 640, 480)));
    }

    #[test]
    fn a_new_picture_goes_beside_the_old_one() {
        let mut picture = paper();
        ink(&mut picture, (40, 40, 260, 400));
        let (x, _, w, h) = free_place(&picture).expect("the right side is free");
        assert!(x >= 300, "it would lie on the old picture: x = {x}");
        assert!(w > 250 && h > 350, "{w}x{h}");
    }

    #[test]
    fn a_full_canvas_says_so() {
        let mut picture = paper();
        for x in (0..640).step_by(60) {
            for y in (0..480).step_by(60) {
                ink(&mut picture, (x, y, 8, 8));
            }
        }
        assert_eq!(free_place(&picture), None);
    }

    #[test]
    fn a_head_is_filled_outside_its_eye() {
        let lines = vec![square(0, 0, 400), square(150, 150, 100)];
        let (x, y) = fill_point(&lines, 0).expect("room in the head");
        assert!((0..400).contains(&x) && (0..400).contains(&y));
        assert!(!((150..=250).contains(&x) && (150..=250).contains(&y)), "in the eye: {x},{y}");
        let (x, y) = fill_point(&lines, 1).expect("room in the eye");
        assert!((150..=250).contains(&x) && (150..=250).contains(&y));
    }

    #[test]
    fn an_open_line_is_not_filled() {
        assert_eq!(fill_point(&[vec![(0, 0), (100, 0), (100, 100), (0, 100)]], 0), None);
    }
}
