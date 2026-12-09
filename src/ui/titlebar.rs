//! Custom frameless title bar: brand, page label, minimize / close.
use crate::i18n::tr;
#[allow(unused_imports)]
use crate::tf;
use crate::app::{AppMode, LarpLauncherApp, NavTab};
use crate::theme::{self, body_font, bold_font, mono_font, pal};
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

pub const TITLEBAR_HEIGHT: f32 = 36.0;
const BTN_W: f32 = 46.0;

pub fn show_titlebar(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    egui::TopBottomPanel::top("larp_titlebar")
        .exact_height(TITLEBAR_HEIGHT)
        .frame(egui::Frame::NONE.fill(pal::BG_SIDEBAR))
        .show(ctx, |ui| {
            let bar = ui.max_rect();

            // Whole bar is the drag handle; buttons are laid on top and take their own clicks.
            let drag = ui.interact(bar, egui::Id::new("larp_titlebar_drag"), Sense::click_and_drag());
            if drag.double_clicked_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started_by(egui::PointerButton::Primary) {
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
                tr("Larp Launcher").to_string(),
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

            let page = match app.mode {
                AppMode::Picker => tr("Proje seçimi"),
                AppMode::SaveEditor => tr("Save Editör"),
                AppMode::Game => match app.active_tab {
                    NavTab::Dashboard => tr("Ana ekran"),
                    NavTab::Build => tr("Derleme"),
                    NavTab::Settings => tr("Parametreler"),
                    NavTab::Mods => tr("Modlar"),
                    NavTab::Tools => tr("Loglar ve araçlar"),
                    NavTab::Versions => tr("Sürümler"),
                    NavTab::LarpVersions => tr("Oyun sürümleri"),
                },
            };
            ui.painter().text(
                Pos2::new(x, bar.center().y),
                Align2::LEFT_CENTER,
                format!("/  {page}"),
                body_font(12.0),
                pal::TEXT_MUTED,
            );

            // Window buttons (right aligned): minimize, maximize/restore, close
            let close_rect = Rect::from_min_size(
                Pos2::new(bar.right() - BTN_W, bar.top()),
                Vec2::new(BTN_W, TITLEBAR_HEIGHT - 1.0),
            );
            let max_rect = close_rect.translate(Vec2::new(-BTN_W, 0.0));
            let min_rect = max_rect.translate(Vec2::new(-BTN_W, 0.0));

            if caption_button(ui, min_rect, "larp_btn_min", CaptionIcon::Minimize) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            let max_icon = if maximized { CaptionIcon::Restore } else { CaptionIcon::Maximize };
            if caption_button(ui, max_rect, "larp_btn_max", max_icon) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
            if caption_button(ui, close_rect, "larp_btn_close", CaptionIcon::Close) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }

            // Right cluster, laid out leftwards from the window buttons
            let mut rx = min_rect.left() - 10.0;
            let ver = ui.painter().layout_no_wrap(
                concat!("v", env!("CARGO_PKG_VERSION")).to_string(),
                mono_font(10.5),
                pal::TEXT_MUTED,
            );
            let vw = ver.size().x;
            ui.painter().galley(
                Pos2::new(rx - vw, bar.center().y - ver.size().y * 0.5),
                ver,
                pal::TEXT_MUTED,
            );
            rx -= vw + 12.0;

            if app.mode == AppMode::Game {
                rx = crate::ui::tour::help_button(app, ui, bar, rx);
            }
            if app.mode != AppMode::Picker {
                rx = mode_switch(app, ui, bar, rx);
            }
            rx = language_selector(app, ui, bar, rx);
            if app.mode != AppMode::SaveEditor {
                update_chip(app, ui, bar, rx);
            }
        });
}

fn mode_switch(app: &mut LarpLauncherApp, ui: &mut Ui, bar: Rect, rx: f32) -> f32 {
    let label = if app.mode == AppMode::SaveEditor { tr("Seçime dön") } else { tr("Proje değiştir") };
    let w = 118.0;
    let rect = Rect::from_min_size(Pos2::new(rx - w, bar.center().y - 12.0), Vec2::new(w, 24.0));
    let resp = ui.interact(rect, egui::Id::new("larp_mode_switch"), Sense::click());
    let bg = if resp.hovered() { pal::BG_RAISED } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, body_font(11.5), pal::TEXT_PRIMARY);
    if resp.clicked() {
        app.leave_mode();
    }
    rect.left() - 8.0
}

/// Compact globe + code dropdown. Returns the new right edge for further items.
fn language_selector(app: &mut LarpLauncherApp, ui: &mut Ui, bar: Rect, rx: f32) -> f32 {
    let cur = crate::i18n::lang();
    let w = 62.0;
    let rect = Rect::from_min_size(
        Pos2::new(rx - w, bar.center().y - 12.0),
        Vec2::new(w, 24.0),
    );
    let id = egui::Id::new("larp_lang_popup");
    let resp = ui
        .interact(rect, egui::Id::new("larp_lang_btn"), Sense::click())
        .on_hover_text(tr("Dil / Language"));
    let bg = if resp.hovered() || ui.memory(|m| m.is_popup_open(id)) {
        pal::BG_RAISED
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    // globe icon
    let gc = Pos2::new(rect.left() + 14.0, rect.center().y);
    let gs = Stroke::new(1.1, pal::TEXT_SECONDARY);
    ui.painter().circle_stroke(gc, 6.0, gs);
    ui.painter().line_segment([Pos2::new(gc.x - 6.0, gc.y), Pos2::new(gc.x + 6.0, gc.y)], gs);
    ui.painter().line_segment([Pos2::new(gc.x, gc.y - 6.0), Pos2::new(gc.x, gc.y + 6.0)], gs);
    ui.painter().add(egui::Shape::ellipse_stroke(gc, Vec2::new(3.0, 6.0), gs));
    ui.painter().text(
        Pos2::new(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        cur.short(),
        body_font(11.5),
        pal::TEXT_PRIMARY,
    );
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    // Capture hook: LARP_OPEN_LANG=1 opens the picker once.
    static OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if std::env::var_os("LARP_OPEN_LANG").is_some()
        && !OPENED.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        ui.memory_mut(|m| m.open_popup(id));
    }
    let mut picked: Option<crate::i18n::Lang> = None;
    egui::popup::popup_below_widget(
        ui,
        id,
        &resp,
        egui::popup::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(130.0);
            for l in crate::i18n::Lang::ALL {
                if ui.selectable_label(l == cur, l.native_name()).clicked() {
                    picked = Some(l);
                }
            }
        },
    );
    if let Some(l) = picked {
        app.set_language(l, ui.ctx());
    }
    rect.left() - 8.0
}

/// Update status chip ("update ready, restart" / download progress).
fn update_chip(app: &mut LarpLauncherApp, ui: &mut Ui, bar: Rect, rx: f32) {
    use crate::updater::UpdatePhase;
    let (text, tone) = match &app.update.phase {
        UpdatePhase::Ready(_) | UpdatePhase::Applying(..) => {
            (tr("Güncelleme hazır, yeniden başlat").to_string(), pal::PINK)
        }
        UpdatePhase::Downloading(p) => (tf!("Güncelleme indiriliyor %{0}", p), pal::CYAN),
        _ => return,
    };
    let galley = ui.painter().layout_no_wrap(text, body_font(11.0), tone);
    let w = galley.size().x + 18.0;
    let rect = Rect::from_min_size(
        Pos2::new(rx - w, bar.center().y - 10.0),
        Vec2::new(w, 20.0),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), pal::with_alpha(tone, 36));
    ui.painter().galley(
        Pos2::new(rect.left() + 9.0, rect.center().y - galley.size().y * 0.5),
        galley,
        tone,
    );
}

#[derive(Clone, Copy)]
enum CaptionIcon {
    Minimize,
    Maximize,
    Restore,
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
        CaptionIcon::Maximize => {
            ui.painter().rect_stroke(
                Rect::from_center_size(c, Vec2::splat(9.0)),
                CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        CaptionIcon::Restore => {
            let front = Rect::from_center_size(Pos2::new(c.x - 1.0, c.y + 1.0), Vec2::splat(8.0));
            let back = front.translate(Vec2::new(2.5, -2.5));
            ui.painter().rect_stroke(front, CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
            ui.painter().line_segment([back.left_top(), back.right_top()], stroke);
            ui.painter().line_segment([back.right_top(), back.right_bottom()], stroke);
            ui.painter().line_segment([back.left_top(), Pos2::new(back.left(), front.top())], stroke);
            ui.painter().line_segment([Pos2::new(front.right(), back.bottom()), back.right_bottom()], stroke);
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
