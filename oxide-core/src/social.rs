//! The launcher's online bits: Xbox friends (who's online, add and remove
//! by gamertag), the player's head from their skin, and server list pings
//! (message of the day, players online, ping, icon).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::proto::wire::{packet, write_string, write_varint, Reader};

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(15)).user_agent("OxideMC").build()
}

/// An Xbox friend.
#[derive(Serialize, Debug, Clone)]
pub struct Friend {
    pub xuid: String,
    pub gamertag: String,
    pub online: bool,
    /// What they're up to ("Playing Minecraft", "Last seen 2h ago"…).
    pub status: String,
    pub picture: Option<String>,
    /// They follow back (a two-way friend).
    pub mutual: bool,
}

/// An Xbox Live authorisation header for Xbox's own services.
fn xbox_auth(xbl_token: &str) -> Result<String, String> {
    let resp = agent()
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .set("x-xbl-contract-version", "1")
        .send_json(json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl_token] },
            "RelyingParty": "http://xboxlive.com",
            "TokenType": "JWT"
        }));
    let v: Value = match resp {
        Ok(r) => r.into_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(401, _)) => return Err("Your Xbox sign-in has expired. Sign out and back in.".into()),
        Err(e) => return Err(format!("Couldn't reach Xbox Live: {e}")),
    };
    let token = v.get("Token").and_then(Value::as_str).ok_or("Xbox Live said no.")?;
    let uhs = v.pointer("/DisplayClaims/xui/0/uhs").and_then(Value::as_str).ok_or("Xbox Live said no.")?;
    Ok(format!("XBL3.0 x={uhs};{token}"))
}

/// The Xbox friends list, online friends first.
pub fn friends(xbl_token: &str) -> Result<Vec<Friend>, String> {
    let auth = xbox_auth(xbl_token)?;
    let v: Value = agent()
        .get("https://peoplehub.xboxlive.com/users/me/people/social/decoration/presencedetail")
        .set("Authorization", &auth)
        .set("x-xbl-contract-version", "5")
        .set("Accept-Language", "en-US")
        .call()
        .map_err(|e| format!("Couldn't load your friends: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    let mut out: Vec<Friend> = v
        .get("people")
        .and_then(Value::as_array)
        .map(|people| {
            people
                .iter()
                .map(|p| {
                    let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                    let online = s("presenceState") == "Online";
                    Friend {
                        xuid: s("xuid"),
                        gamertag: if s("gamertag").is_empty() { s("displayName") } else { s("gamertag") },
                        online,
                        status: if s("presenceText").is_empty() { if online { "Online".into() } else { "Offline".into() } } else { s("presenceText") },
                        picture: Some(s("displayPicRaw")).filter(|u| u.starts_with("https://")),
                        mutual: p.get("isFollowingCaller").and_then(Value::as_bool).unwrap_or(false),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.online.cmp(&a.online).then(a.gamertag.to_lowercase().cmp(&b.gamertag.to_lowercase())));
    Ok(out)
}

/// Follows someone by gamertag (they become a friend once they add you back).
pub fn add_friend(xbl_token: &str, gamertag: &str) -> Result<(), String> {
    let auth = xbox_auth(xbl_token)?;
    let tag: String = gamertag.trim().chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '#').collect();
    if tag.is_empty() {
        return Err("Type a gamertag.".into());
    }
    let profile: Value = agent()
        .get(&format!("https://profile.xboxlive.com/users/gt({})/profile/settings?settings=Gamertag", tag.replace(' ', "%20").replace('#', "%23")))
        .set("Authorization", &auth)
        .set("x-xbl-contract-version", "2")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => format!("No Xbox player called \"{tag}\"."),
            e => format!("Couldn't look up \"{tag}\": {e}"),
        })?
        .into_json()
        .map_err(|e| e.to_string())?;
    let xuid = profile.pointer("/profileUsers/0/id").and_then(Value::as_str).ok_or_else(|| format!("No Xbox player called \"{tag}\"."))?;
    agent()
        .put(&format!("https://social.xboxlive.com/users/me/people/xuid({xuid})"))
        .set("Authorization", &auth)
        .set("x-xbl-contract-version", "2")
        .call()
        .map_err(|e| format!("Couldn't add {tag}: {e}"))?;
    Ok(())
}

pub fn remove_friend(xbl_token: &str, xuid: &str) -> Result<(), String> {
    let auth = xbox_auth(xbl_token)?;
    let xuid: String = xuid.chars().filter(|c| c.is_ascii_digit()).collect();
    agent()
        .delete(&format!("https://social.xboxlive.com/users/me/people/xuid({xuid})"))
        .set("Authorization", &auth)
        .set("x-xbl-contract-version", "2")
        .call()
        .map_err(|e| format!("Couldn't remove them: {e}"))?;
    Ok(())
}

/// The front of the player's head from their skin: 8×8 RGBA, with the hat
/// layer on top.
pub fn head(skin_url: &str) -> Option<Vec<u8>> {
    if !skin_url.starts_with("http://textures.minecraft.net/") && !skin_url.starts_with("https://textures.minecraft.net/") {
        return None;
    }
    let url = skin_url.replacen("http://", "https://", 1);
    let mut data = Vec::new();
    agent().get(&url).call().ok()?.into_reader().take(1 << 20).read_to_end(&mut data).ok()?;
    let img = crate::assets::decode_png(&data).ok()?;
    let k = (img.width / 64).max(1);
    let mut out = vec![0u8; 8 * 8 * 4];
    for y in 0..8u32 {
        for x in 0..8u32 {
            let px = |ox: u32, oy: u32| {
                let i = (((oy + y) * k * img.width + (ox + x) * k) * 4) as usize;
                img.rgba.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]]).unwrap_or([0; 4])
            };
            let face = px(8, 8);
            let hat = px(40, 8);
            let c = if hat[3] > 127 { hat } else { face };
            let o = ((y * 8 + x) * 4) as usize;
            out[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Some(out)
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

/// A server's answer to the server-list ping.
#[derive(Serialize, Debug, Default)]
pub struct ServerStatus {
    pub address: String,
    pub online: bool,
    pub motd: String,
    pub players: i64,
    pub max_players: i64,
    pub version: String,
    pub ping: i64,
    /// The server's icon: PNG, base64.
    pub icon: Option<String>,
    pub error: Option<String>,
}

/// Asks a server for its status, the way the game's server list does.
pub fn ping(address: &str, host: &str, port: u16) -> ServerStatus {
    let mut st = ServerStatus { address: address.to_string(), ..Default::default() };
    match ping_inner(host, port) {
        Ok((v, ms)) => {
            st.online = true;
            st.ping = ms;
            st.motd = match v.get("description") {
                Some(Value::String(s)) => crate::json_text::component_text(&Value::String(s.clone()).to_string()),
                Some(d) => crate::json_text::component_text(&d.to_string()),
                None => String::new(),
            };
            st.players = v.pointer("/players/online").and_then(Value::as_i64).unwrap_or(0);
            st.max_players = v.pointer("/players/max").and_then(Value::as_i64).unwrap_or(0);
            st.version = v.pointer("/version/name").and_then(Value::as_str).unwrap_or("").to_string();
            st.icon = v.get("favicon").and_then(Value::as_str).and_then(|f| f.split_once("base64,")).map(|(_, b)| b.replace('\n', ""));
        }
        Err(e) => st.error = Some(e),
    }
    st
}

fn ping_inner(host: &str, port: u16) -> Result<(Value, i64), String> {
    let addr = (host, port).to_socket_addrs().map_err(|_| "Can't find server".to_string())?.next().ok_or("Can't find server")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|_| "Can't connect".to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let frame = |body: Vec<u8>| {
        let mut f = Vec::new();
        write_varint(&mut f, body.len() as i32);
        f.extend(body);
        f
    };
    let mut hs = packet(0x00);
    write_varint(&mut hs, crate::proto::ids::PROTOCOL);
    write_string(&mut hs, host);
    hs.extend(port.to_be_bytes());
    write_varint(&mut hs, 1);
    let mut out = frame(hs);
    out.extend(frame(packet(0x00)));
    s.write_all(&out).map_err(|e| e.to_string())?;
    let read_frame = |s: &mut TcpStream| -> Result<Vec<u8>, String> {
        let mut len: i32 = 0;
        for i in 0..5 {
            let mut b = [0u8; 1];
            s.read_exact(&mut b).map_err(|_| "No answer".to_string())?;
            len |= ((b[0] & 0x7f) as i32) << (7 * i);
            if b[0] & 0x80 == 0 {
                break;
            }
        }
        if !(1..=1 << 21).contains(&len) {
            return Err("Bad answer".into());
        }
        let mut body = vec![0u8; len as usize];
        s.read_exact(&mut body).map_err(|_| "No answer".to_string())?;
        Ok(body)
    };
    let body = read_frame(&mut s)?;
    let mut r = Reader::new(&body);
    if r.varint().map_err(|e| e.0)? != 0 {
        return Err("Bad answer".into());
    }
    let json = r.string(1 << 20).map_err(|e| e.0)?;
    let v: Value = serde_json::from_str(&json).map_err(|_| "Bad answer".to_string())?;
    let start = Instant::now();
    let mut p = packet(0x01);
    p.extend(42i64.to_be_bytes());
    let ms = if s.write_all(&frame(p)).is_ok() && read_frame(&mut s).is_ok() { start.elapsed().as_millis() as i64 } else { -1 };
    Ok((v, ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
