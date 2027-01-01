//! Colour tokens shared with the Dot ecosystem (moss green key colour, surface
//! layers instead of borders), plus the matching theme for Freya's built-in components.

use freya::prelude::*;

/// WCAG relative luminance
fn luminance(c: (u8, u8, u8)) -> f32 {
    let ch = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
}

/// The palette for a theme, with the brand accent (`dl_core::brand`) when it was changed
pub fn themed(dark: bool) -> Palette {
    use dl_core::brand::{ACCENT_DARK, ACCENT_LIGHT};
    let (p, accent, default) = if dark {
        (Palette::dark(), ACCENT_DARK, (143, 192, 112))
    } else {
        (Palette::light(), ACCENT_LIGHT, (75, 122, 53))
    };
    // the hand-tuned default keeps its exact tones; another accent derives them
    if accent == default { p } else { p.with_accent(accent) }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color,
    pub sidebar: Color,
    pub surface: Color,
    pub surface_2: Color,
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    pub key: Color,
    pub key_hover: Color,
    pub key_soft: Color,
    pub key_text: Color,
    pub on_key: Color,
    pub danger: Color,
    /// Translucent fill for controls drawn over images (top bar, chips).
    pub glass: Color,
    pub glass_strong: Color,
    /// Server-online dot.
    pub online: Color,
    /// Maintenance
    pub warn: Color,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: Color::from_rgb(18, 20, 17),
            sidebar: Color::from_rgb(23, 26, 22),
            surface: Color::from_rgb(30, 34, 28),
            surface_2: Color::from_rgb(40, 45, 37),
            line: Color::from_rgb(52, 58, 48),
            text: Color::from_rgb(236, 237, 231),
            muted: Color::from_rgb(163, 169, 156),
            key: Color::from_rgb(143, 192, 112),
            key_hover: Color::from_rgb(160, 207, 128),
            key_soft: Color::from_rgb(38, 51, 30),
            key_text: Color::from_rgb(181, 220, 155),
            on_key: Color::from_rgb(20, 30, 14),
            danger: Color::from_rgb(240, 128, 112),
            glass: Color::from_rgb(255, 255, 255).with_a(20),
            glass_strong: Color::from_rgb(255, 255, 255).with_a(38),
            online: Color::from_rgb(120, 220, 120),
            warn: Color::from_rgb(244, 190, 92),
        }
    }

    /// Key colours from one accent colour: `dl_core::brand` or the server list's `branding.accentColor`
    pub fn with_accent(mut self, c: (u8, u8, u8)) -> Self {
        let mix = |a: (u8, u8, u8), b: (u8, u8, u8), t: f32| {
            let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
            Color::from_rgb(f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
        };
        let (white, black) = ((255, 255, 255), (0, 0, 0));
        let bg = if self.dark { (18, 20, 17) } else { (246, 245, 240) };
        self.key = Color::from_rgb(c.0, c.1, c.2);
        if self.dark {
            self.key_hover = mix(c, white, 0.12);
            self.key_soft = mix(bg, c, 0.18);
            self.key_text = mix(c, white, 0.35);
        } else {
            self.key_hover = mix(c, black, 0.15);
            self.key_soft = mix(bg, c, 0.14);
            self.key_text = mix(c, black, 0.35);
        }
        self.on_key = if luminance(c) > 0.45 { Color::from_rgb(20, 24, 18) } else { Color::from_rgb(255, 255, 255) };
        self
    }

    /// An accent is used only when it stands out from the background (contrast 3:1 or more),
    /// as MANIFEST_V1 §7.4 asks of `branding.accentColor`
    pub fn accent_readable(dark: bool, c: (u8, u8, u8)) -> bool {
        let bg = if dark { luminance((18, 20, 17)) } else { luminance((246, 245, 240)) };
        let fg = luminance(c);
        let (hi, lo) = if fg > bg { (fg, bg) } else { (bg, fg) };
        (hi + 0.05) / (lo + 0.05) >= 3.0
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: Color::from_rgb(246, 245, 240),
            sidebar: Color::from_rgb(238, 237, 230),
            surface: Color::from_rgb(255, 255, 255),
            surface_2: Color::from_rgb(238, 237, 230),
            line: Color::from_rgb(221, 220, 211),
            text: Color::from_rgb(27, 29, 25),
            muted: Color::from_rgb(93, 98, 88),
            key: Color::from_rgb(75, 122, 53),
            key_hover: Color::from_rgb(63, 106, 44),
            key_soft: Color::from_rgb(227, 236, 217),
            key_text: Color::from_rgb(47, 83, 32),
            on_key: Color::from_rgb(255, 255, 255),
            danger: Color::from_rgb(180, 58, 40),
            glass: Color::from_rgb(0, 0, 0).with_a(14),
            glass_strong: Color::from_rgb(0, 0, 0).with_a(28),
            online: Color::from_rgb(40, 150, 60),
            warn: Color::from_rgb(168, 106, 8),
        }
    }

    /// Freya component theme (inputs, switches, segmented buttons) in our colours.
    pub fn component_theme(&self) -> Theme {
        let mut theme = if self.dark { dark_theme() } else { light_theme() };
        let c = &mut theme.colors;
        c.primary = self.key;
        c.secondary = self.key_hover;
        c.tertiary = self.key_text;
        c.background = self.bg;
        c.surface_primary = self.surface;
        c.surface_secondary = self.surface_2;
        c.surface_tertiary = self.line;
        c.border = self.line;
        c.border_focus = self.key;
        c.text_primary = self.text;
        c.text_secondary = self.muted;
        c.text_placeholder = self.muted;
        c.focus = self.key;
        theme
    }
}
