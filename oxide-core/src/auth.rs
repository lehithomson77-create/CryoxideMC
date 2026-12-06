//! Signing in: Microsoft account (device code) → Xbox Live → XSTS →
//! Minecraft services token → Minecraft profile. Also the session-server
//! "join" call an online server checks.

use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::proto::wire::parse_uuid;
use crate::{emit, Event};

const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBL_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";
const JOIN_URL: &str = "https://sessionserver.mojang.com/session/minecraft/join";
const SCOPE: &str = "XboxLive.signin offline_access";

/// The official Minecraft launcher's client ID and its login.live.com
/// endpoints. Used, as other third-party launchers do, until OxideMC's own
/// Azure app is approved for Minecraft sign-in.
pub const LIVE_CLIENT_ID: &str = "00000000402b5328";
const LIVE_TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";
const LIVE_REDIRECT: &str = "https://login.live.com/oauth20_desktop.srf";
const LIVE_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";

#[derive(Clone)]
pub struct Account {
    pub name: String,
    pub uuid: u128,
    pub access_token: String,
    pub refresh_token: String,
    /// The Xbox Live user token (for the friends list).
    pub xbl_token: String,
    /// Where the player's skin picture is.
    pub skin_url: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .user_agent("OxideMC/0.1")
        .build()
}

/// A response's status and JSON body (empty object when there is none).
fn read(result: Result<ureq::Response, ureq::Error>) -> Result<(u16, Value), String> {
    let resp = match result {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(format!("Network error: {e}")),
    };
    let status = resp.status();
    let text = resp.into_string().unwrap_or_default();
    let body = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    Ok((status, body))
}

fn post_form(url: &str, form: &[(&str, &str)]) -> Result<(u16, Value), String> {
    read(agent().post(url).send_form(form))
}

fn post_json(url: &str, body: Value) -> Result<(u16, Value), String> {
    read(
        agent()
            .post(url)
            .set("Accept", "application/json")
            .send_json(body),
    )
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

struct MsTokens {
    access: String,
    refresh: String,
}

fn ms_tokens(v: &Value) -> Option<MsTokens> {
    Some(MsTokens {
        access: str_field(v, "access_token")?,
        refresh: str_field(v, "refresh_token").unwrap_or_default(),
    })
}

fn refresh_ms(client_id: &str, refresh_token: &str) -> Result<MsTokens, String> {
    let (_, v) = post_form(
        TOKEN_URL,
        &[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("scope", SCOPE),
        ],
    )?;
    ms_tokens(&v).ok_or_else(|| "Your saved sign-in expired. Please sign in again.".to_string())
}

fn device_code(client_id: &str) -> Result<MsTokens, String> {
    let (status, v) = post_form(DEVICE_CODE_URL, &[("client_id", client_id), ("scope", SCOPE)])?;
    let (Some(user_code), Some(device_code)) = (str_field(&v, "user_code"), str_field(&v, "device_code")) else {
        let why = str_field(&v, "error_description").unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("Microsoft sign-in couldn't start: {why}"));
    };
    let uri = str_field(&v, "verification_uri").unwrap_or_else(|| "https://www.microsoft.com/link".into());
    let mut interval = v.get("interval").and_then(Value::as_u64).unwrap_or(5).max(1);
    let expires = v.get("expires_in").and_then(Value::as_u64).unwrap_or(900);
    emit(Event::AuthCode {
        user_code,
        verification_uri: uri,
    });

    let deadline = Instant::now() + Duration::from_secs(expires);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_secs(interval));
        let (_, v) = post_form(
            TOKEN_URL,
            &[
                ("client_id", client_id),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("device_code", &device_code),
            ],
        )?;
        if let Some(tokens) = ms_tokens(&v) {
            return Ok(tokens);
        }
        match v.get("error").and_then(Value::as_str) {
            Some("authorization_pending") => {}
            Some("slow_down") => interval += 5,
            Some("authorization_declined") => return Err("Sign-in was cancelled.".into()),
            Some("expired_token") => break,
            _ => {
                let why = str_field(&v, "error_description").unwrap_or_else(|| "unknown error".into());
                return Err(format!("Microsoft sign-in failed: {why}"));
            }
        }
    }
    Err("The sign-in code expired. Please try again.".into())
}

/// Exchanges a login.live.com authorization code, or refreshes a token.
fn live_token(refresh: bool, value: &str) -> Result<MsTokens, String> {
    let (key, grant) = if refresh {
        ("refresh_token", "refresh_token")
    } else {
        ("code", "authorization_code")
    };
    let (status, v) = read(
        agent()
            .get(LIVE_TOKEN_URL)
            .query("client_id", LIVE_CLIENT_ID)
            .query(key, value)
            .query("grant_type", grant)
            // Spelled "redirect_url" on purpose: the login page (OxideMC/WebLogin.swift)
            // sends it the same way, and the code exchange must match it.
            .query("redirect_url", LIVE_REDIRECT)
            .query("scope", LIVE_SCOPE)
            .call(),
    )?;
    ms_tokens(&v).ok_or_else(|| {
        if refresh {
            "Your saved sign-in expired. Please sign in again.".to_string()
        } else {
            let why = str_field(&v, "error_description").unwrap_or_else(|| format!("HTTP {status}"));
            format!("Microsoft sign-in failed: {why}")
        }
    })
}

fn xerr_message(code: u64) -> String {
    match code {
        2148916233 => "This Microsoft account has no Xbox profile yet. Sign in once at minecraft.net, then try again.".into(),
        2148916235 => "Xbox Live isn't available in your country.".into(),
        2148916236 | 2148916237 => "This account needs adult verification on the Xbox website.".into(),
        2148916238 => "This is a child account. An adult needs to add it to a Microsoft family group first.".into(),
        other => format!("Xbox sign-in failed (error {other})."),
    }
}

/// `rps_prefix` is "d=" for tokens from an Azure app and "" for tokens from
/// login.live.com with the launcher's client ID.
fn minecraft_from_ms(ms: MsTokens, rps_prefix: &str) -> Result<Account, String> {
    // Xbox Live user token.
    let (status, xbl) = post_json(
        XBL_URL,
        json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("{rps_prefix}{}", ms.access),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        }),
    )?;
    let xbl_token = str_field(&xbl, "Token").ok_or_else(|| format!("Xbox Live sign-in failed (HTTP {status})."))?;

    // XSTS token for Minecraft services.
    let (status, xsts) = post_json(
        XSTS_URL,
        json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl_token] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        }),
    )?;
    if let Some(code) = xsts.get("XErr").and_then(Value::as_u64) {
        return Err(xerr_message(code));
    }
    let xsts_token = str_field(&xsts, "Token").ok_or_else(|| format!("Xbox sign-in failed (HTTP {status})."))?;
    let uhs = xsts
        .pointer("/DisplayClaims/xui/0/uhs")
        .and_then(Value::as_str)
        .ok_or("Xbox sign-in returned no user hash.")?
        .to_owned();

    // Minecraft services token.
    let (status, mc) = post_json(
        MC_LOGIN_URL,
        json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts_token}") }),
    )?;
    let Some(mc_token) = str_field(&mc, "access_token") else {
        return Err(if status == 403 {
            "Minecraft sign-in isn't enabled for this app yet. Microsoft has to approve the app's client ID first.".into()
        } else {
            format!("Minecraft sign-in failed (HTTP {status}).")
        });
    };

    // The player's profile.
    let (status, profile) = read(
        agent()
            .get(MC_PROFILE_URL)
            .set("Authorization", &format!("Bearer {mc_token}"))
            .call(),
    )?;
    if status == 404 {
        return Err("This account doesn't own Minecraft: Java Edition.".into());
    }
    let name = str_field(&profile, "name").ok_or_else(|| format!("Couldn't load your profile (HTTP {status})."))?;
    let uuid = str_field(&profile, "id")
        .and_then(|s| parse_uuid(&s))
        .ok_or("Your profile had no valid id.")?;

    let skin_url = profile
        .get("skins")
        .and_then(Value::as_array)
        .and_then(|skins| skins.iter().find(|s| s.get("state").and_then(Value::as_str) == Some("ACTIVE")).or(skins.first()))
        .and_then(|s| s.get("url"))
        .and_then(Value::as_str)
        .map(String::from);
    Ok(Account {
        name,
        uuid,
        access_token: mc_token,
        refresh_token: ms.refresh,
        xbl_token: xbl_token.clone(),
        skin_url,
    })
}

/// Signs in, silently with a saved refresh token when there is one, or with
/// a device code the user enters at microsoft.com/link.
pub fn sign_in(client_id: &str, refresh_token: Option<&str>) -> Result<Account, String> {
    if client_id.trim().is_empty() {
        return Err("No Microsoft client ID is set in the app yet.".into());
    }
    let refresh_token = refresh_token.filter(|t| !t.is_empty());
    if client_id == LIVE_CLIENT_ID {
        let rt = refresh_token.ok_or("Sign in on the Microsoft page first.")?;
        return minecraft_from_ms(live_token(true, rt)?, "");
    }
    let ms = match refresh_token {
        Some(rt) => match refresh_ms(client_id, rt) {
            Ok(t) => t,
            Err(_) => device_code(client_id)?,
        },
        None => device_code(client_id)?,
    };
    minecraft_from_ms(ms, "d=")
}

/// Finishes a login.live.com sign-in with the code from the login page.
pub fn sign_in_with_code(code: &str) -> Result<Account, String> {
    if code.trim().is_empty() {
        return Err("Microsoft didn't return a sign-in code.".into());
    }
    minecraft_from_ms(live_token(false, code)?, "")
}

/// Tells the session server we're joining `server_hash`, as online servers
/// require before they let a player in.
pub fn join_server(access_token: &str, uuid: u128, server_hash: &str) -> Result<(), String> {
    let (status, _) = post_json(
        JOIN_URL,
        json!({
            "accessToken": access_token,
            "selectedProfile": format!("{uuid:032x}"),
            "serverId": server_hash,
        }),
    )?;
    match status {
        200..=299 => Ok(()),
        403 | 401 => Err("Your session expired. Sign out and sign in again.".into()),
        429 => Err("Too many join attempts. Wait a minute and try again.".into()),
        other => Err(format!("Mojang's session server refused the join (HTTP {other}).")),
    }
}
