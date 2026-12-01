//! UI language: 0 = French, 1 = English. Strings are written inline as tr("français", "english").
use std::sync::atomic::{AtomicU8, Ordering};

pub static LANG: AtomicU8 = AtomicU8::new(0);

pub fn tr(fr: &'static str, en: &'static str) -> &'static str {
    if LANG.load(Ordering::Relaxed) == 1 { en } else { fr }
}
