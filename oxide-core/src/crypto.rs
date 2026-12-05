//! The encryption a Minecraft connection uses: AES-128 in CFB-8 mode, with
//! the shared secret as both key and IV, agreed over RSA.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use rand::RngCore;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use sha1::{Digest, Sha1};

use crate::proto::wire::minecraft_hex_digest;

/// One direction of an AES/CFB-8 stream.
pub struct Cfb8 {
    cipher: Aes128,
    register: [u8; 16],
}

impl Cfb8 {
    pub fn new(secret: &[u8; 16]) -> Self {
        Cfb8 {
            cipher: Aes128::new(GenericArray::from_slice(secret)),
            register: *secret,
        }
    }

    fn keystream_byte(&self) -> u8 {
        let mut block = GenericArray::clone_from_slice(&self.register);
        self.cipher.encrypt_block(&mut block);
        block[0]
    }

    fn shift_in(&mut self, ciphertext: u8) {
        self.register.copy_within(1.., 0);
        self.register[15] = ciphertext;
    }

    pub fn encrypt(&mut self, data: &mut [u8]) {
        for b in data.iter_mut() {
            let c = *b ^ self.keystream_byte();
            self.shift_in(c);
            *b = c;
        }
    }

    pub fn decrypt(&mut self, data: &mut [u8]) {
        for b in data.iter_mut() {
            let c = *b;
            *b = c ^ self.keystream_byte();
            self.shift_in(c);
        }
    }
}

pub fn random_secret() -> [u8; 16] {
    let mut s = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut s);
    s
}

pub fn random_i64() -> i64 {
    rand::thread_rng().next_u64() as i64
}

/// Encrypts `data` with the server's public key (DER, as the server sends it).
pub fn rsa_encrypt(public_key_der: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let key = RsaPublicKey::from_public_key_der(public_key_der)
        .map_err(|e| format!("bad server key: {e}"))?;
    key.encrypt(&mut rand::thread_rng(), Pkcs1v15Encrypt, data)
        .map_err(|e| format!("encryption failed: {e}"))
}

/// The id the session server checks when a player joins an online server.
pub fn server_hash(server_id: &str, secret: &[u8], public_key_der: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(server_id.as_bytes());
    h.update(secret);
    h.update(public_key_der);
    let out = h.finalize();
    let mut digest = [0u8; 20];
    digest.copy_from_slice(&out);
    minecraft_hex_digest(&digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfb8_round_trips_across_calls() {
        let secret = [7u8; 16];
        let mut enc = Cfb8::new(&secret);
        let mut dec = Cfb8::new(&secret);
        let original = b"The quick brown fox jumps over the lazy dog".to_vec();
        let mut data = original.clone();
        enc.encrypt(&mut data[..10]);
        enc.encrypt(&mut data[10..]);
        assert_ne!(data, original);
        dec.decrypt(&mut data[..3]);
        dec.decrypt(&mut data[3..]);
        assert_eq!(data, original);
    }

    #[test]
    fn cfb8_matches_nist_vector() {
        // NIST SP 800-38A, F.3.7 CFB8-AES128.Encrypt (key used as IV here
        // differs, so check the cipher itself with the NIST key and IV).
        let key: [u8; 16] = [
            0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf,
            0x4f, 0x3c,
        ];
        let iv: [u8; 16] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let mut c = Cfb8 {
            cipher: Aes128::new(GenericArray::from_slice(&key)),
            register: iv,
        };
        let mut data = [0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96];
        c.encrypt(&mut data);
        assert_eq!(data, [0x3b, 0x79, 0x42, 0x4c, 0x9c, 0x0d, 0xd4, 0x36]);
    }
}
