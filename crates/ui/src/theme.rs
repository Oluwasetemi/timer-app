//! Colours. The housing is the pink of the sheet this app was first sketched on; the flaps and
//! the ink are one deep aubergine. Red is kept for warnings and for time being up.

use gpui_kit::{
    App, Hsla,
    component::{ActiveTheme as _, Theme, ThemeMode},
    px, rgb,
};

#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// Around the clock.
    pub housing: Hsla,
    /// The side panes and dialogs.
    pub sheet: Hsla,
    /// A selected or hovered row on a sheet.
    pub raised: Hsla,
    pub line: Hsla,
    pub ink: Hsla,
    pub quiet: Hsla,
    pub flap: Hsla,
    pub flap_low: Hsla,
    pub numeral: Hsla,
    /// The filled button, and what is written on it.
    pub button: Hsla,
    pub on_button: Hsla,
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

fn light() -> Tokens {
    Tokens {
        housing: hex(0xE9C3C9),
        sheet: hex(0xF8E9EA),
        raised: hex(0xEED2D6),
        line: hex(0xD6A6AF),
        ink: hex(0x2D2333),
        quiet: hex(0x66485A),
        flap: hex(0x2D2333),
        flap_low: hex(0x261D2C),
        numeral: hex(0xFDF6F5),
        button: hex(0x2D2333),
        on_button: hex(0xFDF6F5),
    }
}

/// Also the projector's palette in either mode: a bright screen outshines whoever is speaking.
pub fn dark() -> Tokens {
    Tokens {
        housing: hex(0x33273A),
        sheet: hex(0x241B29),
        raised: hex(0x3D2F45),
        line: hex(0x55435E),
        ink: hex(0xF6E6E8),
        quiet: hex(0xC3A3B0),
        flap: hex(0x18111C),
        flap_low: hex(0x130D16),
        numeral: hex(0xF6D3D8),
        button: hex(0xF0C3CA),
        on_button: hex(0x2D2333),
    }
}

impl Tokens {
    /// The same palette with the housing turned red. The flaps stay dark, so the time is as easy
    /// to read as before.
    pub fn alarmed(self, alarm: bool) -> Self {
        if !alarm {
            return self;
        }
        Self {
            housing: hex(0xB3122B),
            line: hex(0xE98997),
            ink: hex(0xFFFFFF),
            quiet: hex(0xFFE1E4),
            button: hex(0xFFFFFF),
            on_button: hex(0x8A0C20),
            ..self
        }
    }
}

pub fn tokens(cx: &App) -> Tokens {
    if cx.theme().is_dark() {
        dark()
    } else {
        light()
    }
}

/// Switch mode and push the palette into the toolkit, so its inputs, menus and dialogs match.
pub fn apply(is_dark: bool, cx: &mut App) {
    let mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    let t = if is_dark { dark() } else { light() };
    Theme::update(cx, |theme| {
        theme.radius = px(6.);
        theme.radius_lg = px(10.);
        let c = &mut theme.colors;
        c.background = t.sheet;
        c.foreground = t.ink;
        c.border = t.line;
        c.input = t.line;
        c.ring = t.ink;
        c.caret = t.ink;
        c.selection = t.line;
        c.muted = t.raised;
        c.muted_foreground = t.quiet;
        c.accent = t.raised;
        c.accent_foreground = t.ink;
        c.secondary = t.raised;
        c.secondary_hover = t.line;
        c.secondary_active = t.line;
        c.secondary_foreground = t.ink;
        c.primary = t.button;
        c.primary_hover = t.button.opacity(0.88);
        c.primary_active = t.button.opacity(0.78);
        c.primary_foreground = t.on_button;
        c.button_primary = t.button;
        c.button_primary_hover = t.button.opacity(0.88);
        c.button_primary_active = t.button.opacity(0.78);
        c.button_primary_foreground = t.on_button;
        c.popover = t.sheet;
        c.popover_foreground = t.ink;
        c.title_bar = t.sheet;
        c.title_bar_border = t.line;
        c.sidebar = t.sheet;
        c.sidebar_foreground = t.ink;
        c.sidebar_accent = t.raised;
        c.sidebar_accent_foreground = t.ink;
        c.sidebar_border = t.line;
        c.status_bar = t.sheet;
        c.status_bar_border = t.line;
        c.progress_bar = t.ink;
        c.link = t.ink;
        c.button = t.sheet;
        c.button_hover = t.raised;
        c.button_active = t.line;
        c.button_foreground = t.ink;
        c.danger = if is_dark {
            hex(0xFF9AA8)
        } else {
            hex(0xA50F26)
        };
        c.overlay = hex(0x18111C).opacity(0.45);
    });
}
