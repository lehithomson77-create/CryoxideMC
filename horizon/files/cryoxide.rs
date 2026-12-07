// game-module-visibility: pub
// game-module-cfg: target_os = "ios"
//! CryoxideMC (iPhone): tells the app when the title screen appears or goes, so it can
//! show its ad there and nowhere else. A CryoxideMC change to Horizon, under Horizon's
//! licence (GNU LGPL v3 or later).
use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static AT_TITLE: AtomicBool = AtomicBool::new(false);
static TITLE_LISTENER: Mutex<Option<fn(bool)>> = Mutex::new(None);

/// `listener(true)` when the title screen appears, `listener(false)` when it goes.
pub fn on_title(listener: fn(bool)) {
    if let Ok(mut slot) = TITLE_LISTENER.lock() {
        *slot = Some(listener);
    }
}

/// Whether the title screen is showing (no world open).
pub fn at_title() -> bool {
    AT_TITLE.load(Ordering::Relaxed)
}

impl Game<'_> {
    /// Called each idle step: reports the title screen appearing or going.
    pub(super) fn cryoxide_poll(&mut self) {
        let now = self.title.is_some();
        if AT_TITLE.swap(now, Ordering::Relaxed) != now {
            let listener = TITLE_LISTENER.lock().ok().and_then(|slot| *slot);
            if let Some(listener) = listener {
                listener(now);
            }
        }
    }
}
