//! Startup screen for the three projects (Larp-Ayran last) and the standalone save editor.
//!
//! Width is taken once from the window and never from `available_width()` inside
//! the scroll contents. Sizing cards from the live available width made the
//! screen grow sideways every frame.

use crate::app::{AppMode, LarpLauncherApp};
use crate::edition::GameEdition;
use crate::i18n::tr;
use crate::theme::{self, body_font, bold_font, display_font, mono_font, pal};
use crate::ui::short_path;
use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

const HEADER_H: f32 = 152.0;
const CARD_H: f32 = 300.0;
const SAVE_CARD_H: f32 = 76.0;
const GAP: f32 = 18.0;

/// Larp-Ayran (release-only, the user's own fork) comes last, at the far right.
const ORDER: [GameEdition; 3] = [GameEdition::Larp, GameEdition::Neo, GameEdition::Ayran];

struct Row {
    cols: usize,
    rows: usize,
    card_w: f32,
    row_w: f32,
}

fn row_for(view_w: f32) -> Row {
    let usable = (view_w - 56.0).max(280.0);
    let cols = if usable >= 1080.0 {
        3
    } else if usable >= 720.0 {
        2
    } else {
        1
    };
    let total = usable.min(match cols {
        3 => 1240.0,
        2 => 880.0,
        _ => 440.0,
    });
    let gaps = GAP * (cols as f32 - 1.0);
    let card_w = if cols == 1 { total } else { (total - gaps) / cols as f32 };
    let row_w = card_w * cols as f32 + gaps;
    Row { cols, rows: ORDER.len().div_ceil(cols), card_w, row_w }
}

fn cards_height(row: &Row) -> f32 {
    CARD_H * row.rows as f32 + GAP * (row.rows as f32 - 1.0)
}

fn block_height(view_w: f32) -> f32 {
    let row = row_for(view_w);
    HEADER_H + 12.0 + cards_height(&row) + GAP + SAVE_CARD_H
}

pub fn show_picker(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(pal::BG_DEEP))
        .show(ctx, |ui| {
            let bounds = ui.max_rect();
            let view_w = bounds.width().max(320.0);
            let body_h = block_height(view_w);
            let fits = body_h + 44.0 <= bounds.height();
            // Leave a sliver so a vertical scrollbar cannot force a second, horizontal one.
            let content_w = if fits { view_w } else { (view_w - 12.0).max(300.0) };

            egui::ScrollArea::vertical()
                .id_salt("project_picker")
                .auto_shrink([false, false])
                .scroll_bar_visibility(if fits {
                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                } else {
                    egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                })
                .show(ui, |ui| {
                    ui.set_max_width(content_w);
                    let extra = (bounds.height() - body_h).max(0.0);
                    ui.add_space((extra * 0.32).clamp(16.0, 96.0));

                    let (head, _) = ui.allocate_exact_size(Vec2::new(content_w, HEADER_H), Sense::hover());
                    paint_header(ui, head);

                    ui.add_space(12.0);
                    let row = row_for(content_w);
                    let cards_h = cards_height(&row);
                    let (slot, _) = ui.allocate_exact_size(Vec2::new(content_w, cards_h), Sense::hover());
                    let x = slot.center().x - row.row_w * 0.5;

                    let mut picked = None;
                    for (i, edition) in ORDER.into_iter().enumerate() {
                        let (col, line) = (i % row.cols, i / row.cols);
                        let rect = Rect::from_min_size(
                            Pos2::new(
                                x + col as f32 * (row.card_w + GAP),
                                slot.top() + line as f32 * (CARD_H + GAP),
                            ),
                            Vec2::new(row.card_w, CARD_H),
                        );
                        if project_card(ui, app, edition, rect) {
                            picked = Some(edition);
                        }
                    }
                    ui.add_space(GAP);
                    let (save_slot, _) = ui.allocate_exact_size(Vec2::new(content_w, SAVE_CARD_H), Sense::hover());
                    let save_card = Rect::from_center_size(save_slot.center(), Vec2::new(row.row_w, SAVE_CARD_H));
                    if save_editor_card(ui, save_card) {
                        app.mode = AppMode::SaveEditor;
                    }
                    ui.add_space(24.0);
                    if let Some(ed) = picked {
                        app.enter_mode(ed, true);
                    }
                });
        });
}

fn paint_header(ui: &egui::Ui, rect: Rect) {
    let painter = ui.painter();
    let cx = rect.center().x;
    let logo = 64.0;
    let logo_center = Pos2::new(cx, rect.top() + 40.0);
    painter.circle_filled(logo_center, 46.0, pal::with_alpha(pal::ACCENT, 22));
    painter.circle_filled(logo_center, 30.0, pal::with_alpha(pal::ACCENT, 16));
    let logo_rect = Rect::from_center_size(logo_center, Vec2::splat(logo));
    theme::paint_flamingo(ui, logo_rect, &theme::flamingo_handle(ui));

    painter.text(
        Pos2::new(cx, rect.top() + 108.0),
        Align2::CENTER_CENTER,
        tr("Larp Launcher"),
        display_font(28.0),
        pal::TEXT_PRIMARY,
    );
    painter.text(
        Pos2::new(cx, rect.top() + 138.0),
        Align2::CENTER_CENTER,
        tr("Bir çalışma alanı seçin"),
        bold_font(14.0),
        pal::ACCENT,
    );

}

fn save_editor_card(ui: &mut egui::Ui, rect: Rect) -> bool {
    let response = ui.interact(rect, egui::Id::new("save_editor_card"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("Save Editör")));
    let active = response.hovered() || response.has_focus();
    let painter = ui.painter();
    let radius = CornerRadius::same(14);
    painter.rect_filled(rect, radius, if active { pal::BG_CARD_HOVER } else { pal::BG_CARD });
    painter.rect_stroke(rect, radius, Stroke::new(1.0, if active { pal::SUCCESS } else { pal::BORDER_SUBTLE }), StrokeKind::Inside);
    let icon = Rect::from_center_size(Pos2::new(rect.left() + 42.0, rect.center().y), Vec2::splat(44.0));
    painter.rect_filled(icon, CornerRadius::same(10), pal::with_alpha(pal::SUCCESS, 28));
    theme::paint_icon(painter, icon.center(), 20.0, theme::VectorIcon::Folder, pal::SUCCESS);
    painter.text(Pos2::new(rect.left() + 78.0, rect.center().y - 12.0), Align2::LEFT_CENTER,
        tr("Save Editör"), display_font(20.0), pal::TEXT_PRIMARY);
    let subtitle = painter.layout(tr("Kayıtları içe aktar, düzenle ve dışa aktar.").to_string(),
        body_font(12.5), pal::TEXT_SECONDARY, rect.width() - 122.0);
    painter.galley(Pos2::new(rect.left() + 78.0, rect.center().y + 5.0), subtitle, pal::TEXT_SECONDARY);
    painter.text(Pos2::new(rect.right() - 22.0, rect.center().y), Align2::RIGHT_CENTER,
        "›", display_font(24.0), pal::SUCCESS);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn project_card(ui: &mut egui::Ui, app: &LarpLauncherApp, edition: GameEdition, rect: Rect) -> bool {
    let ws = match edition {
        GameEdition::Larp => &app.config.larp_ws,
        GameEdition::Neo => &app.config.neo_ws,
        GameEdition::Ayran => &app.config.ayran_ws,
    };
    let last = app.config.edition == edition;
    let accent = match edition {
        GameEdition::Neo => pal::INFO,
        GameEdition::Ayran => pal::VIOLET,
        GameEdition::Larp => pal::ACCENT,
    };
    let response = ui.interact(rect, egui::Id::new(("project_card", edition.label())), Sense::click());
    let hot = response.hovered() || response.is_pointer_button_down_on();
    let painter = ui.painter();

    let fill = if response.is_pointer_button_down_on() {
        pal::BG_RAISED
    } else if hot {
        pal::BG_CARD_HOVER
    } else {
        pal::BG_CARD
    };
    let radius = CornerRadius::same(14);
    painter.rect_filled(rect, radius, fill);
    theme::paint_rounded_hgradient(
        painter,
        rect.shrink(1.0),
        13.0,
        rect.width() * 0.45,
        pal::with_alpha(accent, 0),
        pal::with_alpha(accent, if hot { 36 } else { 18 }),
    );
    let stroke = if hot || last { accent } else { pal::BORDER_SUBTLE };
    let width = if last { 1.5 } else { 1.0 };
    painter.rect_stroke(rect, radius, Stroke::new(width, stroke), StrokeKind::Inside);

    let rail = Rect::from_min_size(
        Pos2::new(rect.left() + 1.0, rect.top() + 18.0),
        Vec2::new(3.0, 36.0),
    );
    painter.rect_filled(rail, CornerRadius::same(2), accent);

    let mark = Rect::from_min_size(Pos2::new(rect.left() + 20.0, rect.top() + 20.0), Vec2::splat(52.0));
    painter.rect_filled(mark, CornerRadius::same(12), pal::with_alpha(accent, 28));
    if edition.is_neo() {
        painter.text(
            mark.center(),
            Align2::CENTER_CENTER,
            "C++",
            bold_font(16.0),
            accent,
        );
    } else if edition.is_ayran() {
        painter.text(
            mark.center(),
            Align2::CENTER_CENTER,
            "AY",
            bold_font(18.0),
            accent,
        );
    } else {
        let bird = Rect::from_center_size(mark.center(), Vec2::splat(36.0));
        theme::paint_flamingo(ui, bird, &theme::flamingo_handle(ui));
    }

    let mut chip_left = rect.right() - 16.0;
    if last {
        let label = tr("Son kullanılan");
        let galley = painter.layout_no_wrap(label.to_string(), bold_font(11.0), accent);
        let chip = Vec2::new(galley.size().x + 16.0, 22.0);
        chip_left = rect.right() - 16.0 - chip.x;
        let chip_rect = Rect::from_min_size(Pos2::new(chip_left, rect.top() + 22.0), chip);
        painter.rect_filled(chip_rect, CornerRadius::same(11), pal::with_alpha(accent, 32));
        painter.galley(
            Pos2::new(chip_rect.left() + 8.0, chip_rect.center().y - galley.size().y * 0.5),
            galley,
            accent,
        );
        chip_left -= 10.0;
    }

    let title_x = mark.right() + 14.0;
    let text_w = (chip_left - title_x).max(40.0);
    let title_clip = Rect::from_min_size(Pos2::new(title_x, mark.top()), Vec2::new(text_w, mark.height()));
    let clipped = painter.with_clip_rect(title_clip);
    clipped.text(
        Pos2::new(title_x, mark.top() + 16.0),
        Align2::LEFT_CENTER,
        edition.label(),
        display_font(20.0),
        pal::TEXT_PRIMARY,
    );
    clipped.text(
        Pos2::new(title_x, mark.bottom() - 12.0),
        Align2::LEFT_CENTER,
        &ws.build.repo_slug,
        mono_font(12.0),
        pal::TEXT_SECONDARY,
    );

    let summary_w = rect.width() - 40.0;
    let summary = painter.layout(
        edition.summary().to_string(),
        body_font(13.0),
        pal::TEXT_SECONDARY,
        summary_w,
    );
    let summary_clip = Rect::from_min_size(
        Pos2::new(rect.left() + 20.0, rect.top() + 88.0),
        Vec2::new(summary_w, 58.0),
    );
    let clipped = painter.with_clip_rect(summary_clip);
    clipped.galley(summary_clip.left_top(), summary, pal::TEXT_SECONDARY);

    let line_y = rect.top() + 156.0;
    painter.line_segment(
        [Pos2::new(rect.left() + 20.0, line_y), Pos2::new(rect.right() - 20.0, line_y)],
        Stroke::new(1.0, pal::BORDER_SUBTLE),
    );

    path_row(ui, rect, 170.0, tr("Klasör:"), &ws.paths.larp_dir);
    if edition.is_ayran() {
        let installed = app.config.ayran.installed_tag.as_str();
        let shown = if installed.is_empty() { tr("kurulu değil") } else { installed };
        path_row(ui, rect, 214.0, tr("Kurulu sürüm:"), shown);
    } else {
        path_row(ui, rect, 214.0, tr("Kaynak:"), &ws.paths.source_dir);
    }

    let btn = Rect::from_min_size(
        Pos2::new(rect.left() + 16.0, rect.bottom() - 58.0),
        Vec2::new(rect.width() - 32.0, 40.0),
    );
    let btn_fill = if response.is_pointer_button_down_on() {
        pal::lerp(accent, Color32::BLACK, 0.12)
    } else if hot {
        pal::lerp(accent, Color32::WHITE, 0.10)
    } else {
        accent
    };
    painter.rect_filled(btn, CornerRadius::same(8), btn_fill);
    painter.text(
        btn.center(),
        Align2::CENTER_CENTER,
        tr("Bu projeyle devam et"),
        bold_font(13.5),
        theme::action_text(btn_fill),
    );

    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

fn path_row(ui: &egui::Ui, card: Rect, dy: f32, label: &str, path: &str) {
    let painter = ui.painter();
    let y = card.top() + dy;
    painter.text(
        Pos2::new(card.left() + 20.0, y),
        Align2::LEFT_CENTER,
        label,
        body_font(11.5),
        pal::TEXT_MUTED,
    );
    let shown = if path.trim().is_empty() {
        "—".to_string()
    } else {
        let budget = ((card.width() - 40.0) / 7.2) as usize;
        short_path(path, budget.clamp(18, 48))
    };
    painter.text(
        Pos2::new(card.left() + 20.0, y + 18.0),
        Align2::LEFT_CENTER,
        shown,
        mono_font(12.0),
        pal::TEXT_BODY,
    );
}
