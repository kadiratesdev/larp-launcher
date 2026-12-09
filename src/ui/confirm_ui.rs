//! v1.14.0 "Emin misin?" modal. Graphite card over a dimmed window (like the tour).
//! Esc / Vazgeç cancels, Enter / the confirm button runs the action.
//! "Bir daha sorma" appears only for non-destructive long actions.

use crate::app::LarpLauncherApp;
use crate::confirm::{self, Decision};
use crate::i18n::tr;
use crate::theme::{body_font, bold_font, pal};
use egui::{Align2, Color32, CornerRadius, Id, Key, Order, Sense, Stroke, Vec2};

pub fn show(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    // Capture hook: LARP_CONFIRM=preload opens the preload confirmation for screenshots.
    if app.confirm.pending.is_none() && std::env::var("LARP_CONFIRM").ok().as_deref() == Some("preload") {
        app.confirm.open(confirm::request_for_preload());
    }
    let Some(req) = app.confirm.pending.clone() else { return };
    let opened = Id::new("larp_confirm_opened_pass");
    let pass = ctx.cumulative_pass_nr();
    let opened_pass = ctx.data_mut(|d| {
        let p = d.get_temp::<u64>(opened);
        if p.is_none_or(|p| p + 1 < pass) {
            d.insert_temp(opened, pass);
            pass
        } else {
            p.unwrap()
        }
    });
    // Ignore keys from the frame that opened the modal (e.g. Enter on the button).
    let fresh = opened_pass == pass;

    let (esc, enter) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
            i.consume_key(egui::Modifiers::NONE, Key::Enter),
        )
    });

    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("larp_confirm_backdrop"))
        .order(Order::Debug)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, Sense::click_and_drag());
            ui.painter().rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(178));
        });

    let tone = if req.destructive { pal::DANGER } else { pal::ACCENT };
    let mut decision: Option<Decision> = None;
    egui::Area::new(Id::new("larp_confirm_modal"))
        .order(Order::Debug)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(pal::BG_CARD)
                .stroke(Stroke::new(1.2, if req.destructive { pal::with_alpha(pal::DANGER, 170) } else { pal::BORDER_ACTIVE }))
                .corner_radius(CornerRadius::same(14))
                .shadow(egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(160) })
                .inner_margin(egui::Margin::same(22))
                .show(ui, |ui| {
                    let w = 460.0;
                    ui.set_width(w);
                    ui.horizontal(|ui| {
                        // icon badge
                        let (badge, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        ui.painter().circle_filled(badge.center(), 15.0, pal::with_alpha(tone, 40));
                        ui.painter().circle_stroke(badge.center(), 15.0, Stroke::new(1.4, tone));
                        ui.painter().text(badge.center(), Align2::CENTER_CENTER, if req.destructive { "!" } else { "?" }, bold_font(17.0), tone);
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(tr("Emin misin?")).font(body_font(12.0)).color(tone));
                    });
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&req.title).font(bold_font(17.0)).color(pal::TEXT_PRIMARY));
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(egui::RichText::new(&req.body).font(body_font(13.0)).color(pal::TEXT_BODY)).wrap());
                    if let Some(e) = &req.estimate {
                        ui.add_space(8.0);
                        egui::Frame::NONE
                            .fill(pal::BG_RAISED)
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(w - 20.0);
                                ui.add(egui::Label::new(egui::RichText::new(e).font(body_font(12.0)).color(pal::TEXT_SECONDARY)).wrap());
                            });
                    }
                    if req.offers_dont_ask() {
                        ui.add_space(10.0);
                        ui.checkbox(&mut app.confirm.dont_ask, tr("Bir daha sorma"));
                    }
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("Esc: vazgeç • Enter: onayla"))
                                .font(body_font(11.0))
                                .color(pal::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let ok = egui::Button::new(
                                egui::RichText::new(&req.confirm_label).font(bold_font(13.0)).color(Color32::WHITE),
                            )
                            .fill(tone)
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(120.0, 32.0));
                            if ui.add(ok).clicked() {
                                decision = Some(Decision::Confirm);
                            }
                            let cancel = egui::Button::new(egui::RichText::new(tr("Vazgeç")).font(body_font(13.0)))
                                .fill(pal::BG_RAISED)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(84.0, 32.0));
                            if ui.add(cancel).clicked() {
                                decision = Some(Decision::Cancel);
                            }
                        });
                    });
                });
        });

    if decision.is_none() && !fresh {
        if esc {
            decision = Some(Decision::Cancel);
        } else if enter {
            decision = Some(Decision::Confirm);
        }
    }
    if let Some(d) = decision {
        let (action, key) = app.confirm.resolve(d);
        if let Some(k) = key {
            if confirm::add_skip(&mut app.config.extras.confirm_skip, k) {
                app.save_config();
            }
        }
        if let Some(a) = action {
            confirm::execute(app, ctx, a);
        }
    }
}
