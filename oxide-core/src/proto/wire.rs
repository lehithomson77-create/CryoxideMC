//! Minecraft's wire format: VarInts, length-prefixed strings, big-endian
//! numbers, and a bounds-checked reader over one packet body.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireError(pub String);

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WireError {}

pub type WireResult<T> = Result<T, WireError>;

fn err<T>(msg: impl Into<String>) -> WireResult<T> {
    Err(WireError(msg.into()))
}

pub fn write_varint(buf: &mut Vec<u8>, value: i32) {
    let mut v = value as u32;
    loop {
        if v & !0x7F == 0 {
            buf.push(v as u8);
            return;
        }
        buf.push(((v & 0x7F) | 0x80) as u8);
        v >>= 7;
    }
}

pub fn varint_len(value: i32) -> usize {
    let mut v = value as u32;
    let mut n = 1;
    while v & !0x7F != 0 {
        v >>= 7;
        n += 1;
    }
    n
}

pub fn write_string(buf: &mut Vec<u8>, s: &str) {
    write_varint(buf, s.len() as i32);
    buf.extend_from_slice(s.as_bytes());
}

pub fn write_byte_array(buf: &mut Vec<u8>, bytes: &[u8]) {
    write_varint(buf, bytes.len() as i32);
    buf.extend_from_slice(bytes);
}

pub fn write_bool(buf: &mut Vec<u8>, b: bool) {
    buf.push(u8::from(b));
}

/// A packet: its id, then whatever the caller appends.
pub fn packet(id: i32) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    write_varint(&mut buf, id);
    buf
}

/// Reads one packet body. Every read checks the bounds first.
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn bytes(&mut self, n: usize) -> WireResult<&'a [u8]> {
        if self.remaining() < n {
            return err(format!(
                "packet ended early: wanted {n} bytes, {} left",
                self.remaining()
            ));
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    pub fn rest(&mut self) -> &'a [u8] {
        let out = &self.data[self.pos..];
        self.pos = self.data.len();
        out
    }

    pub fn u8(&mut self) -> WireResult<u8> {
        Ok(self.bytes(1)?[0])
    }

    pub fn bool(&mut self) -> WireResult<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => err(format!("bad boolean byte {other}")),
        }
    }

    pub fn u16(&mut self) -> WireResult<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn i16(&mut self) -> WireResult<i16> {
        Ok(self.u16()? as i16)
    }

    pub fn i32(&mut self) -> WireResult<i32> {
        let b = self.bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i64(&mut self) -> WireResult<i64> {
        let b = self.bytes(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(i64::from_be_bytes(a))
    }

    pub fn f32(&mut self) -> WireResult<f32> {
        Ok(f32::from_bits(self.i32()? as u32))
    }

    pub fn f64(&mut self) -> WireResult<f64> {
        Ok(f64::from_bits(self.i64()? as u64))
    }

    pub fn uuid(&mut self) -> WireResult<u128> {
        let b = self.bytes(16)?;
        let mut a = [0u8; 16];
        a.copy_from_slice(b);
        Ok(u128::from_be_bytes(a))
    }

    pub fn varint(&mut self) -> WireResult<i32> {
        let mut result: u32 = 0;
        for i in 0..5 {
            let byte = self.u8()?;
            result |= ((byte & 0x7F) as u32) << (7 * i);
            if byte & 0x80 == 0 {
                return Ok(result as i32);
            }
        }
        err("VarInt is longer than 5 bytes")
    }

    pub fn varlong(&mut self) -> WireResult<i64> {
        let mut result: u64 = 0;
        for i in 0..10 {
            let byte = self.u8()?;
            result |= ((byte & 0x7F) as u64) << (7 * i);
            if byte & 0x80 == 0 {
                return Ok(result as i64);
            }
        }
        err("VarLong is longer than 10 bytes")
    }

    /// A length-prefixed UTF-8 string of at most `max_chars` characters.
    pub fn string(&mut self, max_chars: usize) -> WireResult<String> {
        let len = self.varint()?;
        if len < 0 {
            return err("negative string length");
        }
        let len = len as usize;
        if len > max_chars * 3 {
            return err(format!("string of {len} bytes is over the limit"));
        }
        let bytes = self.bytes(len)?;
        String::from_utf8(bytes.to_vec()).or_else(|_| err("string is not valid UTF-8"))
    }

    pub fn byte_array(&mut self) -> WireResult<&'a [u8]> {
        let len = self.varint()?;
        if len < 0 {
            return err("negative array length");
        }
        self.bytes(len as usize)
    }
}

/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`.
pub fn uuid_to_string(u: u128) -> String {
    let h = format!("{u:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// Parses a UUID with or without dashes.
pub fn parse_uuid(s: &str) -> Option<u128> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok()
}

/// Minecraft's server hash: the SHA-1 digest read as a signed big-endian
/// number and printed in hex, with a minus sign when negative.
pub fn minecraft_hex_digest(digest: &[u8; 20]) -> String {
    let negative = digest[0] & 0x80 != 0;
    let mut bytes = *digest;
    if negative {
        let mut carry = true;
        for b in bytes.iter_mut().rev() {
            *b = !*b;
            if carry {
                let (v, c) = b.overflowing_add(1);
                *b = v;
                carry = c;
            }
        }
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let trimmed = hex.trim_start_matches('0');
    let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
    if negative {
        format!("-{trimmed}")
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_round_trip() {
        for v in [0, 1, 2, 127, 128, 255, 25565, 2097151, i32::MAX, -1, i32::MIN] {
            let mut buf = Vec::new();
            write_varint(&mut buf, v);
            assert_eq!(buf.len(), varint_len(v));
            assert_eq!(Reader::new(&buf).varint().unwrap(), v);
        }
    }

    #[test]
    fn varint_known_bytes() {
        let mut buf = Vec::new();
        write_varint(&mut buf, 25565);
        assert_eq!(buf, [0xdd, 0xc7, 0x01]);
        let mut buf = Vec::new();
        write_varint(&mut buf, -1);
        assert_eq!(buf, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    }

    #[test]
    fn strings_round_trip() {
        let mut buf = Vec::new();
        write_string(&mut buf, "héllo §a");
        assert_eq!(Reader::new(&buf).string(32).unwrap(), "héllo §a");
    }

    #[test]
    fn reader_stops_at_the_end() {
        let mut r = Reader::new(&[1, 2]);
        assert!(r.i32().is_err());
    }

    #[test]
    fn uuids_format_and_parse() {
        let u = 0x069a79f444e94726a5befca90e38aaf5u128;
        assert_eq!(uuid_to_string(u), "069a79f4-44e9-4726-a5be-fca90e38aaf5");
        assert_eq!(parse_uuid("069a79f444e94726a5befca90e38aaf5"), Some(u));
    }

    fn digest_from_hex(h: &str) -> [u8; 20] {
        let mut out = [0u8; 20];
        for i in 0..20 {
            out[i] = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap();
        }
        out
    }

    #[test]
    fn server_hash_matches_known_examples() {
        // sha1("Notch"), sha1("jeb_"), sha1("simon").
        assert_eq!(
            minecraft_hex_digest(&digest_from_hex("4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48")),
            "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48"
        );
        assert_eq!(
            minecraft_hex_digest(&digest_from_hex("8362a4ffbb3ecfef65a284a04a3ce83fd4b1d73f")),
            "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"
        );
        assert_eq!(
            minecraft_hex_digest(&digest_from_hex("088e16a1019277b15d58faf0541e11910eb756f6")),
            "88e16a1019277b15d58faf0541e11910eb756f6"
        );
    }
}
