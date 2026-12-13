//! v1.14.0 "Emin misin?" step for critical buttons: long jobs (pipeline preload, builds,
//! downloads), version switches, mod changes and anything that writes game files.
//!
//! One reusable modal (`crate::ui::confirm_ui`). A button calls [`ask`]; the action runs only
//! after the user confirms. Non-destructive long actions may offer "Bir daha sorma", which is
//! stored in `config.json` (`extras.confirm_skip`). Destructive actions always ask.

use crate::app::LarpLauncherApp;
use crate::github::GhRelease;
use crate::i18n::tr;
use crate::larp_versions::Target;
use crate::tf;

/// Keys for "Bir daha sorma" (stored in config.json).
pub const SKIP_PRELOAD: &str = "preload";
pub const SKIP_BUILD: &str = "build";
pub const SKIP_VERSION_SWITCH: &str = "version_switch";
pub const SKIP_RELEASE_DOWNLOAD: &str = "release_download";
pub const SKIP_LAUNCHER_UPDATE: &str = "launcher_update";
pub const SKIP_MOD_CHANGE: &str = "mod_change";
pub const SKIP_KEROSENE: &str = "kerosene_install";
pub const SKIP_AYRAN_INSTALL: &str = "ayran_install";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModKind {
    Trainer,
    Kerosene,
    OptiScaler,
    TrueKeys,
}

impl ModKind {
    pub fn label(self) -> &'static str {
        match self {
            ModKind::Trainer => "Trainer",
            ModKind::Kerosene => "Kerosene",
            ModKind::OptiScaler => "OptiScaler",
            ModKind::TrueKeys => "TrueKeys",
        }
    }
}

/// XeMFG bundle card (install or update = Install; Uninstall puts the originals back).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XeOp {
    Install,
    Uninstall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModOp {
    Install,
    Enable,
    Disable,
}

/// Which Save Editor button writes into the game's save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveWrite {
    /// "Çalışma kopyasını oyuna kaydet"
    CopyToGame,
    /// "Oyuna kaydet" (apply the draft and write it into the game save)
    ApplyDraft,
}

#[derive(Clone, Debug)]
pub enum ConfirmAction {
    /// Pipeline Preload (LARP_PRELOAD=1).
    Preload,
    /// Source build / update and build / "Çek, derle ve kur".
    Build { open_build_tab: bool },
    /// Update banner "Derle ve kur".
    BannerBuild,
    /// Cancel a running build.
    CancelBuild,
    /// Download (if needed) + activate a release; `launch_after` = quick start "kur ve oyna".
    InstallActivateRelease { rel: GhRelease, launch_after: bool },
    /// Download a release into the store only.
    DownloadRelease(GhRelease),
    /// Larp-Ayran: download, verify and install a release (never builds).
    InstallAyran(GhRelease),
    /// Activate an installed release or the stored source build.
    Activate { target: Target, launch_after: bool },
    /// Delete a downloaded release from the store.
    RemoveRelease(String),
    /// Launcher self-update ("Bu sürüme geç" on the Sürümler page).
    LauncherUpdate { rel: GhRelease },
    ApplyModProfile(usize),
    DeleteModProfile(usize),
    ToggleMod { name: String, enable: bool },
    /// Trainer / Kerosene / OptiScaler / TrueKeys install, enable, disable.
    ModTool { kind: ModKind, op: ModOp },
    /// XeMFG bundle (eziogg): install / update / repair or uninstall. approved = the archive
    /// digest the user was shown when the release is not on the launcher's reviewed list.
    XeMfg { op: XeOp, approved: Option<String> },
    /// Turkish patch from emretascii/gta6-tr-yama into the active project's mods\. `replace_existing`: a different Turkish patch is there.
    InstallTrYama { replace_existing: bool },
    /// Common mod actions: disable / enable / remove (remove moves files to mods\patch-backup). `file` = a plain "Kurulu modlar" file.
    ManageMod { ready: Option<crate::mod_manage::ReadyMod>, file: Option<(String, bool)>, op: ManageOp },
    /// Copy the LarpCity saves into an empty Larp-Ayran saves folder.
    ImportAyranSaves,
    /// Copy a shader / pipeline cache (source = its cache folder) into Larp-Ayran; replace = move Ayran's own to cache-backup first.
    ImportAyranCache { source: std::path::PathBuf, replace: bool },
    RestoreSaves(String),
    SaveEditorWrite(SaveWrite),
    DeleteArchive(String),
    RestoreArchive(String),
    LegacyMoveAll,
    NvProfile(u32),
    /// First confirmation of "Shader pipeline cache'i temizle": opens the final confirmation.
    ClearShaderCacheAskFinal,
    /// Second (final) confirmation: empties this project's shader / pipeline cache.
    ClearShaderCache,
}

#[derive(Clone, Debug)]
pub struct ConfirmRequest {
    pub action: ConfirmAction,
    pub title: String,
    pub body: String,
    /// Duration / size estimate, shown muted under the explanation.
    pub estimate: Option<String>,
    /// Destructive: red style, and never offers "Bir daha sorma".
    pub destructive: bool,
    /// "Bir daha sorma" key; ignored for destructive actions.
    pub skip_key: Option<&'static str>,
    pub confirm_label: String,
}

impl ConfirmRequest {
    pub fn new(action: ConfirmAction, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            action,
            title: title.into(),
            body: body.into(),
            estimate: None,
            destructive: false,
            skip_key: None,
            confirm_label: tr("Evet, devam et").to_string(),
        }
    }
    pub fn estimate(mut self, e: impl Into<String>) -> Self {
        self.estimate = Some(e.into());
        self
    }
    pub fn danger(mut self) -> Self {
        self.destructive = true;
        self.skip_key = None;
        self
    }
    pub fn skippable(mut self, key: &'static str) -> Self {
        if !self.destructive {
            self.skip_key = Some(key);
        }
        self
    }
    pub fn confirm_label(mut self, l: impl Into<String>) -> Self {
        self.confirm_label = l.into();
        self
    }

    /// May the modal show the "Bir daha sorma" checkbox?
    pub fn offers_dont_ask(&self) -> bool {
        !self.destructive && self.skip_key.is_some()
    }
}

/// Pure state: the open request and the list of skipped keys.
#[derive(Default, Debug)]
pub struct ConfirmState {
    pub pending: Option<ConfirmRequest>,
    pub dont_ask: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Confirm,
    Cancel,
}

impl ConfirmState {
    /// Returns true when the action may run right away (its "don't ask again" is saved).
    pub fn should_skip(&self, req: &ConfirmRequest, saved_skips: &[String]) -> bool {
        req.offers_dont_ask() && req.skip_key.is_some_and(|k| saved_skips.iter().any(|s| s == k))
    }

    pub fn open(&mut self, req: ConfirmRequest) {
        self.dont_ask = false;
        self.pending = Some(req);
    }

    /// Resolve the open request. Returns the action to run (if confirmed) and, when the user
    /// ticked "Bir daha sorma", the key to persist.
    pub fn resolve(&mut self, decision: Decision) -> (Option<ConfirmAction>, Option<&'static str>) {
        let Some(req) = self.pending.take() else { return (None, None) };
        let dont_ask = self.dont_ask;
        self.dont_ask = false;
        match decision {
            Decision::Cancel => (None, None),
            Decision::Confirm => {
                let key = if dont_ask && req.offers_dont_ask() { req.skip_key } else { None };
                (Some(req.action), key)
            }
        }
    }
}

pub fn is_skipped(skips: &[String], key: &str) -> bool {
    skips.iter().any(|s| s == key)
}

pub fn add_skip(skips: &mut Vec<String>, key: &str) -> bool {
    if is_skipped(skips, key) {
        return false;
    }
    skips.push(key.to_string());
    true
}

#[allow(dead_code)]
pub fn remove_skip(skips: &mut Vec<String>, key: &str) -> bool {
    let n = skips.len();
    skips.retain(|s| s != key);
    skips.len() != n
}

// ---------------------------------------------------------------------------------------------
// Request builders (texts)
// ---------------------------------------------------------------------------------------------

fn size_of(rel: &GhRelease) -> Option<String> {
    crate::larp_versions::pick_windows_asset(&rel.assets)
        .filter(|a| a.size > 0)
        .map(|a| crate::archive::format_bytes(a.size))
}

const KEEP: &str = "Ayarların, modların, kayıtların ve shader önbelleğin korunur.";

/// First of the two confirmations for clearing the shader / pipeline cache.
pub fn request_for_clear_shader_cache(project: &str, folders: &[String], files: usize, size: &str) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::ClearShaderCacheAskFinal,
        tf!("{0}: Shader pipeline cache'i temizle (1/2)", project),
        tf!(
            "{0} projesinin shader / pipeline önbelleği silinecek: {1} ({2} dosya, {3}). NVIDIA sürücü önbelleğine (DXCache), kayıtlara ve diğer dosyalara dokunulmaz. Bu onaydan sonra bir onay daha istenecek.",
            project,
            folders.join(", "),
            files,
            size
        ),
    )
    .danger()
    .confirm_label(tr("Devam et"))
}

/// Second, final confirmation for clearing the shader / pipeline cache.
pub fn request_for_clear_shader_cache_final(project: &str) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::ClearShaderCache,
        tf!("{0}: Son onay (2/2)", project),
        tf!(
            "Emin misin? {0} projesinin shader / pipeline önbelleği silinecek. İlk açılışta shader'lar yeniden derlenecek ve açılış bir kez yavaş olabilir. Bu işlem geri alınamaz.",
            project
        ),
    )
    .danger()
    .confirm_label(tr("Evet, temizle"))
}

pub fn request_for_preload() -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::Preload,
        tr("Pipeline preload başlatılsın mı?"),
        tr("Oyun LARP_PRELOAD=1 ile açılır, shader/pipeline önbelleğini önceden derler ve kapanır. Bu sırada ekran kartı yoğun çalışır."),
    )
    .estimate(tr("Süre: birkaç dakika sürebilir; ilk seferde daha uzun."))
    .skippable(SKIP_PRELOAD)
    .confirm_label(tr("Preload'u başlat"))
}

pub fn request_for_build(action: ConfirmAction) -> ConfirmRequest {
    ConfirmRequest::new(
        action,
        tr("Kaynaktan derleme başlatılsın mı?"),
        tr("Yeni commitler çekilir, kaynak kod derlenir ve sonuç kurulur (bir resmî sürüm aktifse kaynak derlemesi olarak saklanır). Derleme atölyesini kullanmak istemiyorsan hazır sürümleri Oyun sürümleri sayfasından kurabilirsin."),
    )
    .estimate(tr("Süre: ilk derleme uzun sürebilir (onlarca dakika); sonrakiler daha kısa. İşlemci ve disk yoğun kullanılır."))
    .skippable(SKIP_BUILD)
    .confirm_label(tr("Derlemeyi başlat"))
}

pub fn request_for_cancel_build() -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::CancelBuild,
        tr("Derleme iptal edilsin mi?"),
        tr("Süren derleme durdurulur. O ana kadarki derleme çıktısı kullanılmaz; sonraki derleme kaldığı yerden devam edebilir."),
    )
    .danger()
    .confirm_label(tr("Evet, iptal et"))
}

pub fn request_for_install_activate(rel: GhRelease, launch_after: bool, installed: bool) -> ConfirmRequest {
    let tag = rel.tag_name.clone();
    let mut body = if installed {
        tf!("{0} etkinleştirilir ve bin\\ içindeki oyun exe'si (aynı adla) ile shader-replace bununla değiştirilir.", tag)
    } else {
        tf!("{0} indirilir, SHA-256 ile doğrulanır ve etkinleştirilir. bin\\ içindeki oyun exe'si (aynı adla) ve shader-replace değişir.", tag)
    };
    if launch_after {
        body.push(' ');
        body.push_str(tr("Ardından oyun başlatılır."));
    }
    body.push(' ');
    body.push_str(tr(KEEP));
    let mut req = ConfirmRequest::new(ConfirmAction::InstallActivateRelease { rel: rel.clone(), launch_after }, tr("Hazır sürüme geçilsin mi?"), body)
        .skippable(SKIP_VERSION_SWITCH)
        .confirm_label(if launch_after { tr("Kur ve oyna") } else { tr("Kur ve etkinleştir") });
    if !installed {
        if let Some(s) = size_of(&rel) {
            req = req.estimate(tf!("İndirme: {0}", s));
        }
    }
    req
}

pub fn request_for_download(rel: GhRelease) -> ConfirmRequest {
    let tag = rel.tag_name.clone();
    let mut req = ConfirmRequest::new(
        ConfirmAction::DownloadRelease(rel.clone()),
        tf!("{0} indirilsin mi?", tag),
        tr("Sürüm indirilir ve doğrulanır; aktif oyun değişmez. Sonra Oyun sürümleri sayfasından etkinleştirebilirsin."),
    )
    .skippable(SKIP_RELEASE_DOWNLOAD)
    .confirm_label(tr("İndir"));
    if let Some(s) = size_of(&rel) {
        req = req.estimate(tf!("İndirme: {0}", s));
    }
    req
}

pub fn request_for_activate(target: Target, launch_after: bool) -> ConfirmRequest {
    let (title, mut body) = match &target {
        Target::Source => (
            tr("Kaynak derlemesine geçilsin mi?"),
            tr("bin\\ içindeki oyun exe'si (aynı adla) ve shader-replace saklanan kaynak derlemesiyle değiştirilir.").to_string(),
        ),
        Target::Release(t) => (
            tr("Sürüm değiştirilsin mi?"),
            tf!("{0} etkinleştirilir; bin\\ içindeki oyun exe'si (aynı adla) ve shader-replace bununla değiştirilir.", t),
        ),
    };
    if launch_after {
        body.push(' ');
        body.push_str(tr("Ardından oyun başlatılır."));
    }
    body.push(' ');
    body.push_str(tr(KEEP));
    body.push(' ');
    body.push_str(tr("Değişen exe önce arşive alınır."));
    ConfirmRequest::new(ConfirmAction::Activate { target, launch_after }, title, body)
        .skippable(SKIP_VERSION_SWITCH)
        .confirm_label(if launch_after { tr("Geç ve oyna") } else { tr("Etkinleştir") })
}

pub fn request_for_remove_release(tag: String) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::RemoveRelease(tag.clone()),
        tf!("{0} silinsin mi?", tag),
        tr("İndirilen sürüm versions\\ klasöründen silinir. Gerekirse yeniden indirilebilir. Aktif oyun değişmez."),
    )
    .danger()
    .confirm_label(tr("Evet, sil"))
}

pub fn request_for_launcher_update(rel: GhRelease, older: bool) -> ConfirmRequest {
    let tag = rel.tag_name.clone();
    let mut body = tf!("Launcher {0} sürümüne geçirilir ve yeniden başlatılır.", tag);
    if older {
        body.push(' ');
        body.push_str(tr("Eski sürüme dönülecek. Otomatik güncelleme kapatılacak, yoksa launcher açılışta yine son sürüme geçer."));
    }
    ConfirmRequest::new(ConfirmAction::LauncherUpdate { rel }, tr("Launcher güncellensin mi?"), body)
        .skippable(SKIP_LAUNCHER_UPDATE)
        .confirm_label(tr("Geç ve yeniden başlat"))
}

pub fn request_for_apply_profile(i: usize, name: &str) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::ApplyModProfile(i),
        tf!("{0} mod profiline geçilsin mi?", name),
        tr("Modlar mods\\ ile mods\\disabled\\ arasında taşınır; hiçbir şey silinmez, bin\\ değişmez."),
    )
    .skippable(SKIP_MOD_CHANGE)
    .confirm_label(tr("Profile geç"))
}

pub fn request_for_delete_profile(i: usize, name: &str) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::DeleteModProfile(i),
        tf!("{0} mod profili silinsin mi?", name),
        tr("Yalnızca profil kaydı silinir; mod dosyalarına dokunulmaz."),
    )
    .danger()
    .confirm_label(tr("Evet, sil"))
}

pub fn request_for_toggle_mod(name: String, enable: bool) -> ConfirmRequest {
    if enable {
        ConfirmRequest::new(
            ConfirmAction::ToggleMod { name: name.clone(), enable },
            tf!("{0} etkinleştirilsin mi?", name),
            tr("Mod mods\\disabled\\ klasöründen mods\\ içine taşınır ve oyun açılışında yüklenir."),
        )
        .skippable(SKIP_MOD_CHANGE)
        .confirm_label(tr("Etkinleştir"))
    } else {
        ConfirmRequest::new(
            ConfirmAction::ToggleMod { name: name.clone(), enable },
            tf!("{0} devre dışı bırakılsın mı?", name),
            tr("Mod mods\\disabled\\ klasörüne taşınır; silinmez, istediğinde yeniden açabilirsin."),
        )
        .skippable(SKIP_MOD_CHANGE)
        .confirm_label(tr("Devre dışı bırak"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManageOp {
    Disable,
    Enable,
    Remove,
}

pub fn request_for_manage(ready: Option<crate::mod_manage::ReadyMod>, file: Option<(String, bool)>, op: ManageOp) -> ConfirmRequest {
    let name = match (&ready, &file) {
        (Some(m), _) => m.label().to_string(),
        (None, Some((f, _))) => f.clone(),
        (None, None) => String::new(),
    };
    let (title, body, label) = match op {
        ManageOp::Disable => (
            tf!("{0} devre dışı bırakılsın mı?", name),
            tr("Modun yüklenebilir dosyaları mods\\\\disabled\\\\ klasörüne taşınır; oyun onları artık yüklemez. Hiçbir dosya silinmez, Etkinleştir ile geri gelir.").to_string(),
            tr("Devre dışı bırak"),
        ),
        ManageOp::Enable => (
            tf!("{0} etkinleştirilsin mi?", name),
            tr("Modun dosyaları eski yerine geri taşınır ve oyun açılışında yeniden yüklenir.").to_string(),
            tr("Etkinleştir"),
        ),
        ManageOp::Remove => (
            tf!("{0} kaldırılsın mı?", name),
            tr("Modun dosyaları mods\\\\patch-backup\\\\<tarih>-<mod>-removed\\\\ klasörüne taşınır. Hiçbir dosya silinmez; kayıtlar ve shader önbelleği etkilenmez.").to_string(),
            tr("Kaldır"),
        ),
    };
    ConfirmRequest::new(ConfirmAction::ManageMod { ready, file, op }, title, body)
        .skippable(SKIP_MOD_CHANGE)
        .confirm_label(label)
}

pub fn request_for_mod_tool(kind: ModKind, op: ModOp, size: Option<String>) -> ConfirmRequest {
    let k = kind.label();
    let (title, body, label) = match op {
        ModOp::Install => (
            tf!("{0} kurulsun mu?", k),
            tf!("{0} indirilir ve oyun klasörüne kurulur. Mevcut dosyalar gerekirse yedeklenir.", k),
            tr("Kur"),
        ),
        ModOp::Enable => (
            tf!("{0} etkinleştirilsin mi?", k),
            tf!("{0} yeniden etkinleştirilir ve oyun açılışında yüklenir.", k),
            tr("Etkinleştir"),
        ),
        ModOp::Disable => (
            tf!("{0} kaldırılsın mı (devre dışı)?", k),
            tf!("{0} devre dışı bırakılır; dosyalar silinmez, sonra yeniden açılabilir.", k),
            tr("Kaldır (devre dışı bırak)"),
        ),
    };
    let mut req = ConfirmRequest::new(ConfirmAction::ModTool { kind, op }, title, body)
        .skippable(if kind == ModKind::Kerosene { SKIP_KEROSENE } else { SKIP_MOD_CHANGE })
        .confirm_label(label);
    if let (ModOp::Install, Some(s)) = (op, size) {
        req = req.estimate(tf!("İndirme: {0}", s));
    }
    req
}

pub fn request_for_xemfg(op: XeOp, rel: Option<&crate::xemfg::Release>, installed: bool) -> ConfirmRequest {
    match op {
        XeOp::Uninstall => ConfirmRequest::new(
            ConfirmAction::XeMfg { op, approved: None },
            tr("XeMFG kaldırılsın mı?"),
            tr("Pakette eklenen dosyalar mods\\xemfg\\removed\\ içine taşınır (silinmez); değiştirilen dosyalar yedekten geri konur, OptiScaler.ini ayarları eski değerlerine döner. Siz değiştirdiğiniz dosyalara dokunulmaz. Türkçe yama, kayıtlar ve shader önbelleği etkilenmez."),
        )
        .skippable(SKIP_MOD_CHANGE)
        .confirm_label(tr("Kaldır")),
        XeOp::Install => {
            let tag = rel.map(|r| r.tag.clone()).unwrap_or_default();
            let size = rel.filter(|r| r.size > 0).map(|r| crate::archive::format_bytes(r.size));
            let reviewed = rel.is_some_and(|r| r.reviewed());
            let approved = rel.and_then(|r| r.sha256.clone());
            let action = ConfirmAction::XeMfg { op, approved };
            let mut req = if reviewed {
                ConfirmRequest::new(
                    action,
                    if installed { tf!("XeMFG güncellensin / onarılsın mı? ({0})", tag) } else { tf!("XeMFG kurulsun mu? ({0})", tag) },
                    tr("Paket eziogg/XeMFG-on-larp GitHub sürümünden indirilir ve SHA-256 ile doğrulanır. OptiScaler mods\\optiscaler.dll olarak, MFG Unlocker mods\\mfg\\ altına, ayar dosyaları bin\\ altına konur; OptiScaler.ini XeMFG profiline alınır. Değişen her dosya mods\\xemfg\\backup\\ içine yedeklenir; Kaldır hepsini geri alır. Türkçe yama, kayıtlar ve shader önbelleği değişmez."),
                )
                .skippable(SKIP_MOD_CHANGE)
                .confirm_label(if installed { tr("Güncelle / onar") } else { tr("Kur") })
            } else {
                ConfirmRequest::new(
                    action,
                    tf!("İncelenmemiş XeMFG sürümü kurulsun mu? ({0})", tag),
                    tr("Bu sürümün dosyaları launcher tarafından incelenmedi (launcher yalnızca incelediği sürümün özetini tanır). Kurarsanız, yazarın GitHub'ında yayımladığı bilinmeyen DLL'ler oyun klasörüne girer. Yedekler alınır ve Kaldır geri alır; yine de yalnızca yazara güveniyorsanız devam edin."),
                )
                .danger()
                .confirm_label(tr("Yine de kur"))
            };
            if let Some(s) = size {
                req = req.estimate(tf!("İndirme: {0}", s));
            }
            req
        }
    }
}

pub fn request_for_tr_yama(tag: &str, replace_existing: bool, edition_label: &str) -> ConfirmRequest {
    let body = if replace_existing {
        tf!(
            "{0} projesinin mods\\ klasöründe başka bir Türkçe yama var. Önce mevcut yama dosyaları mods\\patch-backup\\ içine kopyalanır (yedek), sonra yeni yama (winmm.dll + tr_yama\\) mods\\ içine yazılır. Hiçbir dosya silinmez.",
            edition_label
        )
    } else {
        tf!(
            "{0} sürümü indirilir, SHA-256 ile doğrulanır ve {1} projesinin mods\\ klasörüne kurulur (winmm.dll + tr_yama\\). Kayıtlara, shader önbelleğine ve bin\\ içindeki exe'ye dokunulmaz.",
            tag,
            edition_label
        )
    };
    ConfirmRequest::new(
        ConfirmAction::InstallTrYama { replace_existing },
        tf!("Türkçe yama {0} kurulsun mu?", tag),
        body,
    )
    .confirm_label(if replace_existing { tr("Yedekle ve kur") } else { tr("İndir ve kur") })
}

pub fn request_for_import_saves(files: usize, bytes: u64) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::ImportAyranSaves,
        tr("LarpCity kayıtları Larp-Ayran'a kopyalansın mı?"),
        tf!(
            "LarpCity'deki {0} kayıt dosyası ({1}) Larp-Ayran'ın boş kayıt klasörüne kopyalanır. LarpCity'deki asıllar yalnızca okunur; taşınmaz, değiştirilmez, silinmez. Larp-Ayran'da dosya varsa üzerine yazılmaz.",
            files,
            crate::saves::human_bytes(bytes)
        ),
    )
    .confirm_label(tr("Kopyala"))
}

pub fn request_for_import_cache(label: &str, files: usize, bytes: u64, replace: bool, source: std::path::PathBuf) -> ConfirmRequest {
    let size = crate::saves::human_bytes(bytes);
    if replace {
        ConfirmRequest::new(
            ConfirmAction::ImportAyranCache { source, replace },
            tf!("{0} önbelleği kullanılsın mı?", label),
            tf!(
                "{0} içindeki cache\\shaders ve cache\\pipelines ({1} dosya, {2}) Larp-Ayran'a kopyalanır. Larp-Ayran'ın şu anki shader / pipeline önbelleği silinmez: cache-backup\\<tarih> klasörüne taşınır. Önce kopya doğrulanır, sorun olursa hiçbir şey değişmez. Kaynak önbellek yalnızca okunur. Oyun kapalı olmalı.",
                label,
                files,
                size
            ),
        )
        .confirm_label(tr("Yedekle ve kullan"))
    } else {
        ConfirmRequest::new(
            ConfirmAction::ImportAyranCache { source, replace },
            tf!("{0} önbelleği Larp-Ayran'a kopyalansın mı?", label),
            tf!(
                "{0} içindeki cache\\shaders ve cache\\pipelines ({1} dosya, {2}) Larp-Ayran'ın boş önbelleğine kopyalanır. Bağlantı (junction) kurulmaz: iki proje aynı önbelleğe yazmaz. Kaynak önbellek değişmez.",
                label,
                files,
                size
            ),
        )
        .confirm_label(tr("Kopyala"))
    }
}

pub fn request_for_restore_saves(name: String) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::RestoreSaves(name.clone()),
        tr("Kayıtları geri yükle?"),
        tf!("{0} yedeğindeki kayıt dosyaları data\\ içindeki kayıtların üzerine yazılacak. Önce şu anki kayıtların yedeği alınır; şu anda olup yedekte olmayan dosyalar silinmez.", name),
    )
    .danger()
    .confirm_label(tr("Evet, geri yükle"))
}

pub fn request_for_save_editor(kind: SaveWrite) -> ConfirmRequest {
    let body = match kind {
        SaveWrite::CopyToGame => tr("Çalışma kopyasındaki kayıt, oyunun kayıt klasörüne yeni bir sürüm olarak yazılır. Önceki hali yedeklenir."),
        SaveWrite::ApplyDraft => tr("Taslak değişiklikleri uygulanır ve oyunun kayıt klasörüne yeni bir sürüm olarak yazılır. Önceki hali yedeklenir."),
    };
    ConfirmRequest::new(ConfirmAction::SaveEditorWrite(kind), tr("Oyunun kaydına yazılsın mı?"), body)
        .danger()
        .confirm_label(tr("Evet, kayda yaz"))
}

pub fn request_for_delete_archive(id: String) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::DeleteArchive(id),
        tr("Arşiv sürümü silinsin mi?"),
        tr("Bu derleme larp-archive klasöründen silinir ve geri alınamaz."),
    )
    .danger()
    .confirm_label(tr("Evet, sil"))
}

pub fn request_for_restore_archive(id: String) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::RestoreArchive(id),
        tr("Arşivdeki derleme aktif edilsin mi?"),
        tr("bin\\ içindeki oyun exe'si bu arşiv derlemesiyle (aynı adla) değiştirilir. Şu anki exe önce arşive alınır."),
    )
    .skippable(SKIP_VERSION_SWITCH)
    .confirm_label(tr("Etkinleştir"))
}

pub fn request_for_ayran_install(rel: GhRelease, reinstall: bool, size: Option<u64>) -> ConfirmRequest {
    let tag = rel.tag_name.clone();
    let mut req = ConfirmRequest::new(
        ConfirmAction::InstallAyran(rel),
        tf!("Larp-Ayran {0} kurulsun mu?", tag),
        tr("Paket indirilir, doğrulanır ve Larp-Ayran klasörüne kurulur. Mevcut exe önce arşive alınır. Kayıtlar, ayarlar, shader önbelleği, mods ve winmm.dll'e dokunulmaz. LarpCity klasörü değişmez."),
    )
    .skippable(SKIP_AYRAN_INSTALL)
    .confirm_label(if reinstall { tr("Yeniden kur") } else { tr("İndir ve kur") });
    if let Some(s) = size.filter(|s| *s > 0) {
        req = req.estimate(tf!("Paket boyutu: {0}", crate::archive::format_bytes(s)));
    }
    req
}

pub fn request_for_legacy_move(count: usize) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::LegacyMoveAll,
        tr("Eski yedekler taşınsın mı?"),
        tf!("{0} eski yedek bin\\ klasöründen larp-archive klasörüne taşınır; bin\\ temizlenir. Dosyalar silinmez.", count),
    )
    .confirm_label(tr("Taşı"))
}

pub fn request_for_nv_profile(mb: u32) -> ConfirmRequest {
    ConfirmRequest::new(
        ConfirmAction::NvProfile(mb),
        tf!("NVIDIA shader heap profili {0} MB yapılsın mı?", mb),
        tr("Windows yönetici izni ister. NVIDIA sürücüsünün shader heap ayarı sistem genelinde değiştirilir."),
    )
    .confirm_label(tr("Uygula"))
}

// ---------------------------------------------------------------------------------------------
// Entry point + execution
// ---------------------------------------------------------------------------------------------

/// Ask before `req.action`; runs it right away when its "don't ask again" was saved.
pub fn ask(app: &mut LarpLauncherApp, ctx: &egui::Context, req: ConfirmRequest) {
    let skips = app.config.extras.confirm_skip.clone();
    if app.confirm.should_skip(&req, &skips) {
        execute(app, ctx, req.action);
    } else {
        app.confirm.open(req);
    }
}

pub fn execute(app: &mut LarpLauncherApp, ctx: &egui::Context, action: ConfirmAction) {
    use crate::app::NavTab;
    match action {
        ConfirmAction::Preload => app.launch_game(true),
        ConfirmAction::Build { open_build_tab } => {
            app.start_build();
            if open_build_tab {
                app.active_tab = NavTab::Build;
            }
        }
        ConfirmAction::BannerBuild => {
            app.active_tab = NavTab::Build;
            app.start_build();
        }
        ConfirmAction::CancelBuild => app.cancel_build(),
        ConfirmAction::InstallActivateRelease { rel, launch_after } => {
            let tag = rel.tag_name.clone();
            crate::ui::larp_versions_view::start_install_and_activate(app, rel);
            if launch_after && app.larp_versions.job.is_some() {
                app.onboarding.pending_launch = Some(tag);
            }
        }
        ConfirmAction::DownloadRelease(rel) => crate::ui::larp_versions_view::start_download(app, rel),
        ConfirmAction::InstallAyran(rel) => {
            crate::ui::ayran_view::start_install(app, rel);
            app.active_tab = NavTab::Build;
        }
        ConfirmAction::Activate { target, launch_after } => {
            let tag = match &target {
                Target::Release(t) => Some(t.clone()),
                Target::Source => None,
            };
            crate::ui::larp_versions_view::start_activate(app, target);
            if launch_after {
                if let Some(t) = tag {
                    if app.larp_versions.job.is_some() {
                        app.onboarding.pending_launch = Some(t);
                    }
                }
            }
        }
        ConfirmAction::RemoveRelease(tag) => {
            app.larp_versions.confirm_remove = None;
            crate::ui::larp_versions_view::start_remove(app, tag);
        }
        ConfirmAction::LauncherUpdate { rel } => {
            app.versions.confirm = None;
            app.update.start_install(rel);
            app.active_tab = NavTab::Versions;
        }
        ConfirmAction::ApplyModProfile(i) => crate::ui::extras_ui::apply_mod_profile(app, i),
        ConfirmAction::DeleteModProfile(i) => {
            if i < app.config.extras.mod_profiles.len() {
                app.config.extras.mod_profiles.remove(i);
                app.save_config();
            }
        }
        ConfirmAction::ToggleMod { name, enable } => crate::ui::mods_view::toggle_mod(app, &name, enable),
        ConfirmAction::ModTool { kind, op } => crate::ui::mods_view::run_mod_tool(app, kind, op),
        ConfirmAction::XeMfg { op, approved } => crate::ui::mods_view::run_xemfg(app, op, approved),
        ConfirmAction::InstallTrYama { replace_existing } => crate::ui::tr_yama_card::start_install(app, replace_existing),
        ConfirmAction::ManageMod { ready, file, op } => crate::ui::mods_view::run_manage(app, ready, file, op),
        ConfirmAction::ImportAyranSaves => crate::project_import::start_import(app, crate::project_import::What::Saves, None, false),
        ConfirmAction::ImportAyranCache { source, replace } => {
            crate::project_import::start_import(app, crate::project_import::What::Cache, Some(source), replace)
        }
        ConfirmAction::RestoreSaves(name) => crate::ui::extras_ui::start_restore_saves(app, name),
        ConfirmAction::SaveEditorWrite(kind) => app.save_editor.approve_write(kind),
        ConfirmAction::DeleteArchive(id) => app.delete_archive_entry(&id),
        ConfirmAction::RestoreArchive(id) => app.restore_archive_entry(&id),
        ConfirmAction::LegacyMoveAll => app.import_all_legacy_backups(true),
        ConfirmAction::NvProfile(mb) => app.run_nv_profile_admin(mb),
        ConfirmAction::ClearShaderCacheAskFinal => {
            crate::ui::extras_ui::ask_clear_shader_cache_final(app, ctx)
        }
        ConfirmAction::ClearShaderCache => crate::ui::extras_ui::clear_shader_cache_now(app),
    }
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req_preload() -> ConfirmRequest {
        request_for_preload()
    }

    #[test]
    fn confirm_runs_and_cancel_drops() {
        let mut st = ConfirmState::default();
        st.open(req_preload());
        assert!(st.pending.is_some());
        let (a, k) = st.resolve(Decision::Cancel);
        assert!(a.is_none() && k.is_none());
        assert!(st.pending.is_none());

        st.open(req_preload());
        let (a, k) = st.resolve(Decision::Confirm);
        assert!(matches!(a, Some(ConfirmAction::Preload)));
        assert!(k.is_none(), "checkbox not ticked");
    }

    #[test]
    fn dont_ask_is_returned_only_when_ticked_and_confirmed() {
        let mut st = ConfirmState::default();
        st.open(req_preload());
        st.dont_ask = true;
        let (_, k) = st.resolve(Decision::Confirm);
        assert_eq!(k, Some(SKIP_PRELOAD));

        st.open(req_preload());
        st.dont_ask = true;
        let (a, k) = st.resolve(Decision::Cancel);
        assert!(a.is_none() && k.is_none());
        assert!(!st.dont_ask, "checkbox resets for the next request");
    }

    #[test]
    fn destructive_never_offers_or_saves_dont_ask() {
        let r = request_for_remove_release("v1.2.4".into()).skippable(SKIP_VERSION_SWITCH);
        assert!(r.destructive);
        assert!(!r.offers_dont_ask());
        let mut st = ConfirmState::default();
        assert!(!st.should_skip(&r, &[SKIP_VERSION_SWITCH.to_string()]));
        st.open(r);
        st.dont_ask = true;
        let (a, k) = st.resolve(Decision::Confirm);
        assert!(matches!(a, Some(ConfirmAction::RemoveRelease(_))));
        assert!(k.is_none());
        for r in [
            request_for_restore_saves("b".into()),
            request_for_save_editor(SaveWrite::CopyToGame),
            request_for_delete_archive("x".into()),
            request_for_cancel_build(),
            request_for_delete_profile(0, "p"),
        ] {
            assert!(r.destructive && !r.offers_dont_ask());
        }
    }

    #[test]
    fn saved_skip_runs_without_asking() {
        let st = ConfirmState::default();
        let r = req_preload();
        assert!(!st.should_skip(&r, &[]));
        assert!(st.should_skip(&r, &[SKIP_PRELOAD.to_string()]));
        assert!(!st.should_skip(&r, &[SKIP_BUILD.to_string()]));
    }

    #[test]
    fn skip_list_helpers() {
        let mut v = Vec::new();
        assert!(add_skip(&mut v, SKIP_BUILD));
        assert!(!add_skip(&mut v, SKIP_BUILD));
        assert!(is_skipped(&v, SKIP_BUILD));
        assert!(remove_skip(&mut v, SKIP_BUILD));
        assert!(!remove_skip(&mut v, SKIP_BUILD));
    }

    #[test]
    fn dont_ask_persists_in_config_json() {
        let mut cfg = crate::config::LauncherConfig::default();
        assert!(cfg.extras.confirm_skip.is_empty());
        add_skip(&mut cfg.extras.confirm_skip, SKIP_PRELOAD);
        add_skip(&mut cfg.extras.confirm_skip, SKIP_BUILD);
        // what config.save() does: copy the live project into its stored workspace
        cfg.commit_active();
        let json = serde_json::to_string(&cfg).unwrap();
        let (back, _) = crate::config::parse_config_str(&json).unwrap();
        assert_eq!(back.extras.confirm_skip, vec![SKIP_PRELOAD.to_string(), SKIP_BUILD.to_string()]);

        // older configs without the field still load
        let (old, _) = crate::config::parse_config_str("{\"extras\": {\"tour_seen\": true}}").unwrap();
        assert!(old.extras.confirm_skip.is_empty());
        assert!(old.extras.tour_seen);
    }
}
