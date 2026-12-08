// game-module-visibility: pub
// game-module-cfg: target_os = "ios"
//! CryoxideMC (iPhone): Horizon waits for the launcher's Start before it opens its window
//! or loads anything, and tells the app when the title screen appears or goes. A CryoxideMC change to Horizon, under Horizon's
//! licence (GNU LGPL v3 or later).
use super::*;
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

static STARTED: AtomicBool = AtomicBool::new(false);
static START_GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// The launcher's Start: Horizon opens its window and loads the game.
pub fn start() {
    STARTED.store(true, Ordering::Release);
    let (lock, ready) = &START_GATE;
    if let Ok(mut started) = lock.lock() {
        *started = true;
    }
    ready.notify_all();
}

/// Whether Start was tapped.
pub fn started() -> bool {
    STARTED.load(Ordering::Acquire)
}

/// Blocks the calling (worker) thread until Start: the resource loader waits here.
pub fn wait_for_start() {
    let (lock, ready) = &START_GATE;
    let Ok(mut started) = lock.lock() else { return };
    while !*started {
        match ready.wait(started) {
            Ok(guard) => started = guard,
            Err(_) => return,
        }
    }
}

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
