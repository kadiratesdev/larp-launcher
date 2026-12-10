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
