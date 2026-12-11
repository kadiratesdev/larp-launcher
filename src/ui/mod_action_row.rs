//! One action row shared by every mod card ("Hazır modlar" and "Kurulu modlar"), so the options
//! and their order cannot drift apart:
//!   1. Kur / Yeniden kur
//!   2. Güncelle (tag) when an update exists, otherwise Güncellemeyi denetle
//!   3. Devre dışı bırak / Etkinleştir
//!   4. Kaldır
//!   5. Görüntüle
//! An action that does not apply is shown disabled with a tooltip that says why.

use crate::i18n::tr;

#[derive(Clone, Debug)]
pub struct Slot {
    pub label: String,
    pub enabled: bool,
    pub tip: String,
}

impl Slot {
    pub fn on(label: impl Into<String>) -> Self {
        Slot { label: label.into(), enabled: true, tip: String::new() }
    }
    pub fn off(label: impl Into<String>, why: impl Into<String>) -> Self {
        Slot { label: label.into(), enabled: false, tip: why.into() }
    }
    pub fn when(cond: bool, label: impl Into<String>, why: impl Into<String>) -> Self {
        let label = label.into();
        if cond { Slot::on(label) } else { Slot::off(label, why) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowHit {
    Install,
    CheckOrUpdate,
    Toggle,
    Remove,
    View,
}

pub struct ActionRow {
    pub install: Slot,
    pub check_or_update: Slot,
    pub toggle: Slot,
    pub remove: Slot,
    pub view: Slot,
}

fn button(ui: &mut egui::Ui, slot: &Slot) -> bool {
    let mut r = ui.add_enabled(slot.enabled, egui::Button::new(slot.label.as_str()).wrap_mode(egui::TextWrapMode::Extend));
    if !slot.tip.is_empty() {
        r = if slot.enabled { r.on_hover_text(slot.tip.as_str()) } else { r.on_disabled_hover_text(slot.tip.as_str()) };
    }
    r.clicked()
}

pub fn action_row(ui: &mut egui::Ui, row: &ActionRow) -> Option<RowHit> {
    let mut hit = None;
    ui.horizontal_wrapped(|ui| {
        if button(ui, &row.install) {
            hit = Some(RowHit::Install);
        }
        if button(ui, &row.check_or_update) {
            hit = Some(RowHit::CheckOrUpdate);
        }
        if button(ui, &row.toggle) {
            hit = Some(RowHit::Toggle);
        }
        if button(ui, &row.remove) {
            hit = Some(RowHit::Remove);
        }
        if button(ui, &row.view) {
            hit = Some(RowHit::View);
        }
    });
    hit
}

/// Toggle label: "Devre dışı bırak" when active, "Etkinleştir" when disabled.
pub fn toggle_label(disabled: bool) -> &'static str {
    if disabled { tr("Etkinleştir") } else { tr("Devre dışı bırak") }
}

/// Second slot: an available update becomes "Güncelle (tag)", otherwise "Güncellemeyi denetle".
pub fn check_or_update_label(update_tag: Option<&str>) -> String {
    match update_tag {
        Some(t) => crate::tf!("Güncelle ({0})", t),
        None => tr("Güncellemeyi denetle").to_string(),
    }
}

pub fn install_label(installed: bool, tag: Option<&str>) -> String {
    match (installed, tag) {
        (true, _) => tr("Yeniden kur").to_string(),
        (false, Some(t)) => crate::tf!("Kur ({0})", t),
        (false, None) => tr("Kur").to_string(),
    }
}
use crate::mod_manage::Presence;

pub struct RowInput {
    pub presence: Presence,
    /// Game running or build running.
    pub blocked: bool,
    /// A job of this mod is running.
    pub busy: bool,
    pub checking: bool,
    pub latest_known: bool,
    pub update_available: bool,
    pub latest_tag: Option<String>,
    /// Why installing is impossible besides blocked/busy (e.g. game not installed).
    pub install_block: Option<String>,
    /// Some ready mods have no release check.
    pub has_release_check: bool,
}

pub fn ready_row(i: &RowInput) -> ActionRow {
    let installed = i.presence != Presence::Absent;
    let disabled = i.presence == Presence::Disabled;
    let busy_why = tr("Oyun veya derleme çalışırken ya da bir işlem sürerken bu yapılamaz.");
    let can_write = !i.blocked && !i.busy;

    let ilabel = install_label(installed, if installed { None } else { i.latest_tag.as_deref() });
    let install = if let Some(why) = &i.install_block {
        Slot::off(ilabel, why.clone())
    } else if !can_write {
        Slot::off(ilabel, busy_why)
    } else if !i.latest_known {
        Slot::off(ilabel, tr("Önce sürüm bilgisini denetleyin."))
    } else {
        Slot::on(ilabel)
    };

    let upd = if i.update_available && i.presence == Presence::Active { i.latest_tag.as_deref() } else { None };
    let clabel = check_or_update_label(upd);
    let check_or_update = if !i.has_release_check {
        Slot::off(clabel, tr("Bu modun sürüm takibi yok."))
    } else if upd.is_some() {
        Slot::when(can_write && i.latest_known, clabel, busy_why)
    } else {
        Slot::when(!i.checking, clabel, tr("Sürüm bilgisi sorgulanıyor…"))
    };

    let tlabel = toggle_label(disabled);
    let toggle = if !installed {
        Slot::off(tlabel, tr("Kurulu değil."))
    } else {
        Slot::when(can_write, tlabel, busy_why)
    };
    let remove = if !installed {
        Slot::off(tr("Kaldır"), tr("Kurulu değil."))
    } else {
        Slot::when(can_write, tr("Kaldır"), busy_why)
    };
    ActionRow {
        install,
        check_or_update,
        toggle,
        remove,
        view: Slot::on(tr("Görüntüle")),
    }
}

/// Plain file in "Kurulu modlar": no install source and no release check.
pub fn file_row(enabled_mod: bool, can_write: bool) -> ActionRow {
    let why = tr("Bu mod için indirme kaynağı yok; yeni dosyayı 'Mod ekle' ile ekleyin.");
    let busy_why = tr("Oyun veya derleme çalışırken ya da bir işlem sürerken bu yapılamaz.");
    ActionRow {
        install: Slot::off(tr("Yeniden kur"), why),
        check_or_update: Slot::off(tr("Güncellemeyi denetle"), tr("Bu modun sürüm takibi yok.")),
        toggle: Slot::when(can_write, toggle_label(!enabled_mod), busy_why),
        remove: Slot::when(can_write, tr("Kaldır"), busy_why),
        view: Slot::on(tr("Görüntüle")),
    }
}
