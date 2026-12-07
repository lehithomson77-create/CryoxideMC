// game-module-visibility: pub
// game-module-cfg: target_os = "ios"
//! CryoxideMC (iPhone): what the app's launcher asks the game to do, run on the game's
//! thread from `about_to_wait`, and whether the title screen is showing, so the launcher
//! can show itself over it. A CryoxideMC change to Horizon, under Horizon's licence
//! (GNU LGPL v3 or later).
use super::*;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// One thing the launcher asks for.
pub enum LauncherRequest {
    /// Play a world in `saves/`, by its folder name.
    OpenWorld { folder: String },
    /// Make a new world in `saves/<folder>` (or open it, if it's already there).
    CreateWorld {
        folder: String,
        name: String,
        seed: Option<i64>,
        creative: bool,
    },
    /// Join a server as `name`.
    Connect { address: String, name: String },
}

static REQUESTS: Mutex<VecDeque<LauncherRequest>> = Mutex::new(VecDeque::new());
static AT_TITLE: AtomicBool = AtomicBool::new(false);
static TITLE_LISTENER: Mutex<Option<fn(bool)>> = Mutex::new(None);

/// Queues a request for the game's thread.
pub fn push(request: LauncherRequest) {
    if let Ok(mut queue) = REQUESTS.lock() {
        queue.push_back(request);
    }
}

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
    /// Runs the launcher's requests, then tells it whether the title screen is showing.
    pub(super) fn cryoxide_poll(&mut self) {
        loop {
            let next = REQUESTS.lock().ok().and_then(|mut queue| queue.pop_front());
            let Some(request) = next else { break };
            let result = match request {
                LauncherRequest::OpenWorld { folder } => self.open_existing_world(&folder),
                LauncherRequest::CreateWorld {
                    folder,
                    name,
                    seed,
                    creative,
                } => self.open_world(&folder, Some(name.as_str()), seed, creative, None),
                LauncherRequest::Connect { address, name } => {
                    self.connect_quick_play(&address, &name)
                }
            };
            if let Err(error) = result {
                log::warn!("CryoxideMC: the launcher's request failed: {error}");
            }
        }
        let now = self.title.is_some();
        if AT_TITLE.swap(now, Ordering::Relaxed) != now {
            let listener = TITLE_LISTENER.lock().ok().and_then(|slot| *slot);
            if let Some(listener) = listener {
                listener(now);
            }
        }
    }
}
