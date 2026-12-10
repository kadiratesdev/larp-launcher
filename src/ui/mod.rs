use crate::i18n::tr;
use crate::tf;

pub mod ayran_view;
pub mod build_view;
pub mod picker;
pub mod quick_help;
pub mod save_editor_view;
pub mod dashboard;
pub mod extras_ui;
pub mod deps_ui;
pub mod conflicts_ui;
pub mod confirm_ui;
pub mod larp_versions_view;
pub mod mod_action_row;
pub mod mods_view;
pub mod onboarding;
pub mod patch_card;
pub mod settings_view;
pub mod sidebar;
pub mod tools_view;
pub mod titlebar;
pub mod tour;
pub mod tr_yama_card;
pub mod versions_view;

/// Shorten a long path to its tail so it never runs past the card edge; the full path stays in the tooltip.
pub fn short_path(p: &str, max_chars: usize) -> String {
    let n = p.chars().count();
    if n <= max_chars {
        return p.to_string();
    }
    let tail: String = p.chars().skip(n - (max_chars - 1)).collect();
    format!("…{tail}")
}

/// What a "Görüntüle" button asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewTarget {
    /// Open this folder in Explorer.
    Folder(std::path::PathBuf),
    /// Open the folder of this file in Explorer with the file selected (/select,).
    Select(std::path::PathBuf),
    /// The field is empty and has no default folder.
    Unset,
}

/// Small "Görüntüle" button. Returns true when it was clicked.
pub fn view_button(ui: &mut egui::Ui) -> bool {
    ui.button(tr("Görüntüle")).on_hover_text(tr("Klasörü Gezgin'de aç")).clicked()
}

/// Start Explorer on the path. select = show the file selected in its folder.
fn spawn_explorer(path: &std::path::Path, select: bool) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new("explorer.exe");
    if select {
        // One argument, "/select,<path>"; std quotes it when the path has spaces.
        let mut a = std::ffi::OsString::from("/select,");
        a.push(path.as_os_str());
        cmd.arg(a);
    } else {
        cmd.arg(path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.spawn().map(|_| ())
}

/// Open the target in Explorer. Never creates anything. Returns a toast (text, is_error):
/// an error when the folder or file is missing or Explorer cannot be started.
pub fn open_view_target(target: &ViewTarget) -> (String, bool) {
    match target {
        ViewTarget::Unset => (tr("Bu alan boş ve varsayılan bir klasörü yok.").to_string(), true),
        ViewTarget::Folder(p) => {
            if !p.is_dir() {
                return (tf!("Klasör bulunamadı: {0}", p.display()), true);
            }
            match spawn_explorer(p, false) {
                Ok(()) => (tf!("Klasör Gezgin'de açıldı: {0}", p.display()), false),
                Err(e) => (tf!("Gezgin açılamadı: {0}", e), true),
            }
        }
        ViewTarget::Select(f) => {
            if f.is_file() {
                return match spawn_explorer(f, true) {
                    Ok(()) => (tf!("Gezgin'de gösterildi: {0}", f.display()), false),
                    Err(e) => (tf!("Gezgin açılamadı: {0}", e), true),
                };
            }
            // No such log file yet: open its folder if that exists, and say so.
            if let Some(dir) = f.parent().filter(|d| d.is_dir()) {
                return match spawn_explorer(dir, false) {
                    Ok(()) => (tf!("Dosya bulunamadı: {0}. Klasör açıldı: {1}", f.display(), dir.display()), true),
                    Err(e) => (tf!("Gezgin açılamadı: {0}", e), true),
                };
            }
            (tf!("Klasör bulunamadı: {0}", f.parent().unwrap_or(f).display()), true)
        }
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    #[test]
    fn missing_folder_is_reported_and_not_created() {
        let d = std::env::temp_dir().join(format!("larp-view-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let missing = d.join("nope");
        let (msg, err) = open_view_target(&ViewTarget::Folder(missing.clone()));
        assert!(err);
        assert!(msg.starts_with("Klasör bulunamadı"), "{msg}");
        assert!(!missing.exists());
        let (msg, err) = open_view_target(&ViewTarget::Unset);
        assert!(err && msg.contains("boş"));
        let (msg, err) = open_view_target(&ViewTarget::Select(missing.join("play.log")));
        assert!(err && msg.starts_with("Klasör bulunamadı"), "{msg}");
    }
}
