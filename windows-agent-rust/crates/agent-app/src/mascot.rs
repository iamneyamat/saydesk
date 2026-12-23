//! The mascot, scaled for the screen it is on.
//!
//! The window library shrinks a big picture by skipping pixels, which
//! made the mascot look broken at small sizes. Here every pixel of the
//! small picture is the average of the area it covers.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Where the mascot sits in `assets/logo.png` (1024 x 1024), wings
/// included: left, top, width, height. Its shape is 3 : 2.
const ART: (u32, u32, u32, u32) = (80, 223, 864, 576);

/// The mascot at `width` x `height` real pixels.
pub fn scaled(art: &Image, width: u32, height: u32) -> Option<Image> {
    let source = art.to_rgba8()?;
    let (sw, sh) = (source.width(), source.height());
    if sw < ART.0 + ART.2 || sh < ART.1 + ART.3 || width == 0 || height == 0 {
        return None;
    }
    let pixels = source.as_slice();
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let step_x = ART.2 as f32 / width as f32;
    let step_y = ART.3 as f32 / height as f32;
    for (index, target) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (index as u32 % width, index as u32 / width);
        let (left, right) = (x as f32 * step_x, (x + 1) as f32 * step_x);
        let (top, bottom) = (y as f32 * step_y, (y + 1) as f32 * step_y);
        let mut sum = [0f32; 4];
        let mut area = 0f32;
        for sy in top as u32..(bottom.ceil() as u32).min(ART.3) {
            let part_y = (bottom.min(sy as f32 + 1.0) - top.max(sy as f32)).max(0.0);
            for sx in left as u32..(right.ceil() as u32).min(ART.2) {
                let part = part_y * (right.min(sx as f32 + 1.0) - left.max(sx as f32)).max(0.0);
                let p = pixels[((ART.1 + sy) * sw + ART.0 + sx) as usize];
                let alpha = p.a as f32 * part;
                sum[0] += p.r as f32 * alpha;
                sum[1] += p.g as f32 * alpha;
                sum[2] += p.b as f32 * alpha;
                sum[3] += alpha;
                area += part;
            }
        }
        if sum[3] > 0.0 {
            *target = Rgba8Pixel {
                r: (sum[0] / sum[3]).round() as u8,
                g: (sum[1] / sum[3]).round() as u8,
                b: (sum[2] / sum[3]).round() as u8,
                a: (sum[3] / area).round() as u8,
            };
        }
    }
    Some(Image::from_rgba8(out))
}

/// For a size in the window's own units.
pub fn for_scale(art: &Image, width: f32, height: f32, scale: f32) -> Option<Image> {
    scaled(art, (width * scale).round() as u32, (height * scale).round() as u32)
}
