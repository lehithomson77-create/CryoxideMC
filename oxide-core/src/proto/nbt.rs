//! Network NBT (a tag type byte, then the payload, with no root name), and
//! turning a chat component stored as NBT into plain text.

use super::wire::{Reader, WireError, WireResult};

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Tag::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i32> {
        match self {
            Tag::Byte(v) => Some(*v as i32),
            Tag::Short(v) => Some(*v as i32),
            Tag::Int(v) => Some(*v),
            Tag::Long(v) => Some(*v as i32),
            _ => None,
        }
    }

    pub fn as_list(&self) -> &[Tag] {
        match self {
            Tag::List(v) => v,
            _ => &[],
        }
    }

    pub fn entries(&self) -> &[(String, Tag)] {
        match self {
            Tag::Compound(v) => v,
            _ => &[],
        }
    }
}

/// Reads a saved NBT file's root: a named compound.
pub fn read_file(r: &mut Reader) -> WireResult<Tag> {
    let kind = r.u8()?;
    if kind == 0 {
        return Ok(Tag::End);
    }
    let _name = read_java_string(r)?;
    read_payload(r, kind, 0)
}

const MAX_DEPTH: usize = 512;

/// Reads one network NBT value.
pub fn read_network(r: &mut Reader) -> WireResult<Tag> {
    let kind = r.u8()?;
    if kind == 0 {
        return Ok(Tag::End);
    }
    read_payload(r, kind, 0)
}

fn bad(msg: &str) -> WireError {
    WireError(format!("bad NBT: {msg}"))
}

fn len(r: &mut Reader) -> WireResult<usize> {
    let n = r.i32()?;
    if n < 0 {
        return Err(bad("negative length"));
    }
    let n = n as usize;
    if n > r.remaining() {
        return Err(bad("length is past the end of the packet"));
    }
    Ok(n)
}

/// Java's "modified UTF-8": like UTF-8, but NUL is written as C0 80 and
/// characters outside the BMP as two surrogate halves.
fn read_java_string(r: &mut Reader) -> WireResult<String> {
    let n = r.u16()? as usize;
    let bytes = r.bytes(n)?;
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(s.to_owned());
    }
    let mut units: Vec<u16> = Vec::with_capacity(n);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b & 0x80 == 0 {
            units.push(b as u16);
            i += 1;
        } else if b & 0xE0 == 0xC0 && i + 1 < bytes.len() {
            units.push((((b & 0x1F) as u16) << 6) | (bytes[i + 1] & 0x3F) as u16);
            i += 2;
        } else if b & 0xF0 == 0xE0 && i + 2 < bytes.len() {
            units.push(
                (((b & 0x0F) as u16) << 12)
                    | (((bytes[i + 1] & 0x3F) as u16) << 6)
                    | (bytes[i + 2] & 0x3F) as u16,
            );
            i += 3;
        } else {
            units.push(0xFFFD);
            i += 1;
        }
    }
    Ok(String::from_utf16_lossy(&units))
}

fn read_payload(r: &mut Reader, kind: u8, depth: usize) -> WireResult<Tag> {
    if depth > MAX_DEPTH {
        return Err(bad("nested too deeply"));
    }
    Ok(match kind {
        1 => Tag::Byte(r.u8()? as i8),
        2 => Tag::Short(r.i16()?),
        3 => Tag::Int(r.i32()?),
        4 => Tag::Long(r.i64()?),
        5 => Tag::Float(r.f32()?),
        6 => Tag::Double(r.f64()?),
        7 => {
            let n = len(r)?;
            Tag::ByteArray(r.bytes(n)?.to_vec())
        }
        8 => Tag::String(read_java_string(r)?),
        9 => {
            let item = r.u8()?;
            let n = len(r)?;
            let mut items = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                items.push(read_payload(r, item, depth + 1)?);
            }
            Tag::List(items)
        }
        10 => {
            let mut entries = Vec::new();
            loop {
                let item = r.u8()?;
                if item == 0 {
                    break;
                }
                let name = read_java_string(r)?;
                entries.push((name, read_payload(r, item, depth + 1)?));
            }
            Tag::Compound(entries)
        }
        11 => {
            let n = len(r)?;
            let mut v = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                v.push(r.i32()?);
            }
            Tag::IntArray(v)
        }
        12 => {
            let n = len(r)?;
            let mut v = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                v.push(r.i64()?);
            }
            Tag::LongArray(v)
        }
        other => return Err(bad(&format!("unknown tag type {other}"))),
    })
}

/// Plain text of a chat component stored as NBT.
pub fn component_text(tag: &Tag) -> String {
    let mut out = String::new();
    append_component(tag, &mut out, 0);
    out
}

fn append_component(tag: &Tag, out: &mut String, depth: usize) {
    if depth > 64 {
        return;
    }
    match tag {
        Tag::String(s) => out.push_str(s),
        Tag::List(items) => {
            for item in items {
                append_component(item, out, depth + 1);
            }
        }
        Tag::Compound(_) => {
            if let Some(text) = tag.get("text").and_then(Tag::as_str) {
                out.push_str(text);
            } else if let Some(text) = tag.get("").and_then(Tag::as_str) {
                out.push_str(text);
            } else if let Some(key) = tag.get("translate").and_then(Tag::as_str) {
                let args: Vec<String> = match tag.get("with") {
                    Some(Tag::List(items)) => items
                        .iter()
                        .map(|a| {
                            let mut s = String::new();
                            append_component(a, &mut s, depth + 1);
                            s
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let fallback = tag.get("fallback").and_then(Tag::as_str);
                out.push_str(&super::text::translate(key, fallback, &args));
            } else if let Some(key) = tag.get("keybind").and_then(Tag::as_str) {
                out.push_str(key);
            } else if let Some(Tag::Compound(_)) = tag.get("score") {
                if let Some(v) = tag.get("score").and_then(|s| s.get("value")).and_then(Tag::as_str) {
                    out.push_str(v);
                }
            } else if let Some(sel) = tag.get("selector").and_then(Tag::as_str) {
                out.push_str(sel);
            }
            if let Some(Tag::List(extra)) = tag.get("extra") {
                for item in extra {
                    append_component(item, out, depth + 1);
                }
            }
        }
        Tag::Int(v) => out.push_str(&v.to_string()),
        Tag::Byte(v) => out.push_str(&v.to_string()),
        Tag::Long(v) => out.push_str(&v.to_string()),
        Tag::Double(v) => out.push_str(&v.to_string()),
        Tag::Float(v) => out.push_str(&v.to_string()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jstr(buf: &mut Vec<u8>, s: &str) {
        buf.extend((s.len() as u16).to_be_bytes());
        buf.extend(s.as_bytes());
    }

    #[test]
    fn plain_string_component() {
        let mut buf = vec![8];
        jstr(&mut buf, "Welcome!");
        let tag = read_network(&mut Reader::new(&buf)).unwrap();
        assert_eq!(component_text(&tag), "Welcome!");
    }

    #[test]
    fn compound_with_extra() {
        // {text:"Hi ", extra:["there", {text:"!"}]}
        let mut buf = vec![10];
        buf.push(8);
        jstr(&mut buf, "text");
        jstr(&mut buf, "Hi ");
        buf.push(9);
        jstr(&mut buf, "extra");
        buf.push(10);
        buf.extend(2i32.to_be_bytes());
        // compound 1: {text:"there"}
        buf.push(8);
        jstr(&mut buf, "text");
        jstr(&mut buf, "there");
        buf.push(0);
        // compound 2: {text:"!"}
        buf.push(8);
        jstr(&mut buf, "text");
        jstr(&mut buf, "!");
        buf.push(0);
        buf.push(0); // end of root
        let mut r = Reader::new(&buf);
        let tag = read_network(&mut r).unwrap();
        assert_eq!(r.remaining(), 0);
        assert_eq!(component_text(&tag), "Hi there!");
    }

    #[test]
    fn translated_join_message() {
        // {translate:"multiplayer.player.joined", with:["Steve"]}
        let mut buf = vec![10];
        buf.push(8);
        jstr(&mut buf, "translate");
        jstr(&mut buf, "multiplayer.player.joined");
        buf.push(9);
        jstr(&mut buf, "with");
        buf.push(8);
        buf.extend(1i32.to_be_bytes());
        jstr(&mut buf, "Steve");
        buf.push(0);
        let tag = read_network(&mut Reader::new(&buf)).unwrap();
        assert_eq!(component_text(&tag), "Steve joined the game");
    }

    #[test]
    fn truncated_nbt_is_an_error() {
        let buf = vec![10, 8, 0, 4, b't'];
        assert!(read_network(&mut Reader::new(&buf)).is_err());
    }
}
