//! The colour themes. `ui/theme.slint` holds the default one (graphite
//! with a petrol accent); the others are written over it from here, for
//! every window that has its own copy of the `Theme` global.

use slint::Color;

use crate::Theme;

/// What Settings and the setup offer.
pub const THEMES: [&str; 4] = ["Dark", "Light", "Blue", "Clay"];

/// A saved name from an older version still means something.
pub fn known(name: &str) -> &'static str {
    THEMES.into_iter().find(|t| *t == name).unwrap_or("Dark")
}

fn hex(value: u32) -> Color {
    Color::from_rgb_u8((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

struct Ground {
    bg: u32,
    rail: u32,
    card: u32,
    border: u32,
    text: u32,
    text_2: u32,
    dim: u32,
    faint: u32,
    ghost: u32,
    ghost_hover: u32,
    field: u32,
    raised: u32,
    success: u32,
    warning: u32,
    danger_text: u32,
}

const DARK: Ground = Ground {
    bg: 0x141517, rail: 0x191b1d, card: 0x1d1f22, border: 0x303438,
    text: 0xf4f5f5, text_2: 0xdfe2e3, dim: 0xa5abaf, faint: 0x8d9499,
    ghost: 0x25282b, ghost_hover: 0x2e3236, field: 0x191b1d, raised: 0x3b4045,
    success: 0x8fd6a4, warning: 0xf0c674, danger_text: 0xf5a3a0,
};
const LIGHT: Ground = Ground {
    bg: 0xfafafa, rail: 0xf1f2f2, card: 0xffffff, border: 0xdadddf,
    text: 0x17191b, text_2: 0x2a2e31, dim: 0x51585d, faint: 0x5f676d,
    ghost: 0xeaebec, ghost_hover: 0xdfe2e3, field: 0xffffff, raised: 0xffffff,
    success: 0x1b7a3d, warning: 0x9a5b06, danger_text: 0xb3261e,
};

/// Accent, hover, readable tint, button, button under the mouse.
type Accent = [u32; 5];
const PETROL: Accent = [0x1f9e9b, 0x37b5b1, 0x86d3cf, 0x0e7c7a, 0x0b6b69];
const PETROL_ON_LIGHT: Accent = [0x0e7c7a, 0x0b6b69, 0x0b6b69, 0x0e7c7a, 0x0b6b69];
const BLUE: Accent = [0x4b86d8, 0x6a9de3, 0xa9c8f2, 0x2f66b5, 0x28579b];
const CLAY: Accent = [0xc26b45, 0xd3815c, 0xe9b59c, 0xa34e2b, 0x8c4224];

fn parts(name: &str) -> (&'static Ground, &'static Accent) {
    match known(name) {
        "Light" => (&LIGHT, &PETROL_ON_LIGHT),
        "Blue" => (&DARK, &BLUE),
        "Clay" => (&DARK, &CLAY),
        _ => (&DARK, &PETROL),
    }
}

/// Write a theme into one window.
pub fn apply(t: &Theme, name: &str) {
    let (g, a) = parts(name);
    t.set_dark(known(name) != "Light");
    t.set_bg(hex(g.bg));
    t.set_rail(hex(g.rail));
    t.set_card(hex(g.card));
    t.set_border(hex(g.border));
    t.set_text(hex(g.text));
    t.set_text_2(hex(g.text_2));
    t.set_dim(hex(g.dim));
    t.set_faint(hex(g.faint));
    t.set_ghost(hex(g.ghost));
    t.set_ghost_hover(hex(g.ghost_hover));
    t.set_field(hex(g.field));
    t.set_raised(hex(g.raised));
    t.set_success(hex(g.success));
    t.set_warning(hex(g.warning));
    t.set_danger_text(hex(g.danger_text));
    t.set_accent(hex(a[0]));
    t.set_accent_hover(hex(a[1]));
    t.set_accent_soft(hex(a[2]));
    t.set_primary(hex(a[3]));
    t.set_primary_hover(hex(a[4]));
    t.set_on_primary(hex(0xffffff));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(value: u32) -> f64 {
        let part = |shift: u32| {
            let c = ((value >> shift) & 0xff) as f64 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    }
    fn contrast(a: u32, b: u32) -> f64 {
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Every text colour can be read on every ground it stands on.
    #[test]
    fn text_is_readable_in_every_theme() {
        for name in THEMES {
            let (g, a) = parts(name);
            for ground in [g.bg, g.rail, g.card, g.ghost, g.field] {
                for text in [g.text, g.text_2, g.dim, g.faint, g.success, g.warning, g.danger_text, a[2]] {
                    let ratio = contrast(text, ground);
                    assert!(ratio >= 4.5, "{name}: {text:06x} on {ground:06x} is {ratio:.2}");
                }
            }
            assert!(contrast(g.text, g.raised) >= 4.5, "{name}: a chosen one");
            for button in [a[3], a[4]] {
                assert!(contrast(0xffffff, button) >= 4.5, "{name}: white on {button:06x}");
            }
        }
    }

    #[test]
    fn a_name_from_an_older_version_is_the_default() {
        assert_eq!(known("Teal"), "Dark");
        assert_eq!(known("Light"), "Light");
    }
}
