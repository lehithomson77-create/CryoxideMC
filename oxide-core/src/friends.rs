//! The OxideMC friends service (see friends-service/ in the repo): friends
//! by Minecraft name, who's online and where, joining them, and invites.
//! Off until the app gives it the service's address.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{emit, Event};

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct OxideFriend {
    pub uuid: String,
    pub name: String,
    #[serde(default)]
    pub online: bool,
    /// "offline", "menu", "singleplayer" or "server".
    #[serde(default)]
    pub status: String,
    /// The server they're on, if they share it.
    #[serde(default)]
    pub server: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FriendRequest {
    pub uuid: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Invite {
    pub id: String,
    pub from: String,
    pub name: String,
    pub server: String,
}

#[derive(Deserialize, Debug, Default)]
struct Reply {
    #[serde(default)]
    friends: Option<Vec<OxideFriend>>,
    #[serde(default)]
    requests: Option<Vec<FriendRequest>>,
    #[serde(default)]
    invites: Option<Vec<Invite>>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

static URL: Mutex<String> = Mutex::new(String::new());
/// The service's own session token.
static SESSION: Mutex<Option<String>> = Mutex::new(None);
/// (status, server address)
static PRESENCE: Mutex<(&'static str, Option<String>)> = Mutex::new(("menu", None));
static SHARE: AtomicBool = AtomicBool::new(true);
static STARTED: AtomicBool = AtomicBool::new(false);
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).user_agent("OxideMC").build()
}

fn url() -> String {
    URL.lock().map(|u| u.clone()).unwrap_or_default()
}

/// Turns the service on (the app's Config) and starts the heartbeat.
pub fn configure(address: String) {
    let address = address.trim().trim_end_matches('/').to_string();
    if !address.starts_with("https://") {
        return;
    }
    if let Ok(mut u) = URL.lock() {
        *u = address;
    }
    if !STARTED.swap(true, Ordering::SeqCst) {
        std::thread::spawn(heartbeat);
    }
    wake();
}

pub fn set_share(share: bool) {
    SHARE.store(share, Ordering::SeqCst);
    wake();
}

/// Where the player is now: "menu", "singleplayer" or "server" (with its
/// address).
pub fn set_presence(status: &'static str, server: Option<String>) {
    if let Ok(mut p) = PRESENCE.lock() {
        *p = (status, server);
    }
    wake();
}

/// Sign-in changed: start again with a new session.
pub fn signed_in_changed() {
    if let Ok(mut s) = SESSION.lock() {
        *s = None;
    }
    wake();
}

pub fn wake() {
    if let Ok(mut w) = WAKE.0.lock() {
        *w = true;
        WAKE.1.notify_all();
    }
}

/// Once a minute (or when something changes): "I'm here", and the latest
/// friends, requests and invites back.
fn heartbeat() {
    loop {
        {
            let Ok(w) = WAKE.0.lock() else { return };
            let (mut w, _) = WAKE.1.wait_timeout_while(w, Duration::from_secs(60), |woken| !*woken).unwrap_or_else(|e| e.into_inner());
            *w = false;
        }
        if url().is_empty() || token().is_none() {
            continue;
        }
        let (status, server) = PRESENCE.lock().map(|p| p.clone()).unwrap_or(("menu", None));
        let body = json!({ "status": status, "server": server, "share": SHARE.load(Ordering::SeqCst) });
        report(call("/presence", body));
    }
}

fn token() -> Option<String> {
    crate::ACCOUNT.lock().ok().and_then(|a| a.as_ref().map(|a| a.access_token.clone())).filter(|t| !t.is_empty())
}

fn session() -> Result<String, String> {
    if let Some(s) = SESSION.lock().ok().and_then(|s| s.clone()) {
        return Ok(s);
    }
    let mc = token().ok_or("Sign in with Microsoft to use OxideMC friends.")?;
    let reply: Value = match agent().post(&format!("{}/login", url())).set("Authorization", &format!("Bearer {mc}")).send_json(json!({})) {
        Ok(r) => r.into_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(_, r)) => {
            let v: Value = r.into_json().unwrap_or(Value::Null);
            return Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("The friends service said no.").to_string());
        }
        Err(e) => return Err(format!("Couldn't reach the friends service ({e}).")),
    };
    let s = reply.get("session").and_then(|s| s.as_str()).ok_or("The friends service didn't sign you in.")?.to_string();
    if let Ok(mut slot) = SESSION.lock() {
        *slot = Some(s.clone());
    }
    Ok(s)
}

fn call(path: &str, body: Value) -> Result<Reply, String> {
    for attempt in 0..2 {
        let s = session()?;
        match agent().post(&format!("{}{path}", url())).set("Authorization", &format!("Bearer {s}")).send_json(body.clone()) {
            Ok(r) => return r.into_json::<Reply>().map_err(|e| e.to_string()),
            Err(ureq::Error::Status(401, _)) if attempt == 0 => {
                // The session ran out: sign in again.
                if let Ok(mut slot) = SESSION.lock() {
                    *slot = None;
                }
            }
            Err(ureq::Error::Status(_, r)) => {
                let reply: Reply = r.into_json().unwrap_or_default();
                return Err(reply.error.unwrap_or_else(|| "The friends service said no.".into()));
            }
            Err(e) => return Err(format!("Couldn't reach the friends service ({e}).")),
        }
    }
    Err("The friends service didn't sign you in.".into())
}

fn report(result: Result<Reply, String>) {
    match result {
        Ok(r) => emit(Event::OxideFriends {
            friends: r.friends,
            requests: r.requests,
            invites: r.invites,
            message: r.message,
            error: r.error,
        }),
        Err(e) => emit(Event::OxideFriends { friends: None, requests: None, invites: None, message: None, error: Some(e) }),
    }
}

/// Something done on the friends list (in the background).
pub fn act(path: &'static str, body: Value) {
    if url().is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let r = call(path, body);
        let ok = r.is_ok();
        report(r);
        if ok && path != "/state" && path != "/invite" {
            wake();
        }
    });
}

/// Invites a friend to the server the player is on.
pub fn invite(uuid: String) {
    let server = PRESENCE.lock().ok().and_then(|p| if p.0 == "server" { p.1.clone() } else { None });
    let Some(server) = server else {
        emit(Event::OxideFriends { friends: None, requests: None, invites: None, message: None, error: Some("Join a server first, then invite friends to it.".into()) });
        return;
    };
    act("/invite", json!({ "uuid": uuid, "server": server }));
}
