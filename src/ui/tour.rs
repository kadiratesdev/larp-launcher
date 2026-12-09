//! v1.14.0 guided tour (driver.js style): the rest of the window is dimmed, the target widget is
//! cut out with a rounded accent outline, and a popover explains it (title, text, step counter,
//! Geri / İleri / Bitir, Turu geç). Esc skips, arrow keys / Enter move between steps.
//!
//! Widgets register their rect every frame with [`mark`]; a step whose target sits on another
//! page switches to that page first. Shown once automatically (`extras.tour_seen`), and again
//! from the "Tur" button in the title bar.

use crate::app::{LarpLauncherApp, NavTab, ToolsSubTab};
use crate::i18n::tr;
use crate::theme::{bold_font, body_font, mono_font, pal};
use egui::{
    Align2, Color32, CornerRadius, Id, Key, LayerId, Mesh, Order, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2,
};

const PAD: f32 = 6.0;
const RADIUS: f32 = 10.0;
const POP_W: f32 = 360.0;
/// Frames to wait for a target after a page switch before showing the step without a cutout.
const WAIT_FRAMES: u32 = 8;

#[derive(Clone, Copy)]
pub struct Step {
    /// Target key registered with [`mark`]; empty = centred step without a cutout.
    pub key: &'static str,
    pub tab: Option<NavTab>,
    pub tools_sub: Option<ToolsSubTab>,
    pub title: &'static str,
    pub body: &'static str,
    /// Only for the LarpCity project (releases, Turkish patch / mods).
    pub larp_only: bool,
}

pub const STEPS: &[Step] = &[
    Step {
        key: "",
        tab: Some(NavTab::Dashboard),
        tools_sub: None,
        title: "Larp Launcher turu",
        body: "Birkaç adımda launcher'ı tanıyalım. İleri / geri için ok tuşlarını, çıkmak için Esc'i kullanabilirsin.",
        larp_only: false,
    },
    Step {
        key: "quick",
        tab: Some(NavTab::Dashboard),
        tools_sub: None,
        title: "Hızlı kurulum",
        body: "Derlemek zorunda değilsin. \"Hazır sürümü kur ve oyna\" larpcity/larp'ın son resmî Windows sürümünü indirir, doğrular, etkinleştirir ve oyunu başlatır. Ayarların, modların, kayıtların ve shader önbelleğin olduğu gibi kalır.",
        larp_only: true,
    },
    Step {
        key: "play",
        tab: Some(NavTab::Dashboard),
        tools_sub: None,
        title: "Oyunu başlat",
        body: "Aktif sürümü seçtiğin parametrelerle başlatır. Kayıt yedeği açıksa kayıtların başlatmadan önce yedeklenir.",
        larp_only: false,
    },
    Step {
        key: "version_line",
        tab: Some(NavTab::Dashboard),
        tools_sub: None,
        title: "Aktif sürüm",
        body: "Hangi sürümle oynadığını burada görürsün. \"Sürüm değiştir\" ile resmî sürümler ve kaynak derlemesi arasında geçiş yaparsın.",
        larp_only: true,
    },
    Step {
        key: "releases",
        tab: Some(NavTab::LarpVersions),
        tools_sub: None,
        title: "Oyun sürümleri",
        body: "Resmî sürümleri indir, istediğini etkinleştir ya da kaynak derlemesine dön. Geçişte yalnızca bin\\ içindeki exe ve shader-replace değişir; data\\ (ayarlar, kayıtlar), mods\\ ve cache\\ hiç değişmez.",
        larp_only: true,
    },
    Step {
        key: "nav:mods",
        tab: Some(NavTab::Mods),
        tools_sub: None,
        title: "Modlar",
        body: "Türkçe yama, OptiScaler, trainer ve diğer modlar mods\\ klasöründe durur, sürüm geçişinden etkilenmez. Mod profilleriyle farklı mod setleri arasında tek tıkla geçersin.",
        larp_only: true,
    },
    Step {
        key: "nav:settings",
        tab: Some(NavTab::Settings),
        tools_sub: None,
        title: "Parametreler",
        body: "Konsol modu, FPS, görüntü, MFG ve özel LARP_* değişkenleri burada. Ayarlar sürümden bağımsızdır; sürüm değiştirince kaybolmaz. Ana sayfadaki Hızlı ayarlar kartında sık kullanılan seçenekler ve yanındaki ? düğmesiyle her birinin ne yaptığı anlatılır.",
        larp_only: false,
    },
    Step {
        key: "nav:build",
        tab: Some(NavTab::Build),
        tools_sub: None,
        title: "Derleme atölyesi (isteğe bağlı)",
        body: "Kaynak koddan kendin derlemek istersen burası. Gerekli araçları kurar, yeni commitleri çeker ve derler. Hazır sürüm kullanıyorsan buna ihtiyacın yok.",
        larp_only: false,
    },
    Step {
        key: "tools:saves",
        tab: Some(NavTab::Tools),
        tools_sub: Some(ToolsSubTab::SaveBackups),
        title: "Kayıt yedekleri",
        body: "Kayıtların her başlatmadan önce save-backups\\ klasörüne yedeklenir. Buradan elle yedek alabilir, eski bir yedeği geri yükleyebilirsin.",
        larp_only: false,
    },
    Step {
        key: "tools:logs",
        tab: Some(NavTab::Tools),
        tools_sub: Some(ToolsSubTab::LogViewer),
        title: "Çökme yardımcısı ve loglar",
        body: "Oyun çökerse ana ekranda bir kart çıkar: hata kodunu açıklar ve paylaşılabilir bir rapor paketi (.zip) hazırlar. Oyunun logları burada.",
        larp_only: false,
    },
    Step {
        key: "help",
        tab: Some(NavTab::Dashboard),
        tools_sub: None,
        title: "Yardım / Tur",
        body: "Turu istediğin zaman bu düğmeyle yeniden başlatabilirsin. İyi oyunlar!",
        larp_only: false,
    },
];

#[derive(Default)]
pub struct TourState {
    pub active: bool,
    /// Index into the filtered step list.
    pub step: usize,
    step_frames: u32,
    /// Page the user was on when the tour started; restored at the end.
    return_tab: Option<(NavTab, ToolsSubTab)>,
    started_at: f64,
}

impl TourState {
    pub fn start(app: &mut LarpLauncherApp) {
        if app.tour.active {
            return;
        }
        app.tour.active = true;
        app.tour.step = 0;
        app.tour.step_frames = 0;
        app.tour.started_at = -1.0;
        app.tour.return_tab = Some((app.active_tab, app.tools_subtab));
    }
}

impl TourState {
    pub fn set_return(&mut self, tab: NavTab) {
        if let Some((_, sub)) = self.return_tab {
            self.return_tab = Some((tab, sub));
        }
    }
}

/// Steps for the open project.
pub fn steps_for(app: &LarpLauncherApp) -> Vec<Step> {
    let neo = app.config.edition.is_neo();
    STEPS.iter().copied().filter(|s| !(neo && s.larp_only)).collect()
}

fn target_id(key: &str) -> Id {
    Id::new(("larp_tour_target", key))
}

fn scroll_id() -> Id {
    Id::new("larp_tour_scroll_to")
}

/// Register a tour target for this frame. Cheap; call it every frame from the widget's owner.
pub fn mark(ui: &Ui, key: &'static str, rect: Rect) {
    let ctx = ui.ctx();
    let pass = ctx.cumulative_pass_nr();
    let clip = ui.clip_rect();
    let wants_scroll = ctx.data(|d| d.get_temp::<&'static str>(scroll_id())) == Some(key);
    if wants_scroll {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        ctx.data_mut(|d| d.remove::<&'static str>(scroll_id()));
    }
    let visible = rect.intersect(clip);
    if visible.width() > 2.0 && visible.height() > 2.0 {
        ctx.data_mut(|d| d.insert_temp(target_id(key), (pass, visible)));
    }
}

fn target_rect(ctx: &egui::Context, key: &str) -> Option<Rect> {
    if key.is_empty() {
        return None;
    }
    let pass = ctx.cumulative_pass_nr();
    let (p, r) = ctx.data(|d| d.get_temp::<(u64, Rect)>(target_id(key)))?;
    // Registered in this pass (or the previous one, while the page settles).
    (p + 1 >= pass).then_some(r)
}

fn go_to(app: &mut LarpLauncherApp, s: &Step, ctx: &egui::Context) {
    if let Some(tab) = s.tab {
        app.active_tab = tab;
    }
    if let Some(sub) = s.tools_sub {
        app.tools_subtab = sub;
        if sub == ToolsSubTab::LogViewer && app.disk_log_buffer.is_empty() {
            app.reload_disk_log();
        }
    }
    if !s.key.is_empty() {
        ctx.data_mut(|d| d.insert_temp(scroll_id(), s.key));
    }
}

fn finish(app: &mut LarpLauncherApp) {
    app.tour.active = false;
    if let Some((tab, sub)) = app.tour.return_tab.take() {
        app.active_tab = tab;
        app.tools_subtab = sub;
    }
    if !app.config.extras.tour_seen {
        app.config.extras.tour_seen = true;
        let _ = app.config.save();
    }
}

/// Paint the overlay and handle its input. Call after every panel has been laid out.
pub fn show(app: &mut LarpLauncherApp, ctx: &egui::Context) {
    if !app.tour.active {
        return;
    }
    let steps = steps_for(app);
    if steps.is_empty() {
        finish(app);
        return;
    }
    let now = ctx.input(|i| i.time);
    if app.tour.started_at < 0.0 {
        app.tour.started_at = now;
        let s = steps[app.tour.step.min(steps.len() - 1)];
        go_to(app, &s, ctx);
        ctx.request_repaint();
        return;
    }
    app.tour.step = app.tour.step.min(steps.len() - 1);
    let idx = app.tour.step;
    let step = steps[idx];
    let last = idx + 1 == steps.len();

    // Keyboard: Esc skips, arrows / Enter move.
    let (esc, next_key, prev_key) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowRight) || i.consume_key(egui::Modifiers::NONE, Key::Enter),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft),
        )
    });

    let screen = ctx.screen_rect();
    let target = target_rect(ctx, step.key);
    app.tour.step_frames = app.tour.step_frames.saturating_add(1);
    if target.is_none() && !step.key.is_empty() && app.tour.step_frames < WAIT_FRAMES {
        ctx.request_repaint();
    }
    let waiting = target.is_none() && !step.key.is_empty() && app.tour.step_frames < WAIT_FRAMES;

    // Animated cutout (falls back to a zero-size hole in the centre).
    let goal = target
        .map(|r| r.expand(PAD))
        .unwrap_or_else(|| Rect::from_center_size(screen.center(), Vec2::ZERO));
    let t = 0.22;
    let cut = Rect::from_min_max(
        Pos2::new(
            ctx.animate_value_with_time(Id::new("tour_cx0"), goal.min.x, t),
            ctx.animate_value_with_time(Id::new("tour_cy0"), goal.min.y, t),
        ),
        Pos2::new(
            ctx.animate_value_with_time(Id::new("tour_cx1"), goal.max.x, t),
            ctx.animate_value_with_time(Id::new("tour_cy1"), goal.max.y, t),
        ),
    );
    let fade = ((now - app.tour.started_at) / 0.18).clamp(0.0, 1.0) as f32;
    let dim = Color32::from_black_alpha((178.0 * fade) as u8);

    // 1. Dim layer + input blocker.
    let mut clicked_dim = false;
    egui::Area::new(Id::new("larp_tour_dim"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click_and_drag());
            clicked_dim = resp.clicked();
            let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("larp_tour_dim")));
            paint_dim(&painter, screen, cut, dim);
            if cut.width() > 1.0 {
                let r = CornerRadius::same(RADIUS as u8);
                painter.rect_stroke(cut, r, Stroke::new(2.0, pal::with_alpha(pal::ACCENT, (255.0 * fade) as u8)), StrokeKind::Outside);
                painter.rect_stroke(cut.expand(4.0), CornerRadius::same(RADIUS as u8 + 4), Stroke::new(4.0, pal::with_alpha(pal::ACCENT, (40.0 * fade) as u8)), StrokeKind::Outside);
            }
        });
    let _ = clicked_dim;

    // 2. Popover.
    let mut action = 0i32; // -1 back, 1 next, 2 done/skip
    if !waiting {
        let pop_h_guess = 190.0;
        let (pos, arrow) = place_popover(screen, target.map(|r| r.expand(PAD)), Vec2::new(POP_W, pop_h_guess));
        let area = egui::Area::new(Id::new("larp_tour_pop"))
            .order(Order::Tooltip)
            .fixed_pos(pos)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(pal::BG_CARD)
                    .stroke(Stroke::new(1.0, pal::BORDER_ACTIVE))
                    .corner_radius(CornerRadius::same(12))
                    .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(140) })
                    .inner_margin(egui::Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(POP_W - 36.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(tr(step.title)).font(bold_font(15.5)).color(pal::TEXT_PRIMARY));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    egui::RichText::new(format!("{} / {}", idx + 1, steps.len()))
                                        .font(mono_font(11.0))
                                        .color(pal::TEXT_MUTED),
                                );
                            });
                        });
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr(step.body)).font(body_font(13.0)).color(pal::TEXT_BODY),
                            )
                            .wrap(),
                        );
                        if target.is_none() && !step.key.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(tr("(Bu öğe şu an ekranda değil.)"))
                                    .font(body_font(11.5))
                                    .color(pal::TEXT_MUTED),
                            );
                        }
                        ui.add_space(12.0);
                        // progress dots
                        let (dots, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
                        let n = steps.len() as f32;
                        let gap = 10.0;
                        let x0 = dots.left();
                        for i in 0..steps.len() {
                            let c = Pos2::new(x0 + 3.0 + i as f32 * gap, dots.center().y);
                            let col = if i == idx { pal::ACCENT } else if i < idx { pal::TEXT_SECONDARY } else { pal::BORDER_ACTIVE };
                            ui.painter().circle_filled(c, if i == idx { 3.2 } else { 2.4 }, col);
                        }
                        let _ = n;
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if !last && ui.add(egui::Button::new(egui::RichText::new(tr("Turu geç")).color(pal::TEXT_MUTED)).frame(false)).clicked() {
                                action = 2;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let next_label = if last { tr("Bitir") } else { tr("İleri") };
                                let next = egui::Button::new(
                                    egui::RichText::new(next_label).font(bold_font(13.0)).color(Color32::WHITE),
                                )
                                .fill(pal::ACCENT)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(86.0, 30.0));
                                if ui.add(next).clicked() {
                                    action = if last { 2 } else { 1 };
                                }
                                if idx > 0 {
                                    let back = egui::Button::new(egui::RichText::new(tr("Geri")).font(body_font(13.0)))
                                        .fill(pal::BG_RAISED)
                                        .corner_radius(CornerRadius::same(7))
                                        .min_size(Vec2::new(72.0, 30.0));
                                    if ui.add(back).clicked() {
                                        action = -1;
                                    }
                                }
                            });
                        });
                    });
            });
        // Arrow from the popover to the target.
        if let Some(side) = arrow {
            let pr = area.response.rect;
            // Debug order: painted after every Tooltip area, so the popover can't cover it.
            let painter = ctx.layer_painter(LayerId::new(Order::Debug, Id::new("larp_tour_arrow")));
            let tr_rect = target.map(|r| r.expand(PAD)).unwrap_or(pr);
            let s = 9.0;
            let pts = match side {
                Side::Below => {
                    let x = tr_rect.center().x.clamp(pr.left() + 20.0, pr.right() - 20.0);
                    vec![Pos2::new(x - s, pr.top() + 1.0), Pos2::new(x + s, pr.top() + 1.0), Pos2::new(x, pr.top() - s)]
                }
                Side::Above => {
                    let x = tr_rect.center().x.clamp(pr.left() + 20.0, pr.right() - 20.0);
                    vec![Pos2::new(x - s, pr.bottom() - 1.0), Pos2::new(x + s, pr.bottom() - 1.0), Pos2::new(x, pr.bottom() + s)]
                }
                Side::Right => {
                    let y = tr_rect.center().y.clamp(pr.top() + 20.0, pr.bottom() - 20.0);
                    vec![Pos2::new(pr.left() + 1.0, y - s), Pos2::new(pr.left() + 1.0, y + s), Pos2::new(pr.left() - s, y)]
                }
                Side::Left => {
                    let y = tr_rect.center().y.clamp(pr.top() + 20.0, pr.bottom() - 20.0);
                    vec![Pos2::new(pr.right() - 1.0, y - s), Pos2::new(pr.right() - 1.0, y + s), Pos2::new(pr.right() + s, y)]
                }
            };
            // Same fill as the popover; the two outer edges carry its border.
            // Base edge sits 1.5px inside the popover so it hides the popover's border there.
            let inward = match side {
                Side::Below => Vec2::new(0.0, 1.5),
                Side::Above => Vec2::new(0.0, -1.5),
                Side::Right => Vec2::new(1.5, 0.0),
                Side::Left => Vec2::new(-1.5, 0.0),
            };
            let pts = vec![pts[0] + inward, pts[1] + inward, pts[2]];
            painter.add(Shape::convex_polygon(pts.clone(), pal::lerp(pal::BG_CARD, pal::ACCENT, 0.45), Stroke::NONE));
            let edge = Stroke::new(1.0, pal::BORDER_ACTIVE);
            painter.line_segment([pts[0], pts[2]], edge);
            painter.line_segment([pts[1], pts[2]], edge);
        }
    }

    if esc {
        action = 2;
    } else if action == 0 && next_key {
        action = if last { 2 } else { 1 };
    } else if action == 0 && prev_key && idx > 0 {
        action = -1;
    }
    match action {
        1 | -1 => {
            let n = (idx as i32 + action).clamp(0, steps.len() as i32 - 1) as usize;
            app.tour.step = n;
            app.tour.step_frames = 0;
            let s = steps[n];
            go_to(app, &s, ctx);
            ctx.request_repaint();
        }
        2 => finish(app),
        _ => {}
    }
    // Keep animating while the cutout moves or fades in.
    if (now - app.tour.started_at) < 0.4 || (cut.min - goal.min).length() > 0.5 || (cut.max - goal.max).length() > 0.5 {
        ctx.request_repaint();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Below,
    Above,
    Right,
    Left,
}

/// Popover position (top-left) and on which side of the target it sits.
fn place_popover(screen: Rect, target: Option<Rect>, size: Vec2) -> (Pos2, Option<Side>) {
    let margin = 14.0;
    let gap = 14.0;
    let clamp = |p: Pos2| {
        Pos2::new(
            p.x.clamp(screen.left() + margin, (screen.right() - size.x - margin).max(screen.left() + margin)),
            p.y.clamp(screen.top() + margin, (screen.bottom() - size.y - margin).max(screen.top() + margin)),
        )
    };
    let Some(t) = target else {
        return (clamp(screen.center() - size * 0.5), None);
    };
    let below = screen.bottom() - t.bottom();
    let above = t.top() - screen.top();
    let right = screen.right() - t.right();
    let left = t.left() - screen.left();
    let cx = t.center().x - size.x * 0.5;
    let cy = t.center().y - size.y * 0.5;
    // Tall targets (sidebar items are short; whole cards can be tall): prefer the side.
    if right >= size.x + gap + margin && (t.height() > 220.0 || t.left() < screen.left() + 300.0) {
        return (clamp(Pos2::new(t.right() + gap, cy)), Some(Side::Right));
    }
    if below >= size.y + gap + margin {
        return (clamp(Pos2::new(cx, t.bottom() + gap)), Some(Side::Below));
    }
    if above >= size.y + gap + margin {
        return (clamp(Pos2::new(cx, t.top() - gap - size.y)), Some(Side::Above));
    }
    if right >= size.x + gap + margin {
        return (clamp(Pos2::new(t.right() + gap, cy)), Some(Side::Right));
    }
    if left >= size.x + gap + margin {
        return (clamp(Pos2::new(t.left() - gap - size.x, cy)), Some(Side::Left));
    }
    (clamp(Pos2::new(cx, t.bottom() - size.y - margin)), None)
}

/// Dim everything except `cut` (rounded corners included).
fn paint_dim(painter: &egui::Painter, screen: Rect, cut: Rect, color: Color32) {
    if cut.width() < 1.0 || cut.height() < 1.0 {
        painter.rect_filled(screen, CornerRadius::ZERO, color);
        return;
    }
    let c = cut.intersect(screen.expand(RADIUS));
    // four bands around the cutout
    painter.rect_filled(Rect::from_min_max(screen.min, Pos2::new(screen.right(), c.top())), CornerRadius::ZERO, color);
    painter.rect_filled(Rect::from_min_max(Pos2::new(screen.left(), c.bottom()), screen.max), CornerRadius::ZERO, color);
    painter.rect_filled(Rect::from_min_max(Pos2::new(screen.left(), c.top()), Pos2::new(c.left(), c.bottom())), CornerRadius::ZERO, color);
    painter.rect_filled(Rect::from_min_max(Pos2::new(c.right(), c.top()), Pos2::new(screen.right(), c.bottom())), CornerRadius::ZERO, color);
    // rounded corners: fill between the square corner and the arc
    let r = RADIUS.min(c.width() * 0.5).min(c.height() * 0.5);
    let corners = [
        (c.left_top(), Pos2::new(c.left() + r, c.top() + r), std::f32::consts::PI),
        (c.right_top(), Pos2::new(c.right() - r, c.top() + r), 1.5 * std::f32::consts::PI),
        (c.right_bottom(), Pos2::new(c.right() - r, c.bottom() - r), 0.0),
        (c.left_bottom(), Pos2::new(c.left() + r, c.bottom() - r), 0.5 * std::f32::consts::PI),
    ];
    let mut mesh = Mesh::default();
    for (corner, center, a0) in corners {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, color);
        let n = 8;
        for k in 0..=n {
            let a = a0 + (k as f32 / n as f32) * 0.5 * std::f32::consts::PI;
            mesh.colored_vertex(center + Vec2::new(a.cos(), a.sin()) * r, color);
        }
        for k in 0..n {
            mesh.add_triangle(base, base + 1 + k, base + 2 + k);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// "?" Tur button for the title bar; returns its rect.
pub fn help_button(app: &mut LarpLauncherApp, ui: &mut Ui, bar: Rect, rx: f32) -> f32 {
    let label = tr("Tur");
    let galley = ui.painter().layout_no_wrap(label.to_string(), body_font(11.5), pal::TEXT_PRIMARY);
    let w = galley.size().x + 40.0;
    let rect = Rect::from_min_size(Pos2::new(rx - w, bar.center().y - 12.0), Vec2::new(w, 24.0));
    let resp = ui
        .interact(rect, Id::new("larp_tour_help"), Sense::click())
        .on_hover_text(tr("Yardım: launcher turunu başlat"));
    let bg = if resp.hovered() { pal::BG_RAISED } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    let c = Pos2::new(rect.left() + 15.0, rect.center().y);
    ui.painter().circle_stroke(c, 7.5, Stroke::new(1.3, pal::ACCENT));
    ui.painter().text(c, Align2::CENTER_CENTER, "?", bold_font(11.0), pal::ACCENT);
    ui.painter().galley(
        Pos2::new(rect.left() + 28.0, rect.center().y - galley.size().y * 0.5),
        galley,
        pal::TEXT_PRIMARY,
    );
    mark(ui, "help", rect);
    if resp.clicked() {
        TourState::start(app);
    }
    rect.left() - 8.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popover_stays_on_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let size = Vec2::new(POP_W, 190.0);
        for t in [
            Rect::from_min_size(Pos2::new(10.0, 60.0), Vec2::new(256.0, 36.0)),
            Rect::from_min_size(Pos2::new(1100.0, 4.0), Vec2::new(80.0, 24.0)),
            Rect::from_min_size(Pos2::new(300.0, 600.0), Vec2::new(900.0, 180.0)),
            Rect::from_min_size(Pos2::new(300.0, 50.0), Vec2::new(950.0, 740.0)),
        ] {
            let (p, _) = place_popover(screen, Some(t), size);
            assert!(p.x >= 0.0 && p.y >= 0.0, "{p:?}");
            assert!(p.x + size.x <= 1280.0 && p.y + size.y <= 800.0, "{p:?}");
        }
        let (p, side) = place_popover(screen, None, size);
        assert_eq!(side, None);
        assert!((p.x - (640.0 - POP_W / 2.0)).abs() < 1.0);
    }

    #[test]
    fn sidebar_targets_get_a_side_popover() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let nav = Rect::from_min_size(Pos2::new(14.0, 300.0), Vec2::new(256.0, 36.0));
        let (_, side) = place_popover(screen, Some(nav), Vec2::new(POP_W, 190.0));
        assert_eq!(side, Some(Side::Right));
    }

    #[test]
    fn steps_have_unique_keys_and_end_on_help() {
        let mut keys: Vec<&str> = STEPS.iter().map(|s| s.key).filter(|k| !k.is_empty()).collect();
        assert_eq!(STEPS.last().unwrap().key, "help");
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n);
        // larp-only steps cover the release flow
        assert!(STEPS.iter().any(|s| s.key == "quick" && s.larp_only));
    }
}
