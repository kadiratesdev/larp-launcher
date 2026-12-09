//! Larp Launcher design system ("Dusk").
//!
//! A restrained dark-neutral UI with a single Vice-pink accent and semantic
//! status colours. Every surface, radius, spacing step and type size used by
//! the views lives here so the whole app stays visually consistent.

use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use egui::epaint::{Mesh, Vertex};
use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Painter,
    Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2, Visuals,
};
use std::path::Path;

/// Colour palette. Neutral graphite surfaces + one accent + semantic colours.
#[allow(dead_code)]
pub mod pal {
    use egui::Color32;

    // Surfaces (darkest -> lightest)
    pub const BG_CONSOLE: Color32 = Color32::from_rgb(10, 11, 14); // #0A0B0E
    pub const BG_INPUT: Color32 = Color32::from_rgb(12, 13, 17); // #0C0D11
    pub const BG_DEEP: Color32 = Color32::from_rgb(15, 16, 20); // #0F1014 app background
    pub const BG_SIDEBAR: Color32 = Color32::from_rgb(19, 20, 25); // #131419
    pub const BG_CARD: Color32 = Color32::from_rgb(23, 25, 31); // #17191F
    pub const BG_RAISED: Color32 = Color32::from_rgb(30, 33, 40); // #1E2128
    pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(37, 40, 49); // #252831

    // Lines
    pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 41, 50); // #262932
    pub const BORDER_ACTIVE: Color32 = Color32::from_rgb(56, 60, 72); // #383C48

    // Text
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(234, 235, 239); // #EAEBEF
    pub const TEXT_BODY: Color32 = Color32::from_rgb(206, 209, 216); // #CED1D8
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(155, 161, 174); // #9BA1AE
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(137, 147, 164); // #8993A4

    // Brand accent: a single, slightly desaturated Vice pink
    pub const ACCENT: Color32 = Color32::from_rgb(232, 93, 159); // #E85D9F
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(240, 119, 177); // #F077B1
    pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(207, 74, 139); // #CF4A8B

    // Semantic
    pub const SUCCESS: Color32 = Color32::from_rgb(76, 192, 132); // #4CC084
    pub const WARNING: Color32 = Color32::from_rgb(230, 179, 82); // #E6B352
    pub const DANGER: Color32 = Color32::from_rgb(232, 76, 82); // #E84C52
    pub const INFO: Color32 = Color32::from_rgb(110, 160, 232); // #6EA0E8
    pub const NEUTRAL: Color32 = TEXT_SECONDARY;

    // Legacy names kept so the views map onto semantic roles
    pub const PINK: Color32 = ACCENT;
    pub const CORAL: Color32 = ACCENT;
    pub const CYAN: Color32 = INFO;
    pub const MINT: Color32 = SUCCESS;
    pub const GOLD: Color32 = WARNING;
    pub const VIOLET: Color32 = NEUTRAL;

    pub fn with_alpha(c: Color32, a: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
    }

    pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
        let t = t.clamp(0.0, 1.0);
        let l = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
        Color32::from_rgba_unmultiplied(
            l(a.r(), b.r()),
            l(a.g(), b.g()),
            l(a.b(), b.b()),
            l(a.a(), b.a()),
        )
    }
}

/// Spacing scale (px). Use these instead of ad-hoc numbers.
#[allow(dead_code)]
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// Corner radius scale.
#[allow(dead_code)]
pub mod radius {
    pub const CHIP: u8 = 5;
    pub const CONTROL: u8 = 6;
    pub const BUTTON: u8 = 8;
    pub const CARD: u8 = 10;
}

pub fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn mono_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn body_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

static INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
static INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
static INTER_BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.ttf");

/// Bundled Inter (OFL, full Turkish coverage) for UI text, system Cascadia/Consolas
/// for monospace, Segoe UI as a glyph fallback.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "inter".to_owned(),
        FontData::from_static(INTER_REGULAR).into(),
    );
    fonts.font_data.insert(
        "inter_semibold".to_owned(),
        FontData::from_static(INTER_SEMIBOLD).into(),
    );
    fonts.font_data.insert(
        "inter_bold".to_owned(),
        FontData::from_static(INTER_BOLD).into(),
    );

    let load_font = |name: &str, candidates: &[&str], defs: &mut FontDefinitions| -> bool {
        for path in candidates {
            if Path::new(path).is_file() {
                if let Ok(bytes) = std::fs::read(path) {
                    defs.font_data
                        .insert(name.to_owned(), FontData::from_owned(bytes).into());
                    return true;
                }
            }
        }
        false
    };
    let has_mono = load_font(
        "sys_mono",
        &[
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\consola.ttf",
        ],
        &mut fonts,
    );
    let has_fallback = load_font(
        "sys_fallback",
        &[r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\arial.ttf"],
        &mut fonts,
    );

    // CJK glyphs come from a system font, always appended as a fallback (the language
    // picker shows native names such as 中文 regardless of the active language).
    let has_cjk = load_font(
            "sys_cjk",
            &[
                r"C:\Windows\Fonts\msyh.ttc",
                r"C:\Windows\Fonts\msyh.ttf",
                r"C:\Windows\Fonts\Deng.ttf",
                r"C:\Windows\Fonts\simhei.ttf",
                r"C:\Windows\Fonts\simsun.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
            ],
            &mut fonts,
        );

    let defaults = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let chain = |first: &str| -> Vec<String> {
        let mut v = vec![first.to_owned()];
        if first != "inter" {
            v.push("inter".to_owned());
        }
        if has_cjk {
            v.push("sys_cjk".to_owned());
        }
        if has_fallback {
            v.push("sys_fallback".to_owned());
        }
        v.extend(defaults.iter().cloned());
        v
    };

    fonts.families.insert(FontFamily::Proportional, chain("inter"));
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), chain("inter_semibold"));
    fonts
        .families
        .insert(FontFamily::Name("display".into()), chain("inter_bold"));

    if has_mono {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "sys_mono".to_owned());
    }

    if has_cjk {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("sys_cjk".to_owned());
    }

    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.style()).clone();
    let mut visuals = Visuals::dark();

    visuals.panel_fill = pal::BG_DEEP;
    visuals.window_fill = pal::BG_RAISED;
    visuals.extreme_bg_color = pal::BG_INPUT;
    visuals.faint_bg_color = pal::lerp(pal::BG_CARD, pal::BG_CARD_HOVER, 0.36);
    visuals.code_bg_color = pal::BG_CONSOLE;
    visuals.override_text_color = None;
    visuals.hyperlink_color = pal::ACCENT_HOVER;
    visuals.warn_fg_color = pal::WARNING;
    visuals.error_fg_color = pal::DANGER;
    visuals.text_cursor.stroke = Stroke::new(2.0, pal::ACCENT_HOVER);

    visuals.selection.bg_fill = pal::with_alpha(pal::ACCENT, 70);
    visuals.selection.stroke = Stroke::new(1.0, pal::TEXT_PRIMARY);

    let r = CornerRadius::same(radius::CONTROL);

    visuals.widgets.noninteractive.bg_fill = pal::BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = pal::BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal::BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal::TEXT_BODY);
    visuals.widgets.noninteractive.corner_radius = r;

    visuals.widgets.inactive.bg_fill = pal::BG_RAISED;
    visuals.widgets.inactive.weak_bg_fill = pal::BG_RAISED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, pal::BORDER_ACTIVE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = r;
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = pal::BG_CARD_HOVER;
    visuals.widgets.hovered.weak_bg_fill = pal::BG_CARD_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, pal::lerp(pal::BORDER_ACTIVE, pal::TEXT_SECONDARY, 0.35));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, pal::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = r;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = Color32::from_rgb(44, 48, 58);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(44, 48, 58);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, pal::with_alpha(pal::ACCENT, 180));
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = r;
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = pal::BG_RAISED;
    visuals.widgets.open.weak_bg_fill = pal::BG_RAISED;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, pal::BORDER_ACTIVE);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, pal::TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = r;

    visuals.window_corner_radius = CornerRadius::same(radius::CARD);
    visuals.window_stroke = Stroke::new(1.0, pal::BORDER_ACTIVE);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(100),
    };
    visuals.menu_corner_radius = CornerRadius::same(radius::BUTTON);
    visuals.striped = false;
    visuals.slider_trailing_fill = true;

    style.visuals = visuals;

    // Type scale: 11 / 12.5 / 13.5 / 15 / 22
    style.text_styles = [
        (TextStyle::Small, body_font(11.0)),
        (TextStyle::Body, body_font(13.5)),
        (TextStyle::Button, body_font(13.0)),
        (TextStyle::Monospace, mono_font(12.5)),
        (TextStyle::Heading, display_font(22.0)),
    ]
    .into();

    style.spacing.item_spacing = Vec2::new(space::SM, space::SM);
    style.spacing.button_padding = Vec2::new(12.0, 5.0);
    style.spacing.interact_size = Vec2::new(40.0, 26.0);
    style.spacing.window_margin = Margin::same(14);
    style.spacing.menu_margin = Margin::same(6);
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.bar_inner_margin = 4.0;
    style.spacing.scroll.floating = false;
    style.spacing.combo_width = 190.0;
    style.spacing.text_edit_width = 240.0;
    style.spacing.icon_width = 16.0;
    style.spacing.icon_spacing = 6.0;

    ctx.set_style(style);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum VectorIcon {
    Play,
    Stop,
    Hammer,
    Sliders,
    Terminal,
    Archive,
    Refresh,
    Folder,
    Check,
    Warn,
    Bolt,
    Pin,
    Trash,
    Restore,
    Download,
    External,
}

pub fn paint_icon(painter: &Painter, center: Pos2, size: f32, icon: VectorIcon, color: Color32) {
    let r = size * 0.45;
    let stroke = Stroke::new((size * 0.11).clamp(1.3, 2.2), color);
    match icon {
        VectorIcon::Play => {
            let pts = vec![
                Pos2::new(center.x - r * 0.65, center.y - r * 0.85),
                Pos2::new(center.x + r * 0.95, center.y),
                Pos2::new(center.x - r * 0.65, center.y + r * 0.85),
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        VectorIcon::Stop => {
            let rect = Rect::from_center_size(center, Vec2::splat(r * 1.45));
            painter.rect_filled(rect, CornerRadius::same(2), color);
        }
        VectorIcon::Hammer => {
            // Diagonal handle + hammer head
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.8, center.y + r * 0.8),
                    Pos2::new(center.x + r * 0.25, center.y - r * 0.25),
                ],
                Stroke::new(2.2, color),
            );
            let head = vec![
                Pos2::new(center.x - r * 0.1, center.y - r * 0.85),
                Pos2::new(center.x + r * 0.85, center.y + r * 0.1),
                Pos2::new(center.x + r * 0.45, center.y + r * 0.45),
                Pos2::new(center.x - r * 0.45, center.y - r * 0.45),
            ];
            painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
        }
        VectorIcon::Sliders => {
            for (i, knob_x) in [-0.35_f32, 0.4, -0.1].iter().enumerate() {
                let y = center.y + (i as f32 - 1.0) * r * 0.68;
                painter.line_segment(
                    [Pos2::new(center.x - r, y), Pos2::new(center.x + r, y)],
                    stroke,
                );
                painter.circle_filled(Pos2::new(center.x + r * knob_x, y), r * 0.24, color);
            }
        }
        VectorIcon::Terminal => {
            let rect = Rect::from_center_size(center, Vec2::new(r * 2.0, r * 1.6));
            painter.rect_stroke(rect, CornerRadius::same(3), stroke, StrokeKind::Middle);
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.55, center.y - r * 0.35),
                    Pos2::new(center.x - r * 0.15, center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.15, center.y),
                    Pos2::new(center.x - r * 0.55, center.y + r * 0.35),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + r * 0.05, center.y + r * 0.35),
                    Pos2::new(center.x + r * 0.6, center.y + r * 0.35),
                ],
                stroke,
            );
        }
        VectorIcon::Archive => {
            let top = Rect::from_min_max(
                Pos2::new(center.x - r, center.y - r * 0.8),
                Pos2::new(center.x + r, center.y - r * 0.3),
            );
            let body = Rect::from_min_max(
                Pos2::new(center.x - r * 0.85, center.y - r * 0.3),
                Pos2::new(center.x + r * 0.85, center.y + r * 0.85),
            );
            painter.rect_stroke(top, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.3, center.y + r * 0.22),
                    Pos2::new(center.x + r * 0.3, center.y + r * 0.22),
                ],
                stroke,
            );
        }
        VectorIcon::Refresh => {
            let steps = 14;
            let mut pts = Vec::with_capacity(steps);
            for i in 0..steps {
                let a = -0.5 + (i as f32 / (steps - 1) as f32) * 4.7;
                pts.push(Pos2::new(center.x + a.cos() * r * 0.78, center.y + a.sin() * r * 0.78));
            }
            painter.add(Shape::line(pts, stroke));
            let tip = Pos2::new(center.x + r * 0.78, center.y - r * 0.35);
            painter.line_segment([tip, Pos2::new(tip.x + r * 0.2, tip.y - r * 0.45)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x - r * 0.42, tip.y - r * 0.1)], stroke);
        }
        VectorIcon::Folder => {
            let pts = vec![
                Pos2::new(center.x - r, center.y - r * 0.65),
                Pos2::new(center.x - r * 0.2, center.y - r * 0.65),
                Pos2::new(center.x, center.y - r * 0.35),
                Pos2::new(center.x + r, center.y - r * 0.35),
                Pos2::new(center.x + r, center.y + r * 0.75),
                Pos2::new(center.x - r, center.y + r * 0.75),
                Pos2::new(center.x - r, center.y - r * 0.65),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        VectorIcon::Check => {
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.75, center.y + r * 0.05),
                    Pos2::new(center.x - r * 0.15, center.y + r * 0.65),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.15, center.y + r * 0.65),
                    Pos2::new(center.x + r * 0.85, center.y - r * 0.6),
                ],
                stroke,
            );
        }
        VectorIcon::Warn => {
            let pts = vec![
                Pos2::new(center.x, center.y - r * 0.9),
                Pos2::new(center.x + r * 0.95, center.y + r * 0.8),
                Pos2::new(center.x - r * 0.95, center.y + r * 0.8),
                Pos2::new(center.x, center.y - r * 0.9),
            ];
            painter.add(Shape::line(pts, stroke));
            painter.line_segment(
                [
                    Pos2::new(center.x, center.y - r * 0.3),
                    Pos2::new(center.x, center.y + r * 0.25),
                ],
                stroke,
            );
            painter.circle_filled(Pos2::new(center.x, center.y + r * 0.55), r * 0.13, color);
        }
        VectorIcon::Bolt => {
            let pts = vec![
                Pos2::new(center.x + r * 0.15, center.y - r * 0.95),
                Pos2::new(center.x - r * 0.65, center.y + r * 0.1),
                Pos2::new(center.x + r * 0.05, center.y + r * 0.1),
                Pos2::new(center.x - r * 0.15, center.y + r * 0.95),
                Pos2::new(center.x + r * 0.65, center.y - r * 0.1),
                Pos2::new(center.x - r * 0.05, center.y - r * 0.1),
            ];
            painter.add(Shape::line(pts, Stroke::new(1.8, color)));
        }
        VectorIcon::Pin => {
            painter.circle_stroke(Pos2::new(center.x, center.y - r * 0.25), r * 0.42, stroke);
            painter.line_segment(
                [
                    Pos2::new(center.x, center.y + r * 0.17),
                    Pos2::new(center.x, center.y + r * 0.9),
                ],
                stroke,
            );
        }
        VectorIcon::Trash => {
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.85, center.y - r * 0.55),
                    Pos2::new(center.x + r * 0.85, center.y - r * 0.55),
                ],
                stroke,
            );
            let bin = Rect::from_min_max(
                Pos2::new(center.x - r * 0.62, center.y - r * 0.55),
                Pos2::new(center.x + r * 0.62, center.y + r * 0.85),
            );
            painter.rect_stroke(bin, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.25, center.y - r * 0.85),
                    Pos2::new(center.x + r * 0.25, center.y - r * 0.85),
                ],
                stroke,
            );
        }
        VectorIcon::Restore => {
            let steps = 12;
            let mut pts = Vec::with_capacity(steps);
            for i in 0..steps {
                let a = 3.6 - (i as f32 / (steps - 1) as f32) * 4.4;
                pts.push(Pos2::new(center.x + a.cos() * r * 0.78, center.y + a.sin() * r * 0.78));
            }
            painter.add(Shape::line(pts, stroke));
            let tip = Pos2::new(center.x - r * 0.78, center.y - r * 0.25);
            painter.line_segment([tip, Pos2::new(tip.x - r * 0.2, tip.y - r * 0.45)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x + r * 0.42, tip.y - r * 0.12)], stroke);
        }
        VectorIcon::Download => {
            painter.line_segment(
                [
                    Pos2::new(center.x, center.y - r * 0.8),
                    Pos2::new(center.x, center.y + r * 0.35),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.45, center.y - r * 0.05),
                    Pos2::new(center.x, center.y + r * 0.4),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + r * 0.45, center.y - r * 0.05),
                    Pos2::new(center.x, center.y + r * 0.4),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.8, center.y + r * 0.8),
                    Pos2::new(center.x + r * 0.8, center.y + r * 0.8),
                ],
                stroke,
            );
        }
        VectorIcon::External => {
            let rect = Rect::from_min_max(
                Pos2::new(center.x - r * 0.8, center.y - r * 0.35),
                Pos2::new(center.x + r * 0.4, center.y + r * 0.8),
            );
            painter.rect_stroke(rect, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.line_segment(
                [
                    Pos2::new(center.x - r * 0.05, center.y + r * 0.05),
                    Pos2::new(center.x + r * 0.85, center.y - r * 0.85),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + r * 0.3, center.y - r * 0.85),
                    Pos2::new(center.x + r * 0.85, center.y - r * 0.85),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + r * 0.85, center.y - r * 0.85),
                    Pos2::new(center.x + r * 0.85, center.y - r * 0.3),
                ],
                stroke,
            );
        }
    }
}

#[allow(dead_code)]
pub fn paint_horizontal_gradient(
    painter: &Painter,
    rect: Rect,
    left: Color32,
    right: Color32,
) {
    let mut mesh = Mesh::default();
    let v = |pos: Pos2, color: Color32| Vertex {
        pos,
        uv: egui::epaint::WHITE_UV,
        color,
    };
    mesh.vertices.push(v(rect.left_top(), left));
    mesh.vertices.push(v(rect.right_top(), right));
    mesh.vertices.push(v(rect.right_bottom(), right));
    mesh.vertices.push(v(rect.left_bottom(), left));
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

#[allow(dead_code)]
pub fn paint_vertical_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    let v = |pos: Pos2, color: Color32| Vertex {
        pos,
        uv: egui::epaint::WHITE_UV,
        color,
    };
    mesh.vertices.push(v(rect.left_top(), top));
    mesh.vertices.push(v(rect.right_top(), top));
    mesh.vertices.push(v(rect.right_bottom(), bottom));
    mesh.vertices.push(v(rect.left_bottom(), bottom));
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

/// Horizontal gradient clipped to a rounded rectangle. Colour ramps from `from`
/// (at `start_x` px from the left) to `to` at the right edge.
pub fn paint_rounded_hgradient(
    painter: &Painter,
    rect: Rect,
    rad: f32,
    start_x: f32,
    from: Color32,
    to: Color32,
) {
    let col_at = |x: f32| -> Color32 {
        let t = ((x - rect.left() - start_x) / (rect.width() - start_x).max(1.0)).clamp(0.0, 1.0);
        pal::lerp(from, to, t)
    };
    let r = rad.min(rect.height() * 0.5).min(rect.width() * 0.5);
    let mut pts: Vec<Pos2> = Vec::new();
    let segs = 8;
    let corners = [
        (Pos2::new(rect.right() - r, rect.top() + r), -90.0_f32),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0),
        (Pos2::new(rect.left() + r, rect.bottom() - r), 90.0),
        (Pos2::new(rect.left() + r, rect.top() + r), 180.0),
    ];
    for (c, a0) in corners {
        for i in 0..=segs {
            let a = (a0 + 90.0 * i as f32 / segs as f32).to_radians();
            pts.push(Pos2::new(c.x + r * a.cos(), c.y + r * a.sin()));
        }
    }
    let mut mesh = Mesh::default();
    let center = rect.center();
    mesh.vertices.push(Vertex { pos: center, uv: egui::epaint::WHITE_UV, color: col_at(center.x) });
    for p in &pts {
        mesh.vertices.push(Vertex { pos: *p, uv: egui::epaint::WHITE_UV, color: col_at(p.x) });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % n]);
    }
    painter.add(Shape::mesh(mesh));
}

/// Plain 1px hairline divider.
pub fn divider(ui: &mut Ui) {
    let width = ui.available_width().max(10.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0, pal::BORDER_SUBTLE),
    );
}

#[allow(dead_code)]
/// Page title.
pub fn page_title(ui: &mut Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .font(display_font(22.0))
            .color(pal::TEXT_PRIMARY),
    );
}

#[allow(dead_code)]
/// Card / section heading.
pub fn section_title(ui: &mut Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .font(bold_font(14.5))
            .color(pal::TEXT_PRIMARY),
    );
}

/// Small uppercase overline label (sidebar groups).
pub fn overline(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(bold_font(10.5))
            .color(pal::TEXT_MUTED),
    );
}

/// Compact tinted badge. Colour carries the meaning (success / warning / danger / info / neutral).
pub fn status_pill(ui: &mut Ui, text: &str, tone: Color32) {
    let font = bold_font(11.0);
    let fg = pal::lerp(tone, Color32::WHITE, 0.30);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let pad = Vec2::new(8.0, 3.0);
    let size = Vec2::new(galley.size().x + pad.x * 2.0, (galley.size().y + pad.y * 2.0).max(20.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(radius::CHIP),
        pal::with_alpha(tone, 38),
    );
    ui.painter().galley(
        Pos2::new(rect.left() + pad.x, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}

/// Standard surface card. `_accent` is accepted for call-site compatibility but cards
/// are intentionally neutral; colour is reserved for state.
pub fn card<R>(
    ui: &mut Ui,
    _accent: Option<Color32>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let inner_target_w = (ui.available_width() - 34.0).max(120.0);
    let frame = egui::Frame::NONE
        .fill(pal::BG_CARD)
        .stroke(Stroke::new(1.0, pal::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(radius::CARD))
        .inner_margin(Margin::same(16));
    frame
        .show(ui, |ui| {
            ui.set_width(inner_target_w);
            add_contents(ui)
        })
        .inner
}

pub fn action_text(fill: Color32) -> Color32 {
    let rgba = egui::Rgba::from(fill);
    let luminance = 0.2126 * rgba.r() + 0.7152 * rgba.g() + 0.0722 * rgba.b();
    if luminance >= 0.179 { Color32::BLACK } else { Color32::WHITE }
}

/// Large solid action button (primary call-to-action).
/// `fill` is the button colour, `icon_col` the icon tint.
#[allow(clippy::too_many_arguments)]
pub fn primary_button(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    size: Vec2,
    fill: Color32,
    icon_col: Color32,
    icon: VectorIcon,
    enabled: bool,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let painter = ui.painter_at(rect.expand(1.0));
    let r = CornerRadius::same(radius::BUTTON);
    let bright = action_text(fill) == Color32::BLACK;

    let bg = if !enabled {
        pal::BG_RAISED
    } else if response.is_pointer_button_down_on() {
        pal::lerp(fill, Color32::BLACK, 0.12)
    } else if response.hovered() {
        pal::lerp(fill, Color32::WHITE, if bright { 0.10 } else { 0.05 })
    } else {
        fill
    };
    painter.rect_filled(rect, r, bg);
    if !bright || !enabled {
        painter.rect_stroke(
            rect,
            r,
            Stroke::new(
                1.0,
                if enabled && response.hovered() {
                    pal::BORDER_ACTIVE
                } else {
                    pal::BORDER_SUBTLE
                },
            ),
            StrokeKind::Inside,
        );
    }

    let fg = if enabled { action_text(bg) } else { pal::TEXT_MUTED };
    let sub_col = if !enabled {
        pal::TEXT_MUTED
    } else if fg == Color32::BLACK {
        fg
    } else {
        pal::TEXT_SECONDARY
    };
    let ic = if !enabled { pal::TEXT_MUTED } else if icon_col == Color32::WHITE { fg } else { icon_col };

    paint_icon(&painter, Pos2::new(rect.left() + 26.0, rect.center().y), 18.0, icon, ic);
    let tx = rect.left() + 48.0;
    if let Some(sub) = subtitle {
        painter.text(
            Pos2::new(tx, rect.center().y - 8.5),
            Align2::LEFT_CENTER,
            title,
            bold_font(15.0),
            fg,
        );
        painter.text(
            Pos2::new(tx, rect.center().y + 10.0),
            Align2::LEFT_CENTER,
            sub,
            body_font(11.5),
            sub_col,
        );
    } else {
        painter.text(
            Pos2::new(tx, rect.center().y),
            Align2::LEFT_CENTER,
            title,
            bold_font(15.0),
            fg,
        );
    }

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// Neutral secondary button with a tinted icon.
pub fn secondary_button(
    ui: &mut Ui,
    label: &str,
    size: Vec2,
    icon_col: Color32,
    icon: VectorIcon,
    enabled: bool,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let painter = ui.painter_at(rect.expand(1.0));
    let r = CornerRadius::same(radius::BUTTON);

    let fill = if !enabled {
        pal::BG_CARD
    } else if response.is_pointer_button_down_on() {
        pal::BG_RAISED
    } else if response.hovered() {
        pal::BG_CARD_HOVER
    } else {
        pal::BG_RAISED
    };
    let stroke = if enabled && response.hovered() {
        pal::BORDER_ACTIVE
    } else {
        pal::BORDER_SUBTLE
    };
    painter.rect_filled(rect, r, fill);
    painter.rect_stroke(rect, r, Stroke::new(1.0, stroke), StrokeKind::Inside);

    let fg = if enabled { pal::TEXT_PRIMARY } else { pal::TEXT_MUTED };
    let ic = if enabled { icon_col } else { pal::TEXT_MUTED };
    paint_icon(&painter, Pos2::new(rect.left() + 22.0, rect.center().y), 16.0, icon, ic);
    painter.text(
        Pos2::new(rect.left() + 40.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        bold_font(13.0),
        fg,
    );

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// Underline-style tab used for sub-navigation in Parametreler / Araçlar.
pub fn tab_button(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let font = bold_font(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, pal::TEXT_PRIMARY);
    let size = Vec2::new(galley.size().x + 20.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let col = if selected {
        pal::TEXT_PRIMARY
    } else if response.hovered() {
        pal::TEXT_BODY
    } else {
        pal::TEXT_SECONDARY
    };
    if response.hovered() && !selected {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(0.0, 3.0)),
            CornerRadius::same(radius::CONTROL),
            pal::BG_CARD,
        );
    }
    ui.painter().galley_with_override_text_color(
        Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y * 0.5 - 1.0),
        galley,
        col,
    );
    if selected {
        let bar = Rect::from_min_max(
            Pos2::new(rect.left() + 8.0, rect.bottom() - 2.0),
            Pos2::new(rect.right() - 8.0, rect.bottom()),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(1), pal::ACCENT);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// Dashboard header: product name, live state and the facts that matter
/// (active build, branch, fixed exe name). Calm surface with one soft accent wash.
#[allow(clippy::too_many_arguments)]
pub fn paint_status_header(
    ui: &mut Ui,
    active_sha: &str,
    active_exe: &str,
    branch: &str,
    commits_ahead: Option<usize>,
    is_game_running: bool,
    is_building: bool,
    time: f64,
) {
    let width = ui.available_width().max(320.0);
    let height = 104.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    let r = CornerRadius::same(radius::CARD + 2);

    painter.rect_filled(rect, r, pal::BG_CARD);
    // Single tasteful nod to Vice: a soft dusk-pink wash fading in towards the right edge.
    paint_rounded_hgradient(
        &painter,
        rect.shrink(1.0),
        (radius::CARD + 1) as f32,
        width * 0.42,
        pal::with_alpha(pal::ACCENT, 0),
        pal::with_alpha(pal::ACCENT, 30),
    );
    painter.rect_stroke(rect, r, Stroke::new(1.0, pal::BORDER_SUBTLE), StrokeKind::Inside);

    // Left: title + subtitle
    let x = rect.left() + 22.0;
    painter.text(
        Pos2::new(x, rect.top() + 30.0),
        Align2::LEFT_CENTER,
        tr("Larp Launcher"),
        display_font(24.0),
        pal::TEXT_PRIMARY,
    );
    painter.text(
        Pos2::new(x, rect.top() + 55.0),
        Align2::LEFT_CENTER,
        tr("larpcity/larp için canlı derleyici ve başlatıcı"),
        body_font(12.5),
        pal::TEXT_SECONDARY,
    );

    // Bottom row: key/value facts
    let mut fx = x;
    let fy = rect.bottom() - 22.0;
    let mut fact = |label: &str, value: &str| {
        let lg = painter.layout_no_wrap(label.to_string(), body_font(11.5), pal::TEXT_MUTED);
        let lw = lg.size().x;
        painter.galley(Pos2::new(fx, fy - lg.size().y * 0.5), lg, pal::TEXT_MUTED);
        let vg = painter.layout_no_wrap(value.to_string(), mono_font(12.0), pal::TEXT_BODY);
        let vw = vg.size().x;
        painter.galley(
            Pos2::new(fx + lw + 6.0, fy - vg.size().y * 0.5),
            vg,
            pal::TEXT_BODY,
        );
        fx += lw + vw + 26.0;
    };
    fact(tr("Aktif sürüm"), active_sha);
    fact(tr("Dal"), branch);
    fact("Exe", active_exe);

    // Right: live state indicator
    let (state, tone) = if is_game_running {
        (tr("Oyun çalışıyor").to_string(), pal::SUCCESS)
    } else if is_building {
        (tr("Derleniyor").to_string(), pal::INFO)
    } else {
        match commits_ahead {
            Some(n) if n > 0 => (tf!("{0} yeni commit", n), pal::WARNING),
            Some(_) => (tr("Güncel").to_string(), pal::SUCCESS),
            None => (tr("Durum bilinmiyor").to_string(), pal::TEXT_MUTED),
        }
    };
    let sg = painter.layout_no_wrap(state, bold_font(13.0), pal::TEXT_PRIMARY);
    let chip_w = sg.size().x + 40.0;
    let chip = Rect::from_min_size(
        Pos2::new(rect.right() - 20.0 - chip_w, rect.top() + 18.0),
        Vec2::new(chip_w, 30.0),
    );
    painter.rect_filled(chip, CornerRadius::same(15), pal::with_alpha(tone, 26));
    let dot = Pos2::new(chip.left() + 16.0, chip.center().y);
    if is_game_running || is_building {
        let pulse = ((time * 2.4).sin() * 0.5 + 0.5) as f32;
        painter.circle_filled(dot, 4.0 + pulse * 3.5, pal::with_alpha(tone, (70.0 * (1.0 - pulse)) as u8));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    painter.circle_filled(dot, 4.0, tone);
    painter.galley(
        Pos2::new(chip.left() + 28.0, chip.center().y - sg.size().y * 0.5),
        sg,
        pal::TEXT_PRIMARY,
    );
}


pub fn load_png_icon(bytes: &[u8]) -> egui::IconData {
    load_png_rgba(bytes, |rgba, width, height| egui::IconData { rgba, width, height })
}

pub fn load_png_color_image(bytes: &[u8]) -> egui::ColorImage {
    load_png_rgba(bytes, |rgba, width, height| {
        egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba)
    })
}

fn load_png_rgba<T>(bytes: &[u8], finish: impl FnOnce(Vec<u8>, u32, u32) -> T) -> T {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("png header");
    let mut buf = vec![0; reader.output_buffer_size().expect("png buffer size")];
    let info = reader.next_frame(&mut buf).expect("png frame");
    let width = info.width;
    let height = info.height;
    let used = info.buffer_size();
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..used].to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for chunk in buf[..used].chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        other => panic!("unsupported png color type: {other:?}"),
    };
    finish(rgba, width, height)
}

fn flamingo_texture(ui: &Ui) -> egui::TextureHandle {
    let key = egui::Id::new("flamingo_sidebar_mark");
    if let Some(tex) = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return tex;
    }
    let image = load_png_color_image(include_bytes!("../assets/icon/flamingo-mark-256.png"));
    let tex = ui.ctx().load_texture(
        "flamingo_sidebar_mark",
        image,
        egui::TextureOptions::LINEAR,
    );
    ui.ctx().data_mut(|d| d.insert_temp(key, tex.clone()));
    tex
}

/// Cached flamingo mark (bird only, no rounded square) for the sidebar brand.
pub fn flamingo_sidebar_logo(ui: &mut Ui, size: f32) {
    let tex = flamingo_texture(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_flamingo(ui, rect, &tex);
}

/// Draw the flamingo into an existing rect. Does not allocate, so it cannot widen the parent.
pub fn paint_flamingo(ui: &Ui, rect: Rect, tex: &egui::TextureHandle) {
    ui.painter().image(
        tex.id(),
        rect,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

pub fn flamingo_handle(ui: &Ui) -> egui::TextureHandle {
    flamingo_texture(ui)
}
