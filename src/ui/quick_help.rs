//! v1.14.0 "?" help for the dashboard "Hızlı ayarlar" card: a modal (same look as the
//! "Emin misin?" confirmation) that lists every control and status pill in that card:
//! what it does in the game, the recommended value and caveats. Esc / Kapat closes it.

use crate::i18n::tr;
use crate::theme::{body_font, bold_font, mono_font, pal};
use egui::{Align2, Color32, CornerRadius, Id, Key, Order, Sense, Stroke, Vec2};

pub struct HelpItem {
    pub name: &'static str,
    pub what: &'static str,
    pub recommended: &'static str,
    pub caveat: Option<&'static str>,
}

/// Controls of the quick settings card, in the order they appear.
pub const CONTROLS: &[HelpItem] = &[
    HelpItem {
        name: "Profil",
        what: "Kaydedilmiş bir ayar setini tek seçimle yükler; konsol modu, FPS ve aşağıdaki kutular dahil tüm başlatma parametreleri o profildeki değerlere döner. Kendi setlerini Parametreler > Profiller ve özel LARP_* bölümünde kaydedebilirsin.",
        recommended: "CNF-Larp MFG (Series S + TR)",
        caveat: Some("Profil seçince o anki ayarların üzerine yazılır."),
    },
    HelpItem {
        name: "Konsol: Series S / Series X",
        what: "Oyunun hangi Xbox konsolunu taklit edeceğini seçer. Series S daha az bellek ve daha hafif ayarlar kullanır; Series X daha yüksek kalite hedefler ve daha çok ekran kartı belleği ister.",
        recommended: "8–12 GB ekran kartında Series S; 16 GB ve üstünde Series X denenebilir.",
        caveat: Some("Sonraki oyun başlatmasında geçerli olur."),
    },
    HelpItem {
        name: "FPS: 30 / 40 / 60",
        what: "Oyunun kare hızı sınırını belirler. Düşük sınır daha kararlı tutulur ve daha az güç ister; yüksek sınır daha akıcı görünür ama daha fazla güç ister.",
        recommended: "60; takılma olursa 40 veya 30.",
        caveat: Some("Kare üretimi (MFG) açıksa ekranda görünen kare sayısı bu sınırdan yüksek olabilir."),
    },
    HelpItem {
        name: "MFG Unlocker",
        what: "Çoklu kare üretimini (2x–6x) açar: ekran kartının ürettiği karelerin arasına ek kareler eklenir, görüntü daha akıcı olur. Bunun için harici MFG Unlocker dosyası kurulu olmalı.",
        recommended: "Açık (varsayılan).",
        caveat: Some("OptiScaler'ın kendi kare üretimiyle birlikte açılmaz. Ekran kartı yükü ve gecikme artabilir."),
    },
    HelpItem {
        name: "Streamline FG",
        what: "Kare üretiminin hangi yöntemle yapılacağını seçer. Açıkken NVIDIA Streamline (DLSS kare üretimi) kullanılır; kapalıyken larp'ın yerleşik NGX yöntemi kullanılır.",
        recommended: "Açık (Streamline, MFG için önerilen).",
        caveat: Some("Streamline bileşenleri kurulu değilse alttaki durum şeridinde \"Streamline eksik\" görünür; \"Eksikleri kur\" ile kurulur."),
    },
    HelpItem {
        name: "D3D12 DRED",
        what: "Ekran kartı kaynaklı bir çökmede, çökmeye yol açan komutu ve adresi loga yazar. Oyunu hızlandırmaz; sorun aramayı kolaylaştırır.",
        recommended: "Kapalı (varsayılan). FPS düşürür (kare başına GPU izleme); yalnızca bir GPU çökmesini araştırırken açın.",
        caveat: None,
    },
    HelpItem {
        name: "İntro Atla",
        what: "Oyunun açılışındaki intro videolarını atlayıp doğrudan giriş ekranına geçer.",
        recommended: "Açık.",
        caveat: None,
    },
    HelpItem {
        name: "F9 Perf Panel",
        what: "Oyun açıldığında F9 ile açılan performans panelini baştan açık getirir (kare süresi, FPS gibi bilgiler).",
        recommended: "Kapalı; performans ölçmek istediğinde aç.",
        caveat: Some("Oyun içinde F9 ile açılıp kapatılabilir."),
    },
    HelpItem {
        name: "TR Yama (victory.exe)",
        what: "Oyunun ana dosyasını Türkçe yamanın beklediği adla (victory.exe) tanıtır; böylece Türkçe yama devreye girer ve oyun Türkçe olur.",
        recommended: "Türkçe oynamak için açık.",
        caveat: Some("Türkçe yama kurulu değilse etkisi olmaz. Kapatınca ad bilgisi temizlenir."),
    },
];

/// Status pills and the install button in the strip under the controls.
pub const STATUS: &[HelpItem] = &[
    HelpItem {
        name: "Larp dizini OK / eksik",
        what: "Larp kurulum klasörü bulundu mu.",
        recommended: "OK olmalı. Eksikse Parametreler > Dizinler'den klasörü seç.",
        caveat: None,
    },
    HelpItem {
        name: "Oyun exe OK / Oyun dizini eksik",
        what: "Oyunun kendi exe dosyası (GTA) bulundu mu.",
        recommended: "OK olmalı. Eksikse Parametreler > Dizinler'den oyun klasörünü seç.",
        caveat: None,
    },
    HelpItem {
        name: "Aktif exe hazır / Exe yok → derle",
        what: "bin\\ içinde oyunu başlatan larp exe'si var mı.",
        recommended: "Hazır olmalı. Yoksa Hızlı başlangıç'tan hazır sürümü kur ya da derle.",
        caveat: None,
    },
    HelpItem {
        name: "Shader-replace OK / yok",
        what: "larp'ın kullandığı hazır shader dosyaları klasörü var mı.",
        recommended: "OK olması iyi.",
        caveat: Some("Release sürümleri kendi shader-replace klasörüyle gelir; sürüm geçişinde bu klasör de değişir."),
    },
    HelpItem {
        name: "Streamline OK / eksik / yok",
        what: "Streamline kare üretimi bileşenleri kurulu mu.",
        recommended: "Streamline FG açıksa OK olmalı.",
        caveat: None,
    },
    HelpItem {
        name: "MFG OK / eksik",
        what: "MFG Unlocker dosyası kurulu mu.",
        recommended: "MFG Unlocker açıksa OK olmalı.",
        caveat: None,
    },
    HelpItem {
        name: "D3D12 eksik",
        what: "Gerekli DirectX 12 çalışma bileşenleri eksik.",
        recommended: "\"Eksikleri kur\" ile kur.",
        caveat: None,
    },
    HelpItem {
        name: "Eksikleri kur",
        what: "Eksik Streamline / MFG / D3D12 bileşenlerini otomatik indirip kurar.",
        recommended: "Yalnızca eksik bileşen varken görünür.",
        caveat: Some("İnternet bağlantısı gerekir."),
    },
];

/// Short hover text for a quick setting: what it does, then the recommended value.
pub fn tip(name: &str) -> String {
    match CONTROLS.iter().chain(STATUS).find(|c| c.name == name) {
        Some(it) => format!("{}\n\n{} {}", tr(it.what), tr("Önerilen:"), tr(it.recommended)),
        None => String::new(),
    }
}

#[derive(Default)]
pub struct QuickHelpState {
    pub open: bool,
}

/// Small round "?" button; returns the response.
pub fn help_button(ui: &mut egui::Ui) -> egui::Response {
    let size = Vec2::splat(24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    let bg = if hovered { pal::with_alpha(pal::ACCENT, 50) } else { pal::BG_RAISED };
    let stroke = if hovered { pal::ACCENT } else { pal::BORDER_ACTIVE };
    ui.painter().circle_filled(rect.center(), 11.0, bg);
    ui.painter().circle_stroke(rect.center(), 11.0, Stroke::new(1.0, stroke));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "?", bold_font(13.0), if hovered { pal::ACCENT_HOVER } else { pal::TEXT_PRIMARY });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tr("Hızlı ayarlar yardımı")));
    resp.on_hover_text(tr("Hızlı ayarlar yardımı: bu alandaki her seçeneğin ne yaptığını gösterir"))
}

/// Styled "Tüm parametreler →" button for the quick settings header.
pub fn all_params_button(ui: &mut egui::Ui) -> egui::Response {
    let label = tr("Tüm parametreler →");
    let galley = ui.painter().layout_no_wrap(label.to_string(), body_font(12.5), pal::TEXT_PRIMARY);
    let size = Vec2::new(galley.size().x + 22.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let (bg, stroke, fg) = if resp.is_pointer_button_down_on() {
        (pal::BG_CARD_HOVER, pal::ACCENT, pal::TEXT_PRIMARY)
    } else if resp.hovered() {
        (pal::BG_CARD_HOVER, pal::BORDER_ACTIVE, pal::TEXT_PRIMARY)
    } else {
        (pal::BG_RAISED, pal::BORDER_SUBTLE, pal::TEXT_BODY)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    ui.painter().galley(
        egui::pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr("Parametreler sayfasını açar (Konsol ve performans bölümü)."))
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(title).font(bold_font(11.0)).color(pal::ACCENT));
    ui.add_space(4.0);
}

fn item(ui: &mut egui::Ui, it: &HelpItem) {
    egui::Frame::NONE
        .fill(pal::BG_RAISED)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(tr(it.name)).font(bold_font(13.5)).color(pal::TEXT_PRIMARY));
            ui.add_space(2.0);
            ui.add(egui::Label::new(egui::RichText::new(tr(it.what)).font(body_font(12.5)).color(pal::TEXT_BODY)).wrap());
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(egui::RichText::new(tr("Önerilen:")).font(bold_font(11.5)).color(pal::MINT));
                ui.add(egui::Label::new(egui::RichText::new(tr(it.recommended)).font(body_font(12.0)).color(pal::TEXT_SECONDARY)).wrap());
            });
            if let Some(c) = it.caveat {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(egui::RichText::new(tr("Dikkat:")).font(bold_font(11.5)).color(pal::WARNING));
                    ui.add(egui::Label::new(egui::RichText::new(tr(c)).font(body_font(12.0)).color(pal::TEXT_SECONDARY)).wrap());
                });
            }
        });
    ui.add_space(6.0);
}

pub fn show(app: &mut crate::app::LarpLauncherApp, ctx: &egui::Context) {
    // Capture hook: LARP_QUICK_HELP=1 opens the help panel for screenshots.
    use std::sync::atomic::{AtomicBool, Ordering};
    static HOOK_USED: AtomicBool = AtomicBool::new(false);
    if !HOOK_USED.swap(true, Ordering::Relaxed) && std::env::var("LARP_QUICK_HELP").ok().as_deref() == Some("1") {
        app.quick_help.open = true;
    }
    if !app.quick_help.open {
        return;
    }
    let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("larp_quick_help_backdrop"))
        .order(Order::Debug)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, Sense::click_and_drag());
            ui.painter().rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(178));
        });
    let mut close = false;
    egui::Area::new(Id::new("larp_quick_help_modal"))
        .order(Order::Debug)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(pal::BG_CARD)
                .stroke(Stroke::new(1.2, pal::BORDER_ACTIVE))
                .corner_radius(CornerRadius::same(14))
                .shadow(egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(160) })
                .inner_margin(egui::Margin::same(22))
                .show(ui, |ui| {
                    let w = 600.0_f32.min(screen.width() - 80.0);
                    ui.set_width(w);
                    ui.horizontal(|ui| {
                        let (badge, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                        ui.painter().circle_filled(badge.center(), 14.0, pal::with_alpha(pal::ACCENT, 40));
                        ui.painter().circle_stroke(badge.center(), 14.0, Stroke::new(1.4, pal::ACCENT));
                        ui.painter().text(badge.center(), Align2::CENTER_CENTER, "?", bold_font(16.0), pal::ACCENT);
                        ui.label(egui::RichText::new(tr("Hızlı ayarlar yardımı")).font(bold_font(17.0)).color(pal::TEXT_PRIMARY));
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tr("Bu karttaki her seçenek bir sonraki oyun başlatmasında uygulanır. Değişiklikler otomatik kaydedilir."))
                                .font(body_font(12.0))
                                .color(pal::TEXT_MUTED),
                        )
                        .wrap(),
                    );
                    ui.add_space(8.0);
                    let max_h = (screen.height() - 220.0).max(240.0);
                    egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                        section(ui, tr("SEÇENEKLER"));
                        for it in CONTROLS {
                            item(ui, it);
                        }
                        section(ui, tr("DURUM ŞERİDİ"));
                        for it in STATUS {
                            item(ui, it);
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr("Esc: kapat")).font(mono_font(11.0)).color(pal::TEXT_MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let b = egui::Button::new(egui::RichText::new(tr("Kapat")).font(bold_font(13.0)).color(Color32::WHITE))
                                .fill(pal::ACCENT)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(96.0, 32.0));
                            if ui.add(b).clicked() {
                                close = true;
                            }
                        });
                    });
                });
        });
    if esc || close {
        app.quick_help.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_covers_every_quick_setting_control() {
        let names: Vec<&str> = CONTROLS.iter().map(|c| c.name).collect();
        for n in [
            "Profil",
            "Konsol: Series S / Series X",
            "FPS: 30 / 40 / 60",
            "MFG Unlocker",
            "Streamline FG",
            "D3D12 DRED",
            "İntro Atla",
            "F9 Perf Panel",
            "TR Yama (victory.exe)",
        ] {
            assert!(names.contains(&n), "missing {n}");
        }
        assert_eq!(names.len(), 9);
        assert!(STATUS.iter().any(|s| s.name == "Eksikleri kur"));
        for it in CONTROLS.iter().chain(STATUS) {
            assert!(!it.what.is_empty() && !it.recommended.is_empty());
        }
    }
}
