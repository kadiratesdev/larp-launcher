//! Runtime translations.
//!
//! The Turkish source text of every user-visible string is its own key (gettext style), so
//! Turkish is the identity table. Other languages live in `assets/i18n/<code>.json`
//! (`{"<Turkish source>": "<translation>"}`) and are embedded with `include_str!`.
//! Lookup order: selected language -> English -> the key itself.
//! Placeholders are numbered (`{0}`, `{1}`) so translations may reorder them.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Tr,
    Zh,
    Es,
    Ru,
    Fr,
    Pl,
    Pt,
    De,
}

impl Lang {
    pub const ALL: [Lang; 9] = [
        Lang::En,
        Lang::Tr,
        Lang::Zh,
        Lang::Es,
        Lang::Ru,
        Lang::Fr,
        Lang::Pl,
        Lang::Pt,
        Lang::De,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Tr => "tr",
            Lang::Zh => "zh",
            Lang::Es => "es",
            Lang::Ru => "ru",
            Lang::Fr => "fr",
            Lang::Pl => "pl",
            Lang::Pt => "pt",
            Lang::De => "de",
        }
    }

    /// Short code shown in the title bar selector.
    pub fn short(self) -> &'static str {
        match self {
            Lang::Zh => "中文",
            other => match other {
                Lang::En => "EN",
                Lang::Tr => "TR",
                Lang::Es => "ES",
                Lang::Ru => "RU",
                Lang::Fr => "FR",
                Lang::Pl => "PL",
                Lang::Pt => "PT",
                Lang::De => "DE",
                Lang::Zh => "中文",
            },
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Tr => "Türkçe",
            Lang::Zh => "中文",
            Lang::Es => "Español",
            Lang::Ru => "Русский",
            Lang::Fr => "Français",
            Lang::Pl => "Polski",
            Lang::Pt => "Português",
            Lang::De => "Deutsch",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        let c = code.trim().to_ascii_lowercase();
        let c = c.split(['-', '_', '.']).next().unwrap_or("");
        Lang::ALL.into_iter().find(|l| l.code() == c)
    }

    fn index(self) -> usize {
        Lang::ALL.iter().position(|l| *l == self).unwrap_or(0)
    }

    fn json(self) -> Option<&'static str> {
        Some(match self {
            Lang::En => include_str!("../assets/i18n/en.json"),
            Lang::Tr => return None,
            Lang::Zh => include_str!("../assets/i18n/zh.json"),
            Lang::Es => include_str!("../assets/i18n/es.json"),
            Lang::Ru => include_str!("../assets/i18n/ru.json"),
            Lang::Fr => include_str!("../assets/i18n/fr.json"),
            Lang::Pl => include_str!("../assets/i18n/pl.json"),
            Lang::Pt => include_str!("../assets/i18n/pt.json"),
            Lang::De => include_str!("../assets/i18n/de.json"),
        })
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);
type Table = HashMap<&'static str, &'static str>;
static TABLES: [OnceLock<Table>; 9] = [
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
];

fn table(l: Lang) -> &'static Table {
    TABLES[l.index()].get_or_init(|| {
        let mut t: Table = HashMap::new();
        if let Some(text) = l.json() {
            if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(text) {
                for (k, v) in map {
                    if !v.is_empty() {
                        t.insert(Box::leak(k.into_boxed_str()), Box::leak(v.into_boxed_str()));
                    }
                }
            }
        }
        t
    })
}

pub fn set_lang(l: Lang) {
    CURRENT.store(l.index() as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize % 9]
}

/// Translate a Turkish source string.
pub fn tr(key: &'static str) -> &'static str {
    let l = lang();
    if l == Lang::Tr {
        return key;
    }
    if let Some(v) = table(l).get(key) {
        return v;
    }
    if l != Lang::En {
        if let Some(v) = table(Lang::En).get(key) {
            return v;
        }
    }
    key
}

/// Translate and substitute `{0}`, `{1}`... placeholders.
pub fn tr_args(key: &'static str, args: &[String]) -> String {
    let mut s = tr(key).to_string();
    for (i, a) in args.iter().enumerate().rev() {
        s = s.replace(&format!("{{{i}}}"), a);
    }
    s
}

#[macro_export]
macro_rules! tf {
    ($key:expr $(, $arg:expr)* $(,)?) => {
        $crate::i18n::tr_args($key, &[$(($arg).to_string()),*])
    };
}

/// Pick the initial language: LARP_LANG override, else the Windows UI language, else English.
pub fn detect_system() -> Lang {
    if let Ok(v) = std::env::var("LARP_LANG") {
        if let Some(l) = Lang::from_code(&v) {
            return l;
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        let lid = unsafe { GetUserDefaultUILanguage() };
        return match lid & 0x3ff {
            0x04 => Lang::Zh,
            0x0a => Lang::Es,
            0x19 => Lang::Ru,
            0x0c => Lang::Fr,
            0x15 => Lang::Pl,
            0x16 => Lang::Pt,
            0x07 => Lang::De,
            0x1f => Lang::Tr,
            _ => Lang::En,
        };
    }
    #[cfg(not(windows))]
    {
        std::env::var("LANG")
            .ok()
            .and_then(|v| Lang::from_code(&v))
            .unwrap_or(Lang::En)
    }
}
