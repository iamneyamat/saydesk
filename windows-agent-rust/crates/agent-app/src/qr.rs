//! Pairing QR code rendered for Slint. Black modules on white with a
//! quiet zone, never tinted, so phone cameras read it easily.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

pub fn qr_image(payload: &str) -> Option<Image> {
    let code = qrcode::QrCode::new(payload.as_bytes()).ok()?;
    let modules = code.width();
    let colors = code.to_colors();
    let quiet = 4usize;
    let total = modules + quiet * 2;
    let scale = (268 / total).max(1);
    let size = (total * scale) as u32;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let slice = buffer.make_mut_slice();
    for px in slice.iter_mut() {
        *px = Rgba8Pixel {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
    }
    for y in 0..modules {
        for x in 0..modules {
            if colors[y * modules + x] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        slice[py * size as usize + px] = Rgba8Pixel {
                            r: 0,
                            g: 0,
                            b: 0,
                            a: 255,
                        };
                    }
                }
            }
        }
    }
    Some(Image::from_rgba8(buffer))
}
