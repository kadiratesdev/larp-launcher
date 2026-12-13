use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc;

use egui::{Context, RichText, Ui};
use serde_json::value::RawValue;

use crate::app::LarpLauncherApp;
use crate::config::LauncherConfig;
use crate::i18n::tr;
use crate::save_editor::{self, BlockChange, BlockInfo, Changes, Inspection, Profile, TITLE_ID};
use crate::tf;
use crate::theme::{self, body_font, bold_font, display_font, mono_font, pal};

#[derive(Default)]
pub struct SaveEditor {
    profile: Option<Profile>,
    game_image: Option<PathBuf>,
    attempted_image: Option<PathBuf>,
    reading_fields: bool,
    selected: usize,
    draft: Option<Draft>,
    edited: BTreeSet<usize>,
    pending: Option<Confirmation>,
    job: Option<mpsc::Receiver<Result<Output, String>>>,
    status: Option<(String, bool)>,
    allow_close: bool,
    /// v1.14.0: a write into the game save approved in the "Emin misin?" modal.
    approved_write: Option<crate::confirm::SaveWrite>,
    /// A confirmation to open (the editor's inner functions have no access to the app).
    confirm_request: Option<crate::confirm::ConfirmRequest>,
}

struct Draft {
    original: Inspection,
    title: String,
    values: Vec<(String, f64)>,
    tab: EditorTab,
    filter: String,
    raw: Option<RawBlock>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum EditorTab {
    #[default]
    Characters,
    World,
    Items,
    Blocks,
}

struct RawBlock {
    index: usize,
    original: String,
    json: String,
    browser: Option<JsonBrowser>,
}

const INLINE_JSON_LIMIT: usize = 128 * 1024;
const BLOCK_LIMIT: u64 = 16 * 1024 * 1024;

impl RawBlock {
    fn new(index: usize, json: String) -> Self {
        let original = json.clone();
        let browser = (json.len() > INLINE_JSON_LIMIT).then(|| JsonBrowser::new(&json));
        Self {
            index,
            original,
            json,
            browser,
        }
    }

    fn pending_field(&self) -> bool {
        self.browser
            .as_ref()
            .is_some_and(|browser| browser.dirty(&self.json))
    }

    fn set_json(&mut self, json: String) {
        self.json = json;
        self.browser = (self.browser.is_some() || self.json.len() > INLINE_JSON_LIMIT)
            .then(|| JsonBrowser::new(&self.json));
    }
}

#[derive(Clone)]
struct JsonNode {
    name: String,
    range: Range<usize>,
}

struct JsonBrowser {
    route: Vec<JsonNode>,
    children: Vec<JsonNode>,
    value: Option<String>,
    filter: String,
    error: Option<&'static str>,
}

impl JsonBrowser {
    fn new(json: &str) -> Self {
        let root = JsonNode {
            name: tr("Kayıt bloğu").to_owned(),
            range: 0..json.len(),
        };
        let mut browser = Self {
            route: vec![root],
            children: Vec::new(),
            value: None,
            filter: String::new(),
            error: None,
        };
        browser.refresh(json);
        browser
    }

    fn range(&self) -> Range<usize> {
        self.route.last().unwrap().range.clone()
    }

    fn dirty(&self, json: &str) -> bool {
        self.value
            .as_deref()
            .is_some_and(|value| value != &json[self.range()])
    }

    fn refresh(&mut self, json: &str) {
        let range = self.range();
        let part = &json[range.clone()];
        self.children = save_editor::json_child_ranges(part, range.start)
            .into_iter()
            .map(|(name, range)| JsonNode { name, range })
            .collect();
        self.value = (part.len() <= INLINE_JSON_LIMIT).then(|| part.to_owned());
        self.filter.clear();
        self.error = None;
    }

    fn apply(&mut self, json: &mut String) -> Result<(), &'static str> {
        let range = self.range();
        let Some(value) = self.value.as_deref() else {
            return Ok(());
        };
        let replacement = value.trim();
        serde_json::from_str::<&RawValue>(replacement)
            .map_err(|_| tr("Geçerli bir JSON değeri girin."))?;
        if json.len() - range.len() + replacement.len() > BLOCK_LIMIT as usize {
            return Err(tr("JSON blok dosyası 16 MB sınırını aşıyor."));
        }
        let length = replacement.len();
        json.replace_range(range.clone(), replacement);
        for parent in &mut self.route {
            parent.range.end = parent.range.end - range.len() + length;
        }
        self.refresh(json);
        Ok(())
    }
}

impl Draft {
    fn new(original: Inspection) -> Self {
        let title = original.title.clone();
        let values = original
            .fields
            .iter()
            .map(|(key, f)| (key.clone(), f.value))
            .collect();
        Self {
            original,
            title,
            values,
            tab: EditorTab::default(),
            filter: String::new(),
            raw: None,
        }
    }

    fn changes(&self) -> Changes {
        Changes {
            title: (self.title != self.original.title).then(|| self.title.clone()),
            fields: self
                .values
                .iter()
                .filter(|(key, value)| *value != self.original.fields[key].value)
                .cloned()
                .collect(),
            block: self
                .raw
                .as_ref()
                .filter(|raw| raw.json != raw.original)
                .map(|raw| BlockChange {
                    index: raw.index,
                    json: raw.json.clone(),
                }),
        }
    }

    fn dirty(&self) -> bool {
        self.title != self.original.title
            || self
                .raw
                .as_ref()
                .is_some_and(|raw| raw.json != raw.original || raw.pending_field())
            || self
                .values
                .iter()
                .any(|(key, value)| *value != self.original.fields[key].value)
    }
}

enum Confirmation {
    Open(PathBuf),
    Select(usize),
    Close,
}

enum Output {
    Opened(Profile),
    Inspected(Inspection),
    Edited(Profile, Inspection, Option<Result<PathBuf, String>>),
    GameSaved(Profile, PathBuf),
    Exported(PathBuf, bool),
    BlockLoaded(usize, String),
    BlockImported(usize, String),
}

impl SaveEditor {
    fn start(
        &mut self,
        ctx: &Context,
        work: impl FnOnce() -> Result<Output, String> + Send + 'static,
    ) {
        self.status = None;
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) {
        let Some(job) = &self.job else { return };
        let output = match job.try_recv() {
            Ok(output) => output,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(tr("Kayıt işlemi kesildi.").to_owned()),
        };
        self.job = None;
        self.reading_fields = false;
        match output {
            Ok(Output::Opened(profile)) => {
                self.selected = profile
                    .slots
                    .iter()
                    .enumerate()
                    .max_by_key(|(index, slot)| (slot.timestamp, std::cmp::Reverse(*index)))
                    .map_or(0, |(index, _)| index);
                self.profile = Some(profile);
                self.edited.clear();
                self.draft = None;
                self.attempted_image = None;
            }
            Ok(Output::Inspected(details)) => self.draft = Some(Draft::new(details)),
            Ok(Output::Edited(profile, details, saved)) => {
                self.profile = Some(profile);
                self.edited.insert(self.selected);
                let mut next = Draft::new(details);
                if let Some(draft) = self.draft.take() {
                    next.tab = draft.tab;
                    next.filter = draft.filter;
                }
                self.draft = Some(next);
                match saved {
                    Some(Ok(backup)) => self.game_saved(backup),
                    Some(Err(error)) => self.status = Some((tf!("Çalışma kopyası hazır. Oyun kaydına yazılamadı · {0}", error), true)),
                    None => self.status = Some((tr("Değişiklikler çalışma kopyasına uygulandı. Saklamak için dışa aktarın.").to_owned(), false)),
                }
            }
            Ok(Output::GameSaved(profile, backup)) => {
                self.profile = Some(profile);
                self.game_saved(backup);
            }
            Ok(Output::Exported(path, full_profile)) => {
                if full_profile {
                    self.edited.clear();
                }
                self.status = Some((tf!("Dışa aktarıldı · {0}", path.display()), false));
            }
            Ok(Output::BlockLoaded(index, json)) => {
                if let Some(draft) = &mut self.draft {
                    draft.raw = Some(RawBlock::new(index, json));
                }
            }
            Ok(Output::BlockImported(index, json)) => {
                if let Some(raw) = self
                    .draft
                    .as_mut()
                    .and_then(|draft| draft.raw.as_mut())
                    .filter(|raw| raw.index == index)
                {
                    raw.set_json(json);
                }
            }
            Err(error) => self.status = Some((error, true)),
        }
    }

    fn game_saved(&mut self, backup: PathBuf) {
        self.edited.remove(&self.selected);
        self.status = Some((
            tf!("Oyun kaydı güncellendi. Yedek · {0}", backup.display()),
            false,
        ));
    }

    fn has_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::dirty)
    }

    fn image_for(&self, config: &LauncherConfig) -> Option<PathBuf> {
        if let Some(path) = &self.game_image {
            return Some(path.clone());
        }
        let classic = &config.larp_ws.paths;
        let neo = &config.neo_ws.paths;
        let ordered = if self
            .profile
            .as_ref()
            .is_some_and(|p| p.source.starts_with(neo.resolved_data_dir()))
        {
            [neo, classic]
        } else {
            [classic, neo]
        };
        ordered
            .into_iter()
            .filter(|paths| !paths.game_dir.trim().is_empty())
            .map(|paths| paths.game_exe_path())
            .find(|path| path.is_file())
    }

    fn inspect_selected(&mut self, ctx: &Context, image: Option<&std::path::Path>) {
        if self.job.is_some() || self.pending.is_some() || self.draft.is_some() {
            return;
        }
        let (Some(profile), Some(image)) = (&self.profile, image) else {
            return;
        };
        let index = self.selected;
        if profile.slots.get(index).is_none() || self.attempted_image.as_deref() == Some(image) {
            return;
        }
        let profile = profile.clone();
        let image = image.to_owned();
        self.attempted_image = Some(image.clone());
        self.reading_fields = true;
        self.start(ctx, move || {
            profile.inspect(index, &image).map(Output::Inspected)
        });
    }

    fn select_slot(&mut self, index: usize) {
        self.selected = index;
        self.draft = None;
        self.attempted_image = None;
        self.status = None;
    }

    fn open(&mut self, ctx: &Context, path: PathBuf) {
        if self
            .profile
            .as_ref()
            .is_some_and(|profile| profile.is_same_source(&path))
        {
            return;
        }
        self.load_from_disk(ctx, path);
    }

    fn load_from_disk(&mut self, ctx: &Context, path: PathBuf) {
        if !self.edited.is_empty() || self.has_draft() {
            self.pending = Some(Confirmation::Open(path));
        } else {
            self.start(ctx, move || Profile::open(path).map(Output::Opened));
        }
    }

    pub fn handle_close(&mut self, ctx: &Context) {
        if self.allow_close || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.job.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = Some((
                tr("Pencereyi kapatmadan önce kayıt işleminin tamamlanmasını bekleyin.").to_owned(),
                false,
            ));
        } else if !self.edited.is_empty() || self.has_draft() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Confirmation::Close);
        }
    }

    pub fn approve_write(&mut self, kind: crate::confirm::SaveWrite) {
        self.approved_write = Some(kind);
    }

    pub fn show_confirmation(&mut self, ctx: &Context) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::new("save_editor_discard")).show(ctx, |ui| {
            ui.heading(tr("Değişiklikler bırakılsın mı?"));
            ui.label(tr("Kaydedilmemiş değişiklikler kaybolacak."));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let discard =
                    action_button(ui, tr("Değişiklikleri bırak"), Action::Discard, true).clicked();
                let cancel = action_button(ui, tr("Vazgeç"), Action::Neutral, true).clicked();
                (discard, cancel)
            })
            .inner
        });
        if modal.inner.0 {
            match pending {
                Confirmation::Open(path) => {
                    self.start(ctx, move || Profile::open(path).map(Output::Opened))
                }
                Confirmation::Select(index) => self.select_slot(index),
                Confirmation::Close => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        } else if !modal.inner.1 && !modal.should_close() {
            self.pending = Some(pending);
        }
    }
}

pub fn show(app: &mut LarpLauncherApp, ctx: &Context) {
    let game_running = app.is_game_running();
    let editor = &mut app.save_editor;
    let config = &app.config;
    let image = editor.image_for(config);
    editor.inspect_selected(ctx, image.as_deref());
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(pal::BG_DEEP).inner_margin(egui::Margin::symmetric(26, 22)))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let width = ui.available_width().min(1120.0);
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(width);
                        ui.label(RichText::new(tr("Save Editör")).font(display_font(30.0)).color(pal::TEXT_PRIMARY));
                        ui.label(RichText::new(tr("GTA VI hikâye kayıtlarını aç, düzenle ve yeni bir kopya olarak dışa aktar.")).font(body_font(14.0)).color(pal::TEXT_SECONDARY));
                        ui.add_space(18.0);
                        ui.add_enabled_ui(editor.job.is_none(), |ui| toolbar(ui, ctx, config, editor));
                        if editor.job.is_some() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                let label = if editor.reading_fields { tr("Kayıt alanları okunuyor…") } else { tr("Kayıt işlemi sürüyor…") };
                                ui.label(label);
                            });
                        }
                        if let Some((status, error)) = &editor.status {
                            ui.label(RichText::new(status).color(if *error { pal::DANGER } else { pal::SUCCESS }));
                        }
                        ui.add_space(10.0);
                        if let Some(profile) = editor.profile.clone() {
                            let live = LiveGame::from_profile(&profile, config, game_running);
                            ui.add_enabled_ui(editor.job.is_none(), |ui| workspace(ui, ctx, editor, &profile, image.as_deref(), live.as_ref()));
                        }
                    });
                });
            });
        });
    if let Some(req) = app.save_editor.confirm_request.take() {
        crate::confirm::ask(app, ctx, req);
    }
}

#[derive(Clone)]
struct LiveGame {
    running: bool,
    executables: BTreeSet<String>,
}

impl LiveGame {
    fn from_profile(profile: &Profile, config: &LauncherConfig, running: bool) -> Option<Self> {
        let paths = [&config.larp_ws.paths, &config.neo_ws.paths, &config.ayran_ws.paths];
        if !paths
            .iter()
            .any(|path| profile.is_from_title_folder(&path.resolved_data_dir().join(TITLE_ID)))
        {
            return None;
        }
        let mut executables = BTreeSet::from([
            "larp.exe".to_owned(),
            "larp-tr.exe".to_owned(),
            "game_scarlett_master.exe".to_owned(),
        ]);
        for path in paths {
            if let Some(name) = path
                .active_exe_path()
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
            {
                executables.insert(name.to_ascii_lowercase());
            }
        }
        Some(Self {
            running,
            executables,
        })
    }

    fn ensure_closed(&self) -> Result<(), String> {
        if self.running
            || self
                .executables
                .iter()
                .any(|exe| crate::patch::process_running(exe))
        {
            return Err(tr("Oyun açık. Kayda yazmak için oyunu kapatın.").to_owned());
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Action {
    Import,
    Apply,
    Export,
    Neutral,
    Discard,
}

fn action_button(ui: &mut Ui, text: &str, action: Action, enabled: bool) -> egui::Response {
    use egui::Color32;
    let (fill, border, text_color) = match action {
        Action::Import => (pal::ACCENT, pal::ACCENT, theme::action_text(pal::ACCENT)),
        Action::Apply => (pal::SUCCESS, pal::SUCCESS, theme::action_text(pal::SUCCESS)),
        Action::Export => (
            Color32::from_rgb(26, 42, 63),
            Color32::from_rgb(55, 86, 121),
            Color32::from_rgb(194, 221, 255),
        ),
        Action::Neutral => (pal::BG_RAISED, pal::BORDER_ACTIVE, pal::TEXT_PRIMARY),
        Action::Discard => (
            Color32::from_rgb(59, 29, 35),
            Color32::from_rgb(136, 68, 75),
            Color32::from_rgb(255, 196, 197),
        ),
    };
    let enabled = enabled && ui.is_enabled();
    let (fill, border, text_color) = if enabled {
        (fill, border, text_color)
    } else {
        (pal::BG_CARD, pal::BORDER_ACTIVE, pal::TEXT_MUTED)
    };
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (style, background, outline) in [
            (&mut widgets.inactive, fill, border),
            (
                &mut widgets.hovered,
                pal::lerp(fill, Color32::WHITE, 0.09),
                pal::lerp(border, Color32::WHITE, 0.22),
            ),
            (
                &mut widgets.active,
                pal::lerp(fill, Color32::BLACK, 0.08),
                pal::ACCENT_HOVER,
            ),
        ] {
            style.bg_fill = background;
            style.weak_bg_fill = background;
            style.bg_stroke = egui::Stroke::new(1.0, outline);
            style.fg_stroke = egui::Stroke::new(1.0, text_color);
        }
        ui.add_enabled(
            enabled,
            egui::Button::new(RichText::new(text).font(bold_font(13.0)))
                .min_size(egui::vec2(0.0, 32.0)),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
    })
    .inner
}

fn toolbar(ui: &mut Ui, ctx: &Context, config: &LauncherConfig, editor: &mut SaveEditor) {
    theme::card(ui, None, |ui| {
        let classic = config.larp_ws.paths.resolved_data_dir().join(TITLE_ID);
        let neo = config.neo_ws.paths.resolved_data_dir().join(TITLE_ID);
        let ayran = config.ayran_ws.paths.resolved_data_dir().join(TITLE_ID);
        theme::section_title(ui, tr("Kayıt kaynağı"));
        ui.horizontal_wrapped(|ui| {
            if action_button(ui, tr("Dosya içe aktar"), Action::Import, true).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(tr("Kayıt arşivleri"), &["zip", "viss"])
                    .pick_file()
                {
                    editor.open(ctx, path);
                }
            }
            if action_button(ui, tr("Profil klasörü aç"), Action::Neutral, true).clicked() {
                if let Some(path) = rfd::FileDialog::new().pick_folder() {
                    editor.open(ctx, path);
                }
            }
            if action_button(
                ui,
                tr("LarpCity kayıtları"),
                Action::Neutral,
                classic.join("saves").is_dir(),
            )
            .on_disabled_hover_text(tr("Bu kurulumda kayıt klasörü bulunamadı."))
            .clicked()
            {
                editor.open(ctx, classic);
            }
            if action_button(
                ui,
                tr("Neo kayıtları"),
                Action::Neutral,
                neo.join("saves").is_dir(),
            )
            .on_disabled_hover_text(tr("Bu kurulumda kayıt klasörü bulunamadı."))
            .clicked()
            {
                editor.open(ctx, neo);
            }
            if action_button(
                ui,
                tr("Larp-Ayran kayıtları"),
                Action::Neutral,
                ayran.join("saves").is_dir(),
            )
            .on_disabled_hover_text(tr("Bu kurulumda kayıt klasörü bulunamadı."))
            .clicked()
            {
                editor.open(ctx, ayran);
            }
        });
        if editor.profile.is_none() {
            ui.add_space(4.0);
            ui.label(tr("Oyunu kapatın ve 7952987A profil klasörünü, profil ZIP dosyasını veya bir .viss arşivini açın."));
        }
    });
}

fn workspace(
    ui: &mut Ui,
    ctx: &Context,
    editor: &mut SaveEditor,
    profile: &Profile,
    image: Option<&std::path::Path>,
    live: Option<&LiveGame>,
) {
    theme::card(ui, None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Açık profil")).font(bold_font(15.0)));
            let meta = tf!(
                "{0} kayıt yuvası · {1} dosya",
                profile.slots.len(),
                profile.file_count
            );
            ui.label(RichText::new(meta).color(pal::TEXT_SECONDARY));
            if !editor.edited.is_empty() || editor.has_draft() {
                ui.label(RichText::new(tr("Kaydedilmemiş değişiklikler")).color(pal::WARNING));
            }
        });
        ui.add(
            egui::Label::new(
                RichText::new(profile.source.display().to_string())
                    .font(mono_font(11.0))
                    .color(pal::TEXT_MUTED),
            )
            .truncate(),
        )
        .on_hover_text(profile.source.display().to_string());
        if !profile.single_slot && !profile.has_storage {
            ui.label(RichText::new(tr("Bu kopyada storage klasörü eksik. Tam profil aktarımı için saves ve storage birlikte gerekir.")).color(pal::WARNING));
        }
        ui.add_space(6.0);
        let can_export = !editor.has_draft();
        ui.horizontal_wrapped(|ui| {
            if action_button(ui, tr("Diskten yenile"), Action::Neutral, true).clicked() {
                editor.load_from_disk(ctx, profile.source.clone());
            }
            if profile.single_slot {
                return;
            }
            if action_button(
                ui,
                tr("Profili ZIP olarak dışa aktar"),
                Action::Export,
                can_export,
            )
            .on_disabled_hover_text(tr(
                "Önce taslaktaki değişiklikleri uygulayın veya sıfırlayın.",
            ))
            .clicked()
            {
                let name = format!(
                    "gta-vi-save-{}.zip",
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                );
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("ZIP", &["zip"])
                    .set_file_name(name)
                    .save_file()
                {
                    let profile = profile.clone();
                    editor.start(ctx, move || {
                        profile.export_zip(&path)?;
                        Ok(Output::Exported(path, true))
                    });
                }
            }
            if action_button(
                ui,
                tr("Profili klasör olarak dışa aktar"),
                Action::Neutral,
                can_export,
            )
            .on_disabled_hover_text(tr(
                "Önce taslaktaki değişiklikleri uygulayın veya sıfırlayın.",
            ))
            .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("Yeni 7952987A klasörünün konumunu seçin"))
                    .pick_folder()
                {
                    let profile = profile.clone();
                    editor.start(ctx, move || {
                        profile
                            .export_folder(&path)
                            .map(|p| Output::Exported(p, true))
                    });
                }
            }
        });
    });
    ui.add_space(12.0);
    theme::card(ui, None, |ui| {
        theme::section_title(ui, tr("Hikâye kayıtları"));
        if profile.slots.is_empty() {
            ui.label(tr("Bu profilde tanınan bir GTA VI hikâye kaydı yok."));
            return;
        }
        let selected = &profile.slots[editor.selected];
        egui::ComboBox::from_id_salt("save_editor_slots")
            .width(ui.available_width().min(560.0))
            .selected_text(format!("{} · {}", selected.id, selected.title))
            .show_ui(ui, |ui| {
                for (index, slot) in profile.slots.iter().enumerate() {
                    if ui
                        .selectable_label(
                            index == editor.selected,
                            format!("{} · {}", slot.id, slot.title),
                        )
                        .clicked()
                        && index != editor.selected
                    {
                        if editor.has_draft() {
                            editor.pending = Some(Confirmation::Select(index));
                        } else {
                            editor.select_slot(index);
                            editor.inspect_selected(ctx, image);
                        }
                    }
                }
            });
        let slot = &profile.slots[editor.selected];
        ui.horizontal_wrapped(|ui| {
            if slot.id == "SARC0015" {
                ui.label(tr("Otomatik kayıt"));
            }
            if let Some(completion) = slot.completion {
                ui.label(tf!("İlerleme {0}", format!("{completion:.1}%")));
            }
            if let Some(time) = slot
                .timestamp
                .and_then(|secs| chrono::DateTime::from_timestamp(secs, 0))
            {
                ui.label(
                    time.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string(),
                );
            }
        });
        ui.add_space(6.0);
        edit_slot(ui, ctx, editor, profile, image, live);
    });
}

fn edit_slot(
    ui: &mut Ui,
    ctx: &Context,
    editor: &mut SaveEditor,
    profile: &Profile,
    image: Option<&std::path::Path>,
    live: Option<&LiveGame>,
) {
    let approved = editor.approved_write.take();
    let mut ask_copy = false;
    ui.horizontal_wrapped(|ui| {
        if let Some(game) =
            live.filter(|_| profile.has_pending_game_save(editor.selected) && !editor.has_draft())
        {
            if action_button(
                ui,
                tr("Çalışma kopyasını oyuna kaydet"),
                Action::Apply,
                !game.running,
            )
            .on_disabled_hover_text(tr("Oyun açık. Kayda yazmak için oyunu kapatın."))
            .clicked()
            {
                ask_copy = true;
            }
            let approved_copy = approved == Some(crate::confirm::SaveWrite::CopyToGame) && !game.running;
            if approved_copy {
                let mut profile = profile.clone();
                let index = editor.selected;
                let game = game.clone();
                editor.start(ctx, move || {
                    let backup = profile.save_to_game(index, || game.ensure_closed())?;
                    Ok(Output::GameSaved(profile, backup))
                });
            }
        }
        if ask_copy {
            editor.confirm_request = Some(crate::confirm::request_for_save_editor(crate::confirm::SaveWrite::CopyToGame));
        }
        let label = if image.is_some() {
            tr("Oyun dosyasını değiştir")
        } else {
            tr("Oyun dosyası seç")
        };
        let action = if image.is_some() {
            Action::Neutral
        } else {
            Action::Import
        };
        if action_button(ui, label, action, !editor.has_draft())
            .on_disabled_hover_text(tr(
                "Önce taslaktaki değişiklikleri uygulayın veya sıfırlayın.",
            ))
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("EXE", &["exe"])
                .pick_file()
            {
                editor.game_image = Some(path.clone());
                editor.draft = None;
                editor.attempted_image = None;
                editor.inspect_selected(ctx, Some(&path));
            }
        }
        if let Some(image) = image {
            ui.add(
                egui::Label::new(
                    RichText::new(crate::ui::short_path(&image.display().to_string(), 62))
                        .font(mono_font(11.0))
                        .color(pal::TEXT_SECONDARY),
                )
                .truncate(),
            )
            .on_hover_text(image.display().to_string());
        } else {
            ui.label(tr(
                "Düzenlemek için game_scarlett_master.exe dosyasını seçin.",
            ));
        }
    });
    ui.horizontal_wrapped(|ui| {
        if action_button(
            ui,
            tr("Yuvayı .viss olarak dışa aktar"),
            Action::Export,
            !editor.has_draft(),
        )
        .on_disabled_hover_text(tr(
            "Önce taslaktaki değişiklikleri uygulayın veya sıfırlayın.",
        ))
        .clicked()
        {
            let index = editor.selected;
            let name = format!("{}.viss", profile.slots[index].id);
            if let Some(path) = rfd::FileDialog::new()
                .add_filter(tr("Kayıt yuvası arşivi"), &["viss"])
                .set_file_name(name)
                .save_file()
            {
                let profile = profile.clone();
                editor.start(ctx, move || {
                    profile.export_slot(index, &path)?;
                    Ok(Output::Exported(path, profile.single_slot))
                });
            }
        }
        if editor.draft.is_none()
            && editor.job.is_none()
            && editor.attempted_image.is_some()
            && action_button(
                ui,
                tr("Kayıt alanlarını yeniden oku"),
                Action::Neutral,
                image.is_some(),
            )
            .clicked()
        {
            editor.attempted_image = None;
            editor.inspect_selected(ctx, image);
        }
    });

    let Some(draft) = &mut editor.draft else {
        return;
    };
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for (tab, label) in [
            (EditorTab::Characters, tr("Karakterler")),
            (EditorTab::World, tr("Dünya")),
            (EditorTab::Items, tr("Para ve envanter")),
            (EditorTab::Blocks, tr("Kayıt blokları")),
        ] {
            if theme::tab_button(ui, label, draft.tab == tab).clicked() {
                draft.tab = tab;
            }
        }
    });
    let mut apply = false;
    ui.horizontal_wrapped(|ui| {
        let title_valid = !draft.title.trim().is_empty()
            && draft.title.encode_utf16().count() <= 127
            && !draft.title.chars().any(char::is_control);
        let pending_field = draft.raw.as_ref().is_some_and(RawBlock::pending_field);
        let hint = if live.is_some_and(|game| game.running) {
            tr("Oyun açık. Kayda yazmak için oyunu kapatın.")
        } else if pending_field {
            tr("Önce açık alanı taslağa uygulayın.")
        } else if !title_valid {
            tr("Kayıt adı 1–127 karakter olmalı.")
        } else {
            tr("Uygulanacak değişiklik yok.")
        };
        apply = action_button(
            ui,
            if live.is_some() {
                tr("Oyuna kaydet")
            } else {
                tr("Çalışma kopyasına uygula")
            },
            Action::Apply,
            draft.dirty()
                && title_valid
                && image.is_some()
                && !pending_field
                && live.is_none_or(|game| !game.running),
        )
        .on_disabled_hover_text(hint)
        .clicked();
        if action_button(ui, tr("Değerleri sıfırla"), Action::Neutral, draft.dirty()).clicked() {
            draft.title.clone_from(&draft.original.title);
            for (key, value) in &mut draft.values {
                *value = draft.original.fields[key].value;
            }
            if let Some(raw) = &mut draft.raw {
                raw.set_json(raw.original.clone());
            }
        }
    });
    ui.add_space(6.0);
    if approved == Some(crate::confirm::SaveWrite::ApplyDraft) {
        apply = true;
    }
    if apply && live.is_some() && approved != Some(crate::confirm::SaveWrite::ApplyDraft) {
        editor.confirm_request = Some(crate::confirm::request_for_save_editor(crate::confirm::SaveWrite::ApplyDraft));
        apply = false;
    }
    if apply {
        let changes = draft.changes();
        let image = image.unwrap().to_owned();
        let index = editor.selected;
        let mut profile = profile.clone();
        let live = live.cloned();
        editor.start(ctx, move || {
            let details = profile.edit(index, &image, &changes)?;
            let saved = live.map(|game| profile.save_to_game(index, || game.ensure_closed()));
            Ok(Output::Edited(profile, details, saved))
        });
        return;
    }
    if draft.tab == EditorTab::Blocks {
        let Some(action) = block_editor(ui, draft) else {
            return;
        };
        let Some(image) = image.map(std::path::Path::to_owned) else {
            return;
        };
        let profile = profile.clone();
        let slot = editor.selected;
        editor.start(ctx, move || match action {
            BlockAction::Load(index) => profile
                .read_block(slot, &image, index)
                .map(|json| Output::BlockLoaded(index, json)),
            BlockAction::Import(index, path) => {
                let source = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                let mut text = String::new();
                source
                    .take(BLOCK_LIMIT + 1)
                    .read_to_string(&mut text)
                    .map_err(|e| e.to_string())?;
                if text.len() as u64 > BLOCK_LIMIT {
                    return Err(tr("JSON blok dosyası 16 MB sınırını aşıyor.").to_owned());
                }
                Ok(Output::BlockImported(
                    index,
                    text.trim_start_matches('\u{feff}').to_owned(),
                ))
            }
            BlockAction::Export(json, path) => {
                let directory = path.parent().unwrap_or_else(|| std::path::Path::new("."));
                let mut temp =
                    tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
                temp.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
                temp.persist_noclobber(&path)
                    .map_err(|e| e.error.to_string())?;
                Ok(Output::Exported(path, false))
            }
        });
    } else {
        edit_fields(ui, draft);
    }
}

fn field_tab(key: &str) -> EditorTab {
    if key.starts_with("item.") || matches!(key, "cash" | "stash") {
        EditorTab::Items
    } else if key.starts_with("clock") || key.starts_with("checkpoint") || key == "health" {
        EditorTab::World
    } else {
        EditorTab::Characters
    }
}

fn field_label(key: &str, label: Option<&str>) -> String {
    if let Some((name, id)) = key.split_once('.') {
        let name = if name == "jason" { "Jason" } else { "Lucia" };
        if let Some(index) = id.strip_prefix("skill.") {
            return tf!("{0} beceri yuvası {1}", name, index);
        }
        if let Some(index) = id.strip_prefix("armour.") {
            return tf!("{0} zırh parçası {1}", name, index);
        }
    }
    match key {
        "relationship" => tr("Jason ve Lucia ilişki puanı"),
        "relationshipLevel" => tr("İlişki seviyesi"),
        "jason.crime" => tr("Jason suç profili puanı"),
        "lucia.crime" => tr("Lucia suç profili puanı"),
        "jason.profileLevel" => tr("Jason kırılma noktası seviyesi"),
        "lucia.profileLevel" => tr("Lucia kırılma noktası seviyesi"),
        "jason.ability" => tr("Jason özel yetenek göstergesi"),
        "lucia.ability" => tr("Lucia özel yetenek göstergesi"),
        "health" => tr("Aktif karakterin canı"),
        "cash" => tr("Nakit"),
        "stash" => tr("Saklanan para"),
        "clockHour" => tr("Oyun saati"),
        "clockMinute" => tr("Oyun dakikası"),
        "clockSecond" => tr("Oyun saniyesi"),
        "checkpointHour" => tr("Kontrol noktası saati"),
        "checkpointMinute" => tr("Kontrol noktası dakikası"),
        _ => label.unwrap_or(key),
    }
    .to_owned()
}

fn edit_fields(ui: &mut Ui, draft: &mut Draft) {
    if draft.tab == EditorTab::Items && draft.values.iter().any(|(key, _)| key.starts_with("item."))
    {
        if action_button(ui, tr("Mevcut cephaneyi doldur"), Action::Neutral, true).clicked() {
            for (key, value) in &mut draft.values {
                if key.starts_with("item.") {
                    *value = draft.original.fields[key].max;
                }
            }
        }
    }
    let matching = draft
        .values
        .iter_mut()
        .filter(|(key, _)| field_tab(key) == draft.tab);
    let mut rendered = false;
    let mut linked_values = Vec::new();
    egui::Grid::new(("save_editor_fields", draft.tab as u8))
        .striped(true)
        .spacing([20.0, 7.0])
        .show(ui, |ui| {
            if draft.tab == EditorTab::Characters {
                ui.label(tr("Kayıt adı"));
                ui.add(
                    egui::TextEdit::singleline(&mut draft.title)
                        .char_limit(127)
                        .desired_width(320.0),
                );
                ui.end_row();
            }
            for (key, value) in matching {
                rendered = true;
                let field = &draft.original.fields[key];
                let label = ui.label(field_label(key, field.label.as_deref()));
                if key == "relationshipLevel" {
                    label.on_hover_text(tr("İlişki seviyesi puandan ayrı kaydedilir."));
                }
                // Notes are informational only; they never lock the field. They go away
                // once the value is changed.
                let note = match field.note.as_deref() {
                    Some("story_locked") => {
                        Some(tr("Hikâye bu aşamada ilişki puanını kilitliyor."))
                    }
                    Some("irredeemable") => {
                        Some(tr("Suç profili kalıcı kırılma noktasına ulaştı."))
                    }
                    Some("calculated") => Some(tr("Bu seviyeyi oyun belirler.")),
                    Some("linked_crime_profile") => {
                        Some(tr("−100 üzerindeki yeni puanlar bu seviyeyi sıfırlar."))
                    }
                    Some(_) => Some(tr("Bu değer bilinen düzenleme aralığının dışında.")),
                    None => None,
                }
                .filter(|_| *value == field.value);
                {
                    let previous_value = *value;
                    let response = ui.add(
                        egui::DragValue::new(value)
                            .range(field.min..=field.max)
                            .fixed_decimals(field.decimals)
                            .speed(if field.decimals == 0 { 1.0 } else { 0.1 }),
                    );
                    if let Some(note) = note {
                        response.on_hover_text(note);
                    }
                    if let Some(character) = key.strip_suffix(".crime") {
                        let level_key = format!("{character}.profileLevel");
                        let level = draft.original.fields.get(&level_key);
                        let preset = ui.horizontal(|ui| {
                            let preset = if ui.button(tr("Profesyonel")).clicked() {
                                Some(4.0)
                            } else if ui.button(tr("Sertleşmiş")).clicked() {
                                Some(-25.0)
                            } else {
                                None
                            };
                            if let Some(note) = note {
                                ui.label(RichText::new(note).color(pal::TEXT_MUTED));
                            }
                            preset
                        });
                        if let Some(score) = preset.inner {
                            *value = score;
                        }
                        if let Some(level) = level {
                            if preset.inner.is_some() || *value != previous_value {
                                // Above the breaking point the level is 0; back at it, the
                                // saved level returns.
                                let target = if *value > field.min { 0.0 } else { level.value };
                                linked_values.push((level_key, target));
                            }
                        }
                    } else if let Some(character) = key.strip_suffix(".profileLevel") {
                        let crime_key = format!("{character}.crime");
                        if let Some(crime) = draft.original.fields.get(&crime_key) {
                            if *value != previous_value {
                                // A level above 0 means the score sits at the breaking point.
                                let target = if *value > 0.0 { crime.min } else { crime.value };
                                linked_values.push((crime_key, target));
                            }
                        }
                        if let Some(note) = note {
                            ui.label(RichText::new(note).color(pal::TEXT_MUTED));
                        }
                    } else if key == "relationship"
                        || key.ends_with(".ability")
                        || key.contains(".armour.")
                    {
                        if ui.button(tr("Üst sınıra ayarla")).clicked() {
                            *value = field.max;
                            if key == "relationship"
                                && draft.original.fields.contains_key("relationshipLevel")
                            {
                                // These cap and level pairs occur together in game-written saves.
                                let level = match field.max as u8 {
                                    69 => Some(2.0),
                                    100 => Some(3.0),
                                    _ => None,
                                };
                                if let Some(level) = level {
                                    linked_values.push(("relationshipLevel".to_owned(), level));
                                }
                            }
                        }
                    }
                }
                ui.end_row();
            }
        });
    for (linked_key, value) in linked_values {
        if let Some((_, field)) = draft.values.iter_mut().find(|(key, _)| *key == linked_key) {
            *field = value;
        }
    }
    if !rendered {
        ui.label(tr("Bu yuvada bu bölüm için tanınan düzenleme alanı yok."));
    }
}

enum BlockAction {
    Load(usize),
    Import(usize, PathBuf),
    Export(String, PathBuf),
}

fn block_label(block: &BlockInfo) -> String {
    let name = match block.hash.as_str() {
        "22a87829" => tr("Karakterler ve ilişki"),
        "9653b39d" => tr("Kıyafet ve görünüm"),
        "d3f59a5e" => tr("Envanter, silah ve para"),
        "7e56d644" => tr("Araçlar"),
        "72194fcc" => tr("Garajlar"),
        "e20d2759" => tr("Hikâye kıyafetleri"),
        "6ac593ca" => tr("Harita keşfi"),
        "7dae2735" => tr("Mini harita"),
        "6296c122" => tr("Banka hareketleri"),
        "3000010d" => tr("Meydan okumalar"),
        "e83610aa" => tr("Görev meydan okumaları"),
        "e9bcf3c7" => tr("Soygunlar"),
        "3a4cbf5d" => tr("Soygun kayıtları"),
        "d9851844" => tr("Görev akışı"),
        "930cf081" => tr("Suç profili olayları"),
        "138c815f" => tr("Kolluk kayıtları"),
        "39f9d084" => tr("Araç takibi"),
        "4bd07eca" => tr("Araç çağırma"),
        "46f14889" => tr("Karakter fiziği"),
        "0635cbd9" => tr("İstatistikler"),
        "5299e475" => tr("Hikâye ilerlemesi"),
        "765fb4e3" => tr("Dünya değişkenleri"),
        "5399d3f4" => tr("Dünya kaydı"),
        "e528fe31" => tr("Aktif karakter"),
        "ec2a7ce9" => tr("Başlangıç konumu"),
        _ if block.script => tr("Betik bloğu"),
        _ => tr("Oyun bloğu"),
    };
    format!(
        "{name} · {} · {}",
        block.hash,
        crate::saves::human_bytes(block.bytes as u64)
    )
}

fn block_editor(ui: &mut Ui, draft: &mut Draft) -> Option<BlockAction> {
    ui.label(tr("Blok düzenleme, seçili JSON bloğunu değiştirir. Oyun içi bağlantıları olan alanlarda uyumlu değerler kullanın."));
    ui.add(
        egui::TextEdit::singleline(&mut draft.filter)
            .hint_text(tr("Blok adı veya kimliği ara"))
            .desired_width(340.0),
    );
    let search = draft.filter.trim().to_lowercase();
    let current = draft.raw.as_ref().map(|raw| raw.index);
    let changing = draft
        .raw
        .as_ref()
        .is_some_and(|raw| raw.json != raw.original || raw.pending_field());
    let mut action = None;
    ui.add_enabled_ui(!changing, |ui| {
        egui::ComboBox::from_id_salt("save_editor_blocks")
            .width(400.0)
            .height(320.0)
            .selected_text(
                current
                    .map(|index| block_label(&draft.original.blocks[index]))
                    .unwrap_or_else(|| tr("Kayıt bloğu seç").to_owned()),
            )
            .show_ui(ui, |ui| {
                for block in &draft.original.blocks {
                    let label = block_label(block);
                    if label.to_lowercase().contains(&search)
                        && ui
                            .selectable_label(current == Some(block.index), label)
                            .clicked()
                        && current != Some(block.index)
                    {
                        action = Some(BlockAction::Load(block.index));
                    }
                }
            });
    });
    let Some(raw) = &mut draft.raw else {
        return action;
    };
    if raw.json.len() > INLINE_JSON_LIMIT && raw.browser.is_none() {
        raw.browser = Some(JsonBrowser::new(&raw.json));
    }
    let pending = raw.pending_field();
    ui.horizontal_wrapped(|ui| {
        if action_button(ui, tr("Blok JSON içe aktar"), Action::Neutral, !pending).clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .pick_file()
            {
                action = Some(BlockAction::Import(raw.index, path));
            }
        }
        if action_button(ui, tr("Blok JSON dışa aktar"), Action::Export, !pending).clicked() {
            let name = format!("{}.json", draft.original.blocks[raw.index].hash);
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .set_file_name(name)
                .save_file()
            {
                action = Some(BlockAction::Export(raw.json.clone(), path));
            }
        }
        if changing && ui.button(tr("Blok değişikliğini sıfırla")).clicked() {
            raw.set_json(raw.original.clone());
        }
        if raw.json.len() <= INLINE_JSON_LIMIT && !pending {
            let label = if raw.browser.is_some() {
                tr("Tüm bloğu göster")
            } else {
                tr("Alanlara göz at")
            };
            if ui.button(label).clicked() {
                raw.browser = if raw.browser.is_some() {
                    None
                } else {
                    Some(JsonBrowser::new(&raw.json))
                };
            }
        }
    });
    if let Some(browser) = &mut raw.browser {
        browse_json(ui, browser, &mut raw.json);
    } else {
        egui::ScrollArea::vertical()
            .id_salt("save_block_json")
            .max_height(340.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut raw.json)
                        .code_editor()
                        .desired_rows(13)
                        .desired_width(f32::INFINITY),
                );
            });
    }
    action
}

fn browse_json(ui: &mut Ui, browser: &mut JsonBrowser, json: &mut String) {
    let pending = browser.dirty(json);
    ui.horizontal_wrapped(|ui| {
        let mut depth = None;
        for (index, ancestor) in browser.route.iter().enumerate() {
            if ui
                .add_enabled(
                    !pending && index + 1 != browser.route.len(),
                    egui::Button::new(&ancestor.name),
                )
                .clicked()
            {
                depth = Some(index + 1);
            }
        }
        if let Some(depth) = depth {
            browser.route.truncate(depth);
            browser.refresh(json);
        }
    });
    if !browser.children.is_empty() {
        ui.add_enabled_ui(!pending, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut browser.filter)
                    .hint_text(tr("Bu bölümde alan ara"))
                    .desired_width(320.0),
            );
            let filter = browser.filter.trim().to_ascii_lowercase();
            let children: Vec<_> = browser
                .children
                .iter()
                .filter(|node| node.name.to_ascii_lowercase().contains(&filter))
                .collect();
            let mut entered = None;
            egui::ScrollArea::vertical()
                .id_salt("save_json_fields")
                .max_height(170.0)
                .show_rows(ui, 23.0, children.len(), |ui, rows| {
                    for index in rows {
                        let node = children[index];
                        let value = &json[node.range.clone()];
                        let preview = if value.len() > 80 {
                            format!("… · {}", crate::saves::human_bytes(value.len() as u64))
                        } else {
                            value.to_owned()
                        };
                        if ui
                            .selectable_label(false, format!("{}   {preview}", node.name))
                            .clicked()
                        {
                            entered = Some(node.clone());
                        }
                    }
                });
            if let Some(node) = entered {
                browser.route.push(node);
                browser.refresh(json);
            }
        });
    }
    if let Some(value) = &mut browser.value {
        let one_line = !value.contains('\n') && !value.trim_start().starts_with(['{', '[']);
        if one_line {
            ui.add(
                egui::TextEdit::singleline(value)
                    .code_editor()
                    .desired_width(f32::INFINITY),
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt("save_json_value")
                .max_height(210.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(value)
                            .code_editor()
                            .desired_rows(7)
                            .desired_width(f32::INFINITY),
                    );
                });
        }
        let changed = browser.dirty(json);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(changed, egui::Button::new(tr("Alanı taslağa uygula")))
                .clicked()
            {
                browser.error = browser.apply(json).err();
            }
            if ui
                .add_enabled(changed, egui::Button::new(tr("Alanı sıfırla")))
                .clicked()
            {
                browser.refresh(json);
            }
        });
        if let Some(error) = browser.error {
            ui.label(RichText::new(error).color(pal::DANGER));
        }
    }
}
