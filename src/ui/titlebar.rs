//! Custom frameless title bar: brand, page label, minimize / close.
use crate::app::{LarpLauncherApp, NavTab};
use crate::theme::{self, body_font, bold_font, mono_font, pal};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

pub const TITLEBAR_HEIGHT: f32 = 36.0;
const BTN_W: f32 = 46.0;

pub fn show_titlebar(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    egui::TopBottomPanel::top("larp_titlebar")
        .exact_height(TITLEBAR_HEIGHT)
        .frame(egui::Frame::NONE.fill(pal::BG_SIDEBAR))
        .show(ctx, |ui| {
            let bar = ui.max_rect();

            // Whole bar is the drag handle; buttons are laid on top and take their own clicks.
            let drag = ui.interact(bar, egui::Id::new("larp_titlebar_drag"), Sense::click_and_drag());
            if drag.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            // Bottom hairline
            ui.painter().line_segment(
                [bar.left_bottom(), bar.right_bottom()],
                Stroke::new(1.0, pal::BORDER_SUBTLE),
            );

            // Brand
            let mut x = bar.left() + 14.0;
            let logo_rect = Rect::from_min_size(
                Pos2::new(x, bar.center().y - 10.0),
                Vec2::splat(20.0),
            );
            let mut logo_ui = ui.new_child(egui::UiBuilder::new().max_rect(logo_rect));
            theme::flamingo_sidebar_logo(&mut logo_ui, 20.0);
            x += 20.0 + 8.0;

            let title = ui.painter().layout_no_wrap(
                "Larp Launcher".to_string(),
                bold_font(12.5),
                pal::TEXT_PRIMARY,
            );
            let tw = title.size().x;
            ui.painter().galley(
                Pos2::new(x, bar.center().y - title.size().y * 0.5),
                title,
                pal::TEXT_PRIMARY,
            );
            x += tw + 10.0;

            let page = match app.active_tab {
                NavTab::Dashboard => "Ana ekran",
                NavTab::Build => "Derleme",
                NavTab::Settings => "Parametreler",
                NavTab::Tools => "Loglar ve araçlar",
            };
            ui.painter().text(
                Pos2::new(x, bar.center().y),
                Align2::LEFT_CENTER,
                format!("/  {page}"),
                body_font(12.0),
                pal::TEXT_MUTED,
            );
            ui.painter().text(
                Pos2::new(bar.right() - BTN_W * 2.0 - 12.0, bar.center().y),
                Align2::RIGHT_CENTER,
                concat!("v", env!("CARGO_PKG_VERSION")),
                mono_font(10.5),
                pal::TEXT_MUTED,
            );

            // Window buttons (right aligned)
            let close_rect = Rect::from_min_size(
                Pos2::new(bar.right() - BTN_W, bar.top()),
                Vec2::new(BTN_W, TITLEBAR_HEIGHT - 1.0),
            );
            let min_rect = close_rect.translate(Vec2::new(-BTN_W, 0.0));

            if caption_button(ui, min_rect, "larp_btn_min", CaptionIcon::Minimize) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            if caption_button(ui, close_rect, "larp_btn_close", CaptionIcon::Close) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
}

#[derive(Clone, Copy)]
enum CaptionIcon {
    Minimize,
    Close,
}

fn caption_button(ui: &mut Ui, rect: Rect, id: &str, icon: CaptionIcon) -> bool {
    let resp = ui.interact(rect, egui::Id::new(id), Sense::click());
    let is_close = matches!(icon, CaptionIcon::Close);
    let (bg, fg) = if resp.is_pointer_button_down_on() {
        if is_close {
            (pal::lerp(pal::DANGER, Color32::BLACK, 0.15), Color32::WHITE)
        } else {
            (pal::BG_CARD_HOVER, pal::TEXT_PRIMARY)
        }
    } else if resp.hovered() {
        if is_close {
            (pal::DANGER, Color32::WHITE)
        } else {
            (pal::BG_RAISED, pal::TEXT_PRIMARY)
        }
    } else {
        (Color32::TRANSPARENT, pal::TEXT_SECONDARY)
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
    }
    let c = rect.center();
    let stroke = Stroke::new(1.2, fg);
    match icon {
        CaptionIcon::Minimize => {
            ui.painter().line_segment(
                [Pos2::new(c.x - 5.0, c.y + 0.5), Pos2::new(c.x + 5.0, c.y + 0.5)],
                stroke,
            );
        }
        CaptionIcon::Close => {
            ui.painter().line_segment(
                [Pos2::new(c.x - 5.0, c.y - 5.0), Pos2::new(c.x + 5.0, c.y + 5.0)],
                stroke,
            );
            ui.painter().line_segment(
                [Pos2::new(c.x + 5.0, c.y - 5.0), Pos2::new(c.x - 5.0, c.y + 5.0)],
                stroke,
            );
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
    }
    resp.clicked()
}
