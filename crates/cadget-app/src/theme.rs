//! Light and dark themes: the colours of the floating cards, egui's own
//! visuals for both, and the viewport palette that goes with each.

use crate::lang::tr;
use cadget_render::Palette;
use eframe::egui::{self, Color32, CornerRadius, Margin, Shadow, Stroke, Theme};

/// Which theme the user picked. `System` follows the desktop setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "system" => Some(ThemeChoice::System),
            "light" => Some(ThemeChoice::Light),
            "dark" => Some(ThemeChoice::Dark),
            _ => None,
        }
    }

    /// The next choice for the theme button: System → Light → Dark → System.
    pub fn next(self) -> Self {
        match self {
            ThemeChoice::System => ThemeChoice::Light,
            ThemeChoice::Light => ThemeChoice::Dark,
            ThemeChoice::Dark => ThemeChoice::System,
        }
    }

    pub fn preference(self) -> egui::ThemePreference {
        match self {
            ThemeChoice::System => egui::ThemePreference::System,
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::System => tr!("System"),
            ThemeChoice::Light => tr!("Light"),
            ThemeChoice::Dark => tr!("Dark"),
        }
    }
}

/// Colours of the UI around the viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub icon: Color32,
    pub disabled: Color32,
    pub card: Color32,
    pub card_border: Color32,
    pub line: Color32,
    pub hover: Color32,
    pub field: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub sel_row: Color32,
    pub ok: Color32,
    pub ok_text: Color32,
    pub warn: Color32,
    pub tip_bg: Color32,
    pub tip_text: Color32,
    pub tip_key: Color32,
    pub axes: [Color32; 3],
    pub shadow: Shadow,
}

const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl Colors {
    pub fn of(theme: Theme) -> Self {
        match theme {
            Theme::Dark => Colors {
                text: rgb(0xE6E8EB),
                muted: rgb(0x9AA1AB),
                faint: rgb(0x7A818B),
                icon: rgb(0xC9CDD3),
                disabled: rgb(0x5E646D),
                card: rgb(0x1C1F23),
                card_border: rgb(0x30343A),
                line: rgb(0x33373D),
                hover: rgb(0x2A2E34),
                field: rgb(0x25282D),
                accent: rgb(0xF0A63C),
                on_accent: rgb(0x1B1D21),
                accent_soft: Color32::from_rgba_unmultiplied(240, 166, 60, 41),
                accent_text: rgb(0xF5BE6E),
                sel_row: rgb(0x3A3226),
                ok: rgb(0x4CC27A),
                ok_text: rgb(0x5FCB88),
                warn: rgb(0xF2B84B),
                tip_bg: rgb(0xE6E8EB),
                tip_text: rgb(0x1B1D21),
                tip_key: rgb(0x5E646D),
                axes: [rgb(0xF0716B), rgb(0x6CC981), rgb(0x8FB0F2)],
                shadow: Shadow {
                    offset: [0, 4],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_black_alpha(90),
                },
            },
            Theme::Light => Colors {
                text: rgb(0x1F2329),
                muted: rgb(0x5F6672),
                faint: rgb(0x8A919C),
                icon: rgb(0x3A3F47),
                disabled: rgb(0xA3A9B3),
                card: rgb(0xFFFFFF),
                card_border: rgb(0xE6E8EC),
                line: rgb(0xE3E6EA),
                hover: rgb(0xF0F2F5),
                field: rgb(0xFFFFFF),
                accent: rgb(0x2F6FEB),
                on_accent: rgb(0xFFFFFF),
                accent_soft: rgb(0xE3ECFD),
                accent_text: rgb(0x1F4FB8),
                sel_row: rgb(0xE3ECFD),
                ok: rgb(0x2E9B55),
                ok_text: rgb(0x1E7A41),
                warn: rgb(0xB86E00),
                tip_bg: rgb(0x1F2329),
                tip_text: rgb(0xFFFFFF),
                tip_key: rgb(0xAEB4BD),
                axes: [rgb(0xC9302A), rgb(0x237A38), rgb(0x2852B0)],
                shadow: Shadow {
                    offset: [0, 3],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(28),
                },
            },
        }
    }

    /// A floating card: filled, rounded, with a hairline and a soft shadow.
    pub fn card(&self) -> egui::Frame {
        egui::Frame::new()
            .fill(self.card)
            .stroke(Stroke::new(1.0, self.card_border))
            .corner_radius(CornerRadius::same(12))
            .shadow(self.shadow)
            .inner_margin(Margin::same(6))
    }
}

/// The viewport colours for `theme`.
pub fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => Palette::dark(),
        Theme::Light => Palette::light(),
    }
}

/// egui's widgets, menus and windows in the colours of `theme`.
pub fn visuals(theme: Theme) -> egui::Visuals {
    let c = Colors::of(theme);
    let mut v = match theme {
        Theme::Dark => egui::Visuals::dark(),
        Theme::Light => egui::Visuals::light(),
    };
    v.override_text_color = Some(c.text);
    v.panel_fill = c.card;
    v.window_fill = c.card;
    v.extreme_bg_color = c.field;
    v.faint_bg_color = c.hover;
    v.window_stroke = Stroke::new(1.0, c.card_border);
    v.window_shadow = c.shadow;
    v.popup_shadow = c.shadow;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.selection.bg_fill = c.accent_soft;
    v.selection.stroke = Stroke::new(1.0, c.accent);
    v.hyperlink_color = c.accent;
    v.warn_fg_color = c.warn;
    let radius = CornerRadius::same(6);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, c.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, c.text);
    w.noninteractive.bg_fill = c.card;
    for (state, fill) in [
        (&mut w.inactive, c.card),
        (&mut w.hovered, c.hover),
        (&mut w.active, c.accent_soft),
        (&mut w.open, c.hover),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.corner_radius = radius;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0, c.text);
    }
    w.inactive.bg_fill = c.field;
    w.inactive.bg_stroke = Stroke::new(1.0, c.line);
    w.hovered.bg_stroke = Stroke::new(1.0, c.line);
    w.active.bg_stroke = Stroke::new(1.0, c.accent);
    v
}

/// egui's fonts, plus the one with arrows for the proportional text too.
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let text = fonts.families.entry(egui::FontFamily::Proportional);
    text.or_default().push("Hack".into());
    fonts
}

/// Installs the visuals of both themes and the user's choice.
pub fn install(ctx: &egui::Context, choice: ThemeChoice) {
    ctx.set_fonts(fonts());
    for theme in [Theme::Light, Theme::Dark] {
        ctx.set_visuals_of(theme, visuals(theme));
    }
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 4.0);
        s.spacing.menu_margin = Margin::same(6);
        s.interaction.tooltip_delay = 0.3;
    });
    ctx.set_theme(choice.preference());
    // Where the windowing system does not report the desktop's theme
    // (Wayland), "System" falls back to what the desktop portal says.
    if let Some(t) = desktop_theme() {
        ctx.options_mut(|o| o.fallback_theme = t);
    }
}

/// The desktop's light or dark preference from the XDG desktop portal
/// (`org.freedesktop.appearance color-scheme`), asked once via `gdbus`.
#[cfg(target_os = "linux")]
fn desktop_theme() -> Option<Theme> {
    let out = std::process::Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--timeout",
            "1",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.Settings.ReadOne",
            "org.freedesktop.appearance",
            "color-scheme",
        ])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_color_scheme(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(not(target_os = "linux"))]
fn desktop_theme() -> Option<Theme> {
    None
}

/// Reads the portal's answer, e.g. `(<uint32 1>,)`: 1 prefers dark,
/// 2 prefers light, 0 has no preference.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_color_scheme(reply: &str) -> Option<Theme> {
    let n = reply.split("uint32").nth(1)?;
    let digits: String = n
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    match digits.parse::<u32>().ok()? {
        1 => Some(Theme::Dark),
        2 => Some(Theme::Light),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portals_color_scheme_reply_is_read() {
        assert_eq!(parse_color_scheme("(<uint32 1>,)\n"), Some(Theme::Dark));
        assert_eq!(parse_color_scheme("(<<uint32 2>>,)"), Some(Theme::Light));
        assert_eq!(parse_color_scheme("(<uint32 0>,)"), None);
        assert_eq!(parse_color_scheme(""), None);
    }

    #[test]
    fn theme_choices_round_trip_and_cycle() {
        for c in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
            assert_eq!(ThemeChoice::parse(c.as_str()), Some(c));
            assert_eq!(c.next().next().next(), c);
            assert_ne!(c.next(), c);
        }
        assert_eq!(ThemeChoice::parse("blue"), None);
    }

    /// WCAG contrast ratio of two colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let l = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_on_cards_is_readable_in_both_themes() {
        for theme in [Theme::Light, Theme::Dark] {
            let c = Colors::of(theme);
            for (name, fg, bg) in [
                ("text", c.text, c.card),
                ("muted", c.muted, c.card),
                ("accent text", c.accent_text, c.card),
                ("ok text", c.ok_text, c.card),
                ("tooltip", c.tip_text, c.tip_bg),
                ("on accent", c.on_accent, c.accent),
                ("selected row", c.text, c.sel_row),
            ] {
                let r = contrast(fg, bg);
                assert!(r >= 4.5, "{theme:?} {name}: {r:.2}");
            }
        }
    }
}
