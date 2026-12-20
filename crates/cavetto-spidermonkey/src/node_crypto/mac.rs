//! Streaming MAC providers share the generation-owned hash table and limit.
//! HMAC uses the existing digest provider and GMAC uses the AEAD AAD path.
use super::{HashState, Mac, MacState, MAX_BINARY};
use poly1305::{
    universal_hash::{KeyInit, UniversalHash},
    Poly1305,
};
use serde_json::Value;
use siphasher::{
    sip::SipHasher24,
    sip128::{Hasher128, SipHasher24 as Sip128},
};
use std::hash::Hasher;
use tiny_keccak::{Hasher as _, Kmac};

const BAD_KEY: &str = "ERR_OSSL_INVALID_KEY_LENGTH: invalid key length";
const BAD_SIZE: &str = "ERR_OSSL_NOT_XOF_OR_INVALID_LENGTH: invalid output length";
const BAD_CUSTOM: &str = "ERR_OSSL_INVALID_CUSTOM_LENGTH: invalid customization length";
const BAD_SALT: &str = "ERR_OSSL_INVALID_SALT_LENGTH: invalid salt length";

#[derive(Clone)]
struct Poly {
    state: Poly1305,
    tail: Vec<u8>,
}

impl HashState for Poly {
    // Only the final partial block uses the library's unpadded interface.
    fn update(&mut self, mut data: &[u8]) {
        if !self.tail.is_empty() {
            let n = data.len().min(16 - self.tail.len());
            self.tail.extend_from_slice(&data[..n]);
            if self.tail.len() < 16 {
                return;
            }
            self.state
                .update(&[*poly1305::Block::from_slice(&self.tail)]);
            self.tail.clear();
            data = &data[n..];
        }
        let split = data.len() / 16 * 16;
        self.state.update_padded(&data[..split]);
        self.tail.extend_from_slice(&data[split..]);
    }
    fn finish(self: Box<Self>) -> Vec<u8> {
        self.state.compute_unpadded(&self.tail).to_vec()
    }
    fn duplicate(&self) -> Box<dyn HashState> {
        Box::new(self.clone())
    }
}

#[derive(Clone)]
enum Provider {
    Kmac(Kmac, usize),
    BlakeB(blake2b_simd::State),
    BlakeS(blake2s_simd::State),
    Sip(SipHasher24),
    Sip128(Sip128),
}
impl HashState for Provider {
    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Kmac(m, _) => m.update(data),
            Self::BlakeB(m) => {
                m.update(data);
            }
            Self::BlakeS(m) => {
                m.update(data);
            }
            Self::Sip(m) => m.write(data),
            Self::Sip128(m) => m.write(data),
        }
    }
    fn finish(self: Box<Self>) -> Vec<u8> {
        match *self {
            Self::Kmac(m, len) => {
                let mut out = vec![0; len];
                m.finalize(&mut out);
                out
            }
            Self::BlakeB(m) => m.finalize().as_bytes().to_vec(),
            Self::BlakeS(m) => m.finalize().as_bytes().to_vec(),
            Self::Sip(m) => m.finish().to_le_bytes().to_vec(),
            Self::Sip128(m) => m.finish128().as_bytes().to_vec(),
        }
    }
    fn duplicate(&self) -> Box<dyn HashState> {
        Box::new(self.clone())
    }
}

pub(super) fn create(
    args: &Value,
    key: &[u8],
    custom: &[u8],
    salt: &[u8],
) -> Result<Box<dyn HashState>, String> {
    let len = super::number(&args[2], 0, MAX_BINARY as u64)?;
    macro_rules! cmac {
        ($cipher:ty) => {
            Box::new(MacState(
                <cmac::Cmac<$cipher> as Mac>::new_from_slice(key).map_err(|_| BAD_KEY)?,
            ))
        };
    }
    macro_rules! blake {
        ($provider:ident,$name:ident,$max:expr) => {{
            if key.is_empty() || key.len() > $max {
                return Err(BAD_KEY.into());
            }
            if len == 0 || len > $max {
                return Err(BAD_SIZE.into());
            }
            if custom.len() > $max / 4 {
                return Err(BAD_CUSTOM.into());
            }
            if salt.len() > $max / 4 {
                return Err(BAD_SALT.into());
            }
            Provider::$name(
                $provider::Params::new()
                    .hash_length(len)
                    .key(key)
                    .salt(salt)
                    .personal(custom)
                    .to_state(),
            )
        }};
    }
    let algorithm = args[1].as_str().ok_or("EINVAL: MAC name")?;
    let state = match algorithm {
        "cmac" => {
            return Ok(match key.len() {
                16 => cmac!(aes::Aes128),
                24 => cmac!(aes::Aes192),
                32 => cmac!(aes::Aes256),
                _ => return Err(BAD_KEY.into()),
            })
        }
        "poly1305" => {
            return Ok(Box::new(Poly {
                state: Poly1305::new_from_slice(key).map_err(|_| BAD_KEY)?,
                tail: Vec::with_capacity(16),
            }))
        }
        "kmac128" | "kmac256" => {
            if !(4..=512).contains(&key.len()) {
                return Err(BAD_KEY.into());
            }
            if custom.len() > 512 {
                return Err(BAD_CUSTOM.into());
            }
            let mac = if algorithm == "kmac128" {
                Kmac::v128(key, custom)
            } else {
                Kmac::v256(key, custom)
            };
            Provider::Kmac(mac, len)
        }
        "blake2bmac" => blake!(blake2b_simd, BlakeB, 64),
        "blake2smac" => blake!(blake2s_simd, BlakeS, 32),
        "siphash" => {
            const INVALID: &str = "ERR_CRYPTO_OPERATION_FAILED: Failed to initialize MAC";
            let k = key.try_into().map_err(|_| INVALID)?;
            match len {
                8 => Provider::Sip(SipHasher24::new_with_key(k)),
                16 => Provider::Sip128(Sip128::new_with_key(k)),
                _ => return Err(INVALID.into()),
            }
        }
        _ => return Err("ERR_CRYPTO_INVALID_MAC: invalid MAC".into()),
    };
    Ok(Box::new(state))
}
