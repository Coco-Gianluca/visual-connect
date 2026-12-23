//! Sprache der Meldungen. Die Oberfläche teilt sie beim Start und bei jeder Änderung mit.
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set(english: bool) {
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn en() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// `tr!("deutsch {x}", "english {x}")`: beide Fassungen stehen immer nebeneinander.
#[macro_export]
macro_rules! tr {
    ($de:literal, $en:literal) => {
        if $crate::lang::en() { format!($en) } else { format!($de) }
    };
}
