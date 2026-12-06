//! OxideMC's engine. The iOS app talks to it through four C functions:
//! `oxide_send` takes a JSON command, `oxide_poll` returns the next JSON
//! event (or NULL), `oxide_free` frees an event string, and
//! `oxide_version` returns the game version the engine speaks.

use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;

use serde::{Deserialize, Serialize};

mod auth;
mod conn;
mod crypto;
mod json_text;
pub mod proto;
mod session;

/// Something for the app to show.
#[derive(Serialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    AuthCode { user_code: String, verification_uri: String },
    AuthOk { name: String, uuid: String, refresh_token: String },
    AuthError { message: String },
    Status { text: String },
    Joined { server: String, version: String },
    Chat { text: String, kind: String },
    CodeOfConduct { text: String },
    Disconnected { reason: String },
}

/// Something the app asks for.
#[derive(Deserialize, Debug)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Command {
    SignIn {
        client_id: String,
        refresh_token: Option<String>,
    },
    /// Finish a sign-in from the Microsoft login page (login.live.com).
    SignInCode {
        code: String,
    },
    SignOut,
    Connect {
        host: String,
        port: u16,
        offline_name: Option<String>,
    },
    Chat {
        text: String,
    },
    AcceptCodeOfConduct,
    Disconnect,
}

static EVENTS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static ACCOUNT: Mutex<Option<auth::Account>> = Mutex::new(None);
static CONNECTION: Mutex<Option<(u64, session::Handle)>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn emit(event: Event) {
    if let Ok(json) = serde_json::to_string(&event) {
        if let Ok(mut q) = EVENTS.lock() {
            q.push_back(json);
            // Don't grow without bound if the app stops polling.
            while q.len() > 5000 {
                q.pop_front();
            }
        }
    }
}

fn disconnect_current() {
    if let Ok(mut c) = CONNECTION.lock() {
        if let Some((_, handle)) = c.take() {
            handle.disconnect();
        }
    }
}

fn finish_sign_in(result: Result<auth::Account, String>) {
    match result {
        Ok(account) => {
            emit(Event::AuthOk {
                name: account.name.clone(),
                uuid: proto::wire::uuid_to_string(account.uuid),
                refresh_token: account.refresh_token.clone(),
            });
            if let Ok(mut a) = ACCOUNT.lock() {
                *a = Some(account);
            }
        }
        Err(message) => emit(Event::AuthError { message }),
    }
}

fn handle(command: Command) {
    match command {
        Command::SignIn {
            client_id,
            refresh_token,
        } => {
            thread::spawn(move || finish_sign_in(auth::sign_in(&client_id, refresh_token.as_deref())));
        }
        Command::SignInCode { code } => {
            thread::spawn(move || finish_sign_in(auth::sign_in_with_code(&code)));
        }
        Command::SignOut => {
            if let Ok(mut a) = ACCOUNT.lock() {
                *a = None;
            }
        }
        Command::Connect {
            host,
            port,
            offline_name,
        } => {
            disconnect_current();
            let profile = match offline_name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                Some(name) => session::Profile::Offline { name },
                None => match ACCOUNT.lock().ok().and_then(|a| a.clone()) {
                    Some(account) => session::Profile::Online(account),
                    None => {
                        emit(Event::Disconnected {
                            reason: "Sign in with Microsoft, or pick an offline name, first.".into(),
                        });
                        return;
                    }
                },
            };
            let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
            thread::spawn(move || {
                session::run(host, port, profile, |h| {
                    if let Ok(mut c) = CONNECTION.lock() {
                        *c = Some((generation, h));
                    }
                });
                if let Ok(mut c) = CONNECTION.lock() {
                    if matches!(&*c, Some((g, _)) if *g == generation) {
                        *c = None;
                    }
                }
            });
        }
        Command::Chat { text } => {
            if let Ok(c) = CONNECTION.lock() {
                if let Some((_, h)) = &*c {
                    h.send_chat(&text);
                }
            }
        }
        Command::AcceptCodeOfConduct => {
            if let Ok(c) = CONNECTION.lock() {
                if let Some((_, h)) = &*c {
                    h.accept_code_of_conduct();
                }
            }
        }
        Command::Disconnect => disconnect_current(),
    }
}

/// Runs a JSON command. Safe to call from any thread.
///
/// # Safety
/// `json` must be NULL or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn oxide_send(json: *const c_char) {
    if json.is_null() {
        return;
    }
    let text = CStr::from_ptr(json).to_string_lossy().into_owned();
    let _ = catch_unwind(AssertUnwindSafe(|| match serde_json::from_str::<Command>(&text) {
        Ok(cmd) => handle(cmd),
        Err(e) => emit(Event::Status {
            text: format!("Bad command from the app: {e}"),
        }),
    }));
}

/// The next event as JSON, or NULL when there is none. Free it with
/// `oxide_free`.
#[no_mangle]
pub extern "C" fn oxide_poll() -> *mut c_char {
    let next = EVENTS.lock().ok().and_then(|mut q| q.pop_front());
    match next.and_then(|s| CString::new(s).ok()) {
        Some(c) => c.into_raw(),
        None => std::ptr::null_mut(),
    }
}

/// Frees a string from `oxide_poll` or `oxide_version`.
///
/// # Safety
/// `s` must be NULL or a pointer returned by this library, freed once.
#[no_mangle]
pub unsafe extern "C" fn oxide_free(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

/// The Minecraft: Java Edition version this engine speaks, e.g. "26.3".
#[no_mangle]
pub extern "C" fn oxide_version() -> *mut c_char {
    CString::new(proto::ids::GAME_VERSION)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse() {
        let c: Command = serde_json::from_str(r#"{"cmd":"connect","host":"a.b","port":25565,"offline_name":"Steve"}"#).unwrap();
        assert!(matches!(c, Command::Connect { port: 25565, .. }));
        let c: Command = serde_json::from_str(r#"{"cmd":"chat","text":"hi"}"#).unwrap();
        assert!(matches!(c, Command::Chat { .. }));
        let c: Command = serde_json::from_str(r#"{"cmd":"sign_in_code","code":"M.C1_abc"}"#).unwrap();
        assert!(matches!(c, Command::SignInCode { .. }));
        let c: Command = serde_json::from_str(r#"{"cmd":"sign_in","client_id":"x"}"#).unwrap();
        assert!(matches!(c, Command::SignIn { refresh_token: None, .. }));
    }

    #[test]
    fn events_serialize_with_type_tag() {
        let s = serde_json::to_string(&Event::Chat {
            text: "hi".into(),
            kind: "system".into(),
        })
        .unwrap();
        assert_eq!(s, r#"{"type":"chat","text":"hi","kind":"system"}"#);
    }
}
