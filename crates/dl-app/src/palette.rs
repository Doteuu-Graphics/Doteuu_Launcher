//! Colour tokens shared with the Dot ecosystem (moss green key colour, surface
//! layers instead of borders), plus the matching theme for Freya's built-in components.

use freya::prelude::*;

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
        }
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
