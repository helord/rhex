//! UI language: English and Korean.
//!
//! `t!("한국어", "English")` picks a `&'static str`, `tf!("한국어 {x}", "English {x}", args..)`
//! formats a `String`. Both templates are checked by `format!` at compile time.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ko,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Ko];

    /// Name shown in the language menu (always in its own language).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ko => "한국어",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
        }
    }

    pub fn from_key(s: &str) -> Option<Lang> {
        match s {
            "en" => Some(Lang::En),
            "ko" => Some(Lang::Ko),
            _ => None,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set(l: Lang) {
    LANG.store(l as u8, Ordering::Relaxed);
}

pub fn get() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::Ko as u8 { Lang::Ko } else { Lang::En }
}

#[inline]
pub fn is_ko() -> bool {
    LANG.load(Ordering::Relaxed) == Lang::Ko as u8
}

/// Language of the Windows user interface (Korean if Windows is Korean, otherwise English).
pub fn system_default() -> Lang {
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x12 { Lang::Ko } else { Lang::En }
}

/// Pick a translated `&'static str`.
macro_rules! t {
    ($ko:literal, $en:literal) => {
        if $crate::i18n::is_ko() { $ko } else { $en }
    };
}

/// Format a translated `String`.
macro_rules! tf {
    ($ko:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_ko() { format!($ko $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}
