//! Packet framing over TCP: a VarInt length, optional zlib compression above
//! the server's threshold, and optional AES/CFB-8 encryption of everything.

use std::io::{self, Read, Write};
use std::net::TcpStream;

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::crypto::Cfb8;
use crate::proto::wire::{write_varint, Reader};

/// The game's limit on one frame.
const MAX_FRAME: usize = 2 * 1024 * 1024;
/// The game's limit on a packet once decompressed.
const MAX_UNCOMPRESSED: usize = 8 * 1024 * 1024;

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// The sending half. Shared behind a mutex so the UI thread can send chat
/// while the reading thread answers keep-alives.
pub struct Writer {
    /// `None` for singleplayer: packets go to the local world instead.
    stream: Option<TcpStream>,
    cipher: Option<Cfb8>,
    threshold: i32,
}

impl Writer {
    pub fn new(stream: TcpStream) -> Self {
        Writer {
            stream: Some(stream),
            cipher: None,
            threshold: -1,
        }
    }

    /// A writer with no server behind it (singleplayer).
    pub fn local() -> Self {
        Writer { stream: None, cipher: None, threshold: -1 }
    }

    pub fn enable_encryption(&mut self, secret: &[u8; 16]) {
        self.cipher = Some(Cfb8::new(secret));
    }

    pub fn set_threshold(&mut self, threshold: i32) {
        self.threshold = threshold;
    }

    /// Sends one packet (its id, then its body).
    pub fn send(&mut self, packet: &[u8]) -> io::Result<()> {
        if self.stream.is_none() {
            return Ok(());
        }
        let mut body = Vec::with_capacity(packet.len() + 5);
        if self.threshold >= 0 {
            if packet.len() >= self.threshold as usize {
                write_varint(&mut body, packet.len() as i32);
                let mut enc = ZlibEncoder::new(body, Compression::default());
                enc.write_all(packet)?;
                body = enc.finish()?;
            } else {
                write_varint(&mut body, 0);
                body.extend_from_slice(packet);
            }
        } else {
            body.extend_from_slice(packet);
        }
        let mut frame = Vec::with_capacity(body.len() + 5);
        write_varint(&mut frame, body.len() as i32);
        frame.extend_from_slice(&body);
        if let Some(c) = &mut self.cipher {
            c.encrypt(&mut frame);
        }
        let Some(stream) = self.stream.as_mut() else { return Ok(()) };
        stream.write_all(&frame)?;
        stream.flush()
    }
}

/// The receiving half, owned by the connection's thread.
pub struct Inbound {
    stream: TcpStream,
    cipher: Option<Cfb8>,
    threshold: i32,
    buf: Vec<u8>,
    pos: usize,
}

impl Inbound {
    pub fn new(stream: TcpStream) -> Self {
        Inbound {
            stream,
            cipher: None,
            threshold: -1,
            buf: Vec::with_capacity(32 * 1024),
            pos: 0,
        }
    }

    /// Bytes already read past the last packet are still ciphertext, so they
    /// get decrypted now too.
    pub fn enable_encryption(&mut self, secret: &[u8; 16]) {
        let mut c = Cfb8::new(secret);
        c.decrypt(&mut self.buf[self.pos..]);
        self.cipher = Some(c);
    }

    pub fn set_threshold(&mut self, threshold: i32) {
        self.threshold = threshold;
    }

    fn fill(&mut self) -> io::Result<()> {
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        let mut tmp = [0u8; 16 * 1024];
        let n = loop {
            match self.stream.read(&mut tmp) {
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        };
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "The server closed the connection",
            ));
        }
        let chunk = &mut tmp[..n];
        if let Some(c) = &mut self.cipher {
            c.decrypt(chunk);
        }
        self.buf.extend_from_slice(chunk);
        Ok(())
    }

    fn byte(&mut self) -> io::Result<u8> {
        while self.pos >= self.buf.len() {
            self.fill()?;
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn exact(&mut self, n: usize) -> io::Result<Vec<u8>> {
        while self.buf.len() - self.pos < n {
            self.fill()?;
        }
        let out = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(out)
    }

    fn frame_len(&mut self) -> io::Result<usize> {
        let mut result: u32 = 0;
        for i in 0..3 {
            let b = self.byte()?;
            result |= ((b & 0x7F) as u32) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(result as usize);
            }
        }
        Err(invalid("frame length is too long"))
    }

    /// Reads one packet: its id, then its body.
    pub fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        let len = self.frame_len()?;
        if len == 0 || len > MAX_FRAME {
            return Err(invalid(format!("bad frame length {len}")));
        }
        let frame = self.exact(len)?;
        if self.threshold < 0 {
            return Ok(frame);
        }
        let mut r = Reader::new(&frame);
        let data_len = r.varint().map_err(|e| invalid(e.0))?;
        let rest = r.rest();
        if data_len == 0 {
            return Ok(rest.to_vec());
        }
        if data_len < 0 || data_len as usize > MAX_UNCOMPRESSED {
            return Err(invalid(format!("bad uncompressed length {data_len}")));
        }
        let data_len = data_len as usize;
        let mut out = Vec::with_capacity(data_len);
        ZlibDecoder::new(rest)
            .take(data_len as u64 + 1)
            .read_to_end(&mut out)?;
        if out.len() != data_len {
            return Err(invalid("compressed packet has the wrong length"));
        }
        Ok(out)
    }
}
