//! Bounded Node cipher states. Cryptographic modes are provided by RustCrypto
//! and ring. AEAD is one authenticated message, never a homemade STREAM format.
mod gcm;
#[cfg(target_os="linux")]
mod key_wrap;
use super::node_binary::{body, empty, BinaryMetrics, TaskResult, MAX_BINARY};
use aes::{Aes128, Aes192, Aes256};
use cipher::{
    block_padding::{Padding, Pkcs7},
    generic_array::GenericArray,
    inout::InOutBuf,
    typenum::U16,
    BlockDecryptMut, BlockEncryptMut, KeyIvInit, StreamCipher,
};
use ring::aead;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
};
use subtle::{ConstantTimeEq, ConstantTimeLess};
use zeroize::{Zeroize, Zeroizing};

const MAX_STATES: usize = 2048;
const MAX_BUFFERED: usize = 32 * 1024 * 1024;
const MAX_AAD: usize = 1024 * 1024;
const MAX_MESSAGE: usize = MAX_BINARY - 16;
type R<T> = Result<T, String>;
fn invalid() -> String {
    "ERR_CRYPTO_INVALID_STATE: cipher state or parameter".into()
}
fn auth() -> String {
    "ERR_CRYPTO_AUTH_FAILED: authenticated decryption failed".into()
}
const CIPHERS: &[&str] = &[
    "aes-128-cbc",
    "aes-192-cbc",
    "aes-256-cbc",
    "aes-128-ctr",
    "aes-192-ctr",
    "aes-256-ctr",
    "aes-128-xts",
    "aes-256-xts",
    "aes-128-gcm",
    "aes-192-gcm",
    "aes-256-gcm",
    "chacha20-poly1305",
];

trait BlockMode: Send {
    fn process(&mut self, buf: InOutBuf<'_, '_, u8>);
}
struct Enc<C>(C);
impl<C: BlockEncryptMut + Send> BlockMode for Enc<C> {
    fn process(&mut self, buf: InOutBuf<'_, '_, u8>) {
        let (b, tail) = buf.into_chunks::<C::BlockSize>();
        debug_assert_eq!(tail.len(), 0);
        self.0.encrypt_blocks_inout_mut(b)
    }
}
struct Dec<C>(C);
impl<C: BlockDecryptMut + Send> BlockMode for Dec<C> {
    fn process(&mut self, buf: InOutBuf<'_, '_, u8>) {
        let (b, tail) = buf.into_chunks::<C::BlockSize>();
        debug_assert_eq!(tail.len(), 0);
        self.0.decrypt_blocks_inout_mut(b)
    }
}
fn block_mode(name: &str, key: &[u8], iv: &[u8], enc: bool) -> R<Box<dyn BlockMode>> {
    macro_rules! make {
        ($a:ty) => {
            if enc {
                Box::new(Enc(
                    cbc::Encryptor::<$a>::new_from_slices(key, iv).map_err(|_| invalid())?
                ))
            } else {
                Box::new(Dec(
                    cbc::Decryptor::<$a>::new_from_slices(key, iv).map_err(|_| invalid())?
                ))
            }
        };
    }
    macro_rules! ecb {
        ($a:ty) => {{
            let cipher = <$a as cipher::KeyInit>::new_from_slice(key).map_err(|_|invalid())?;
            if !iv.is_empty() { return Err(invalid()); }
            if enc { Box::new(Enc(cipher)) } else { Box::new(Dec(cipher)) }
        }};
    }
    Ok(match name {
        "aes-128-ecb" => ecb!(Aes128),
        "aes-192-ecb" => ecb!(Aes192),
        "aes-256-ecb" => ecb!(Aes256),
        #[cfg(target_os="linux")]
        "des-ede3-cbc" => make!(des::TdesEde3),
        "aes-128-cbc" => make!(Aes128),
        "aes-192-cbc" => make!(Aes192),
        "aes-256-cbc" => make!(Aes256),
        _ => return Err(invalid()),
    })
}
trait Counter: Send {
    fn apply(&mut self, input: InOutBuf<'_, '_, u8>) -> R<()>;
}
impl<C: StreamCipher + Send> Counter for C {
    fn apply(&mut self, input: InOutBuf<'_, '_, u8>) -> R<()> {
        self.try_apply_keystream_inout(input)
            .map_err(|_| "ERR_CRYPTO_INVALID_STATE: CTR counter exhausted".into())
    }
}
fn counter(name: &str, key: &[u8], iv: &[u8], bits: u64) -> R<Box<dyn Counter>> {
    macro_rules! make {
        ($a:ty) => {
            match bits {
                32 => Box::new(ctr::Ctr32BE::<$a>::new_from_slices(key, iv).map_err(|_| invalid())?),
                64 => Box::new(ctr::Ctr64BE::<$a>::new_from_slices(key, iv).map_err(|_| invalid())?),
                128 => Box::new(ctr::Ctr128BE::<$a>::new_from_slices(key, iv).map_err(|_| invalid())?),
                _ => return Err(invalid()),
            }
        };
    }
    Ok(match name {
        "aes-128-ctr" => make!(Aes128),
        "aes-192-ctr" => make!(Aes192),
        "aes-256-ctr" => make!(Aes256),
        _ => return Err(invalid()),
    })
}
// PKCS#7 validation scans the entire final block using subtle masks. The block
// cipher itself remains unauthenticated; callers must authenticate CBC data.
fn unpad(last: &[u8]) -> R<usize> {
    let width = last.len();
    if !matches!(width, 8 | 16) {
        return Err(invalid());
    }
    let n = last[width - 1];
    let mut valid = !n.ct_eq(&0) & !(width as u8).ct_lt(&n);
    for i in 1..=width as u8 {
        let required = !n.ct_lt(&i);
        valid &= !required | last[width - i as usize].ct_eq(&n);
    }
    if bool::from(valid) {
        Ok(width - n as usize)
    } else {
        Err("ERR_OSSL_BAD_DECRYPT: invalid padding".into())
    }
}
struct Cbc {
    width: usize,
    engine: Box<dyn BlockMode>,
    tail: Zeroizing<[u8; 32]>,
    len: usize,
    encrypt: bool,
    padding: bool,
    started: bool,
}
impl Cbc {
    fn update(&mut self, a: &[u8], m: &BinaryMetrics) -> R<Vec<u8>> {
        if a.is_empty() {
            return Ok(Vec::new());
        }
        self.started = true;
        let total = self.len + a.len();
        let n = if !self.encrypt && self.padding {
            total.saturating_sub(1) / self.width * self.width
        } else {
            total / self.width * self.width
        };
        let mut out = vec![0; n];
        // Only the boundary block must be assembled. Full aligned chunks are fed
        // borrowed directly into disjoint Rust output memory via InOutBuf.
        let mut used = 0;
        let mut written = 0;
        if self.len > 0 && n > 0 {
            let first = (self.len + self.width - 1) / self.width * self.width;
            let first = first.min(n);
            let take = self.len.min(first);
            out[..take].copy_from_slice(&self.tail[..take]);
            let from_input = first - take;
            out[take..first].copy_from_slice(&a[..from_input]);
            m.crypto_input_copied
                .fetch_add(first as u64, Ordering::Relaxed);
            self.engine.process(InOutBuf::from(&mut out[..first]));
            self.tail.copy_within(take..self.len, 0);
            self.len -= take;
            used = from_input;
            written = first;
        }
        let remaining = n - written;
        if remaining > 0 {
            debug_assert_eq!(self.len, 0);
            self.engine.process(
                InOutBuf::new(&a[used..used + remaining], &mut out[written..])
                    .map_err(|_| invalid())?,
            );
            m.crypto_cipher_direct
                .fetch_add(remaining as u64, Ordering::Relaxed);
            used += remaining;
        }
        let rest = &a[used..];
        self.tail[self.len..self.len + rest.len()].copy_from_slice(rest);
        self.len += rest.len();
        m.crypto_input_copied
            .fetch_add(rest.len() as u64, Ordering::Relaxed);
        Ok(out)
    }
    fn finish(mut self) -> R<Vec<u8>> {
        if !self.padding {
            return if self.len == 0 {
                Ok(Vec::new())
            } else {
                Err("ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH: incomplete block".into())
            };
        }
        if self.encrypt {
            if self.len >= self.width {
                return Err(invalid());
            }
            if self.width == 8 {
                Pkcs7::pad(GenericArray::<u8,cipher::typenum::U8>::from_mut_slice(&mut self.tail[..8]),self.len);
            } else {
                Pkcs7::pad(GenericArray::<u8,U16>::from_mut_slice(&mut self.tail[..self.width]),self.len);
            }
            self.engine.process(InOutBuf::from(&mut self.tail[..self.width]));
            Ok(self.tail[..self.width].to_vec())
        } else {
            if self.len != self.width {
                return Err("ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH: incomplete block".into());
            }
            self.engine.process(InOutBuf::from(&mut self.tail[..self.width]));
            let n = unpad(&self.tail[..self.width])?;
            Ok(self.tail[..n].to_vec())
        }
    }
}
fn aead_algorithm(name: &str) -> R<&'static aead::Algorithm> {
    match name {
        "aes-128-gcm" => Ok(&aead::AES_128_GCM),
        "aes-256-gcm" => Ok(&aead::AES_256_GCM),
        "chacha20-poly1305" => Ok(&aead::CHACHA20_POLY1305),
        _ => Err(invalid()),
    }
}
fn nonce(iv: &[u8]) -> R<aead::Nonce> {
    aead::Nonce::try_assume_unique_for_key(iv)
        .map_err(|_| "ERR_CRYPTO_INVALID_IV: AEAD requires 12 byte nonce".into())
}
enum AeadKey {
    Gcm(Zeroizing<Vec<u8>>),
    ChaCha(aead::LessSafeKey),
}
struct AeadState {
    key: AeadKey,
    iv: Vec<u8>,
    aad: Zeroizing<Vec<u8>>,
    data: Zeroizing<Vec<u8>>,
    tag: Option<Vec<u8>>,
    encrypt: bool,
    started: bool,
}
fn append(
    v: &mut Zeroizing<Vec<u8>>,
    a: &[u8],
    limit: usize,
    budget: usize,
    extra: usize,
    m: &BinaryMetrics,
) -> R<()> {
    let len = v
        .len()
        .checked_add(a.len())
        .ok_or("ENOBUFS: cipher buffer")?;
    if len > limit || len + extra > budget {
        return Err("ENOBUFS: cipher buffer budget".into());
    }
    if len + extra > v.capacity() {
        let capacity = (len + extra)
            .max(v.capacity().saturating_mul(2))
            .min(limit + extra)
            .min(budget);
        let mut next = Zeroizing::new(Vec::new());
        next.try_reserve_exact(capacity)
            .map_err(|_| "ENOBUFS: cipher allocation")?;
        if next.capacity() > budget {
            return Err("ENOBUFS: cipher allocation budget".into());
        }
        next.extend_from_slice(v);
        m.crypto_input_copied
            .fetch_add(v.len() as u64, Ordering::Relaxed);
        *v = next;
    }
    v.extend_from_slice(a);
    m.crypto_input_copied
        .fetch_add(a.len() as u64, Ordering::Relaxed);
    Ok(())
}
impl AeadState {
    fn finish(mut self, m: &BinaryMetrics, tag_len: usize) -> R<Vec<u8>> {
        let len = self.data.len();
        let tag = if self.encrypt {
            None
        } else {
            Some(self.tag.as_deref().ok_or_else(auth)?)
        };
        // Buffer until the native provider has authenticated the entire message.
        match self.key {
            AeadKey::Gcm(key) => {
                let out = gcm::apply(&key, &self.iv, &self.aad, &mut self.data, tag, tag_len)?;
                self.data.extend_from_slice(&out);
            }
            AeadKey::ChaCha(key) => {
                let n = nonce(&self.iv)?;
                let aad = aead::Aad::from(&*self.aad);
                if let Some(tag) = tag {
                    let tag = aead::Tag::try_from(tag).map_err(|_| auth())?;
                    key.open_in_place_separate_tag(n, aad, tag, &mut self.data, 0..)
                        .map_err(|_| auth())?;
                } else {
                    let tag = key
                        .seal_in_place_separate_tag(n, aad, &mut self.data)
                        .map_err(|_| auth())?;
                    self.data.extend_from_slice(tag.as_ref());
                }
            }
        }
        m.crypto_inplace_bytes
            .fetch_add(len as u64, Ordering::Relaxed);
        Ok(std::mem::take(&mut *self.data))
    }
}
// XTS is a single storage data unit per cipher. Calling final without a
// successful update is an error, including after a rejected short input.
struct Xts {
    key: Zeroizing<Vec<u8>>,
    tweak: [u8; 16],
    encrypt: bool,
    used: bool,
}
impl Xts {
    fn update(&mut self, input: &[u8]) -> R<Vec<u8>> {
        use aes::cipher::KeyInit;
        if self.used || !(16..=MAX_BINARY).contains(&input.len()) {
            return Err(invalid());
        }
        let mut data = input.to_vec();
        let (a, b) = self.key.split_at(self.key.len() / 2);
        macro_rules! transform {
            ($aes:ty) => {{
                let mode = xts_mode::Xts128::new(
                    <$aes>::new_from_slice(a).map_err(|_| invalid())?,
                    <$aes>::new_from_slice(b).map_err(|_| invalid())?,
                );
                if self.encrypt {
                    mode.encrypt_sector(&mut data, self.tweak);
                } else {
                    mode.decrypt_sector(&mut data, self.tweak);
                }
            }};
        }
        match a.len() {
            16 => transform!(Aes128),
            32 => transform!(Aes256),
            _ => return Err(invalid()),
        }
        self.used = true;
        Ok(data)
    }
}
enum State {
    #[cfg(target_os="linux")]
    Wrap(key_wrap::KeyWrap),
    Xts(Xts),
    Cbc(Cbc),
    Ctr(Box<dyn Counter>),
    Aead(AeadState),
}
impl State {
    fn new(name: &str, key: &[u8], iv: &[u8], encrypt: bool) -> R<Self> {
        if !CIPHERS.contains(&name) {
            #[cfg(target_os="linux")]
            if name.ends_with("-wrap") {
                return key_wrap::KeyWrap::open(name,key,iv,encrypt).map(Self::Wrap);
            } else if !matches!(name, "aes-128-ecb" | "aes-192-ecb" | "aes-256-ecb" | "des-ede3-cbc") {
                return Err("ENOTSUP: cipher algorithm".into());
            }
            #[cfg(not(target_os="linux"))]
            return Err("ENOTSUP: cipher algorithm".into());
        }
        if name.ends_with("-xts") {
            let len = if name == "aes-128-xts" { 32 } else { 64 };
            if key.len() != len || bool::from(key[..len / 2].ct_eq(&key[len / 2..])) {
                return Err("ERR_CRYPTO_INVALID_KEYLEN: invalid or duplicate XTS keys".into());
            }
            return Ok(Self::Xts(Xts {
                key: Zeroizing::new(key.to_vec()),
                tweak: iv.try_into().map_err(|_| invalid())?,
                encrypt,
                used: false,
            }));
        }
        if name.ends_with("-cbc") || name.ends_with("-ecb") {
            return Ok(Self::Cbc(Cbc {
                width: if name=="des-ede3-cbc" {8} else {16},
                engine: block_mode(name, key, iv, encrypt)?,
                tail: Zeroizing::new([0; 32]),
                len: 0,
                encrypt,
                padding: true,
                started: false,
            }));
        }
        if name.ends_with("-ctr") {
            return Ok(Self::Ctr(counter(name, key, iv, 128)?));
        }
        let key = if name.ends_with("-gcm") {
            if !gcm::valid_iv(iv.len()) {
                return Err("ERR_CRYPTO_INVALID_IV: unsupported GCM nonce length".into());
            }
            if format!("aes-{}-gcm", key.len() * 8) != name {
                return Err("ERR_CRYPTO_INVALID_KEYLEN: invalid key length".into());
            }
            AeadKey::Gcm(Zeroizing::new(key.to_vec()))
        } else {
            nonce(iv)?;
            let k = aead::UnboundKey::new(aead_algorithm(name)?, key).map_err(|_| invalid())?;
            AeadKey::ChaCha(aead::LessSafeKey::new(k))
        };
        Ok(Self::Aead(AeadState {
            key,
            iv: iv.to_vec(),
            aad: Zeroizing::new(Vec::new()),
            data: Zeroizing::new(Vec::new()),
            tag: None,
            encrypt,
            started: false,
        }))
    }
    fn buffered(&self) -> usize {
        match self {
            Self::Aead(s) => s.data.capacity() + s.aad.capacity(),
            _ => 0,
        }
    }
}
pub(super) struct CipherTable {
    states: HashMap<u64, State>,
    bytes: usize,
    metrics: Arc<BinaryMetrics>,
}
impl CipherTable {
    pub fn new(metrics: Arc<BinaryMetrics>) -> Self {
        Self {
            states: HashMap::new(),
            bytes: 0,
            metrics,
        }
    }
    fn observe(&self) {
        self.metrics
            .crypto_cipher_buffered
            .store(self.bytes, Ordering::Relaxed);
        self.metrics
            .crypto_cipher_buffered_peak
            .fetch_max(self.bytes, Ordering::Relaxed);
    }
    pub fn insert(&mut self, id: u64, name: &str, key: &[u8], iv: &[u8], enc: bool) -> TaskResult {
        if self.states.len() >= MAX_STATES {
            return Err("ENOBUFS: cipher state budget".into());
        }
        let s = State::new(name, key, iv, enc)?;
        self.states.insert(id, s);
        self.metrics
            .active_crypto_states
            .fetch_add(1, Ordering::Relaxed);
        empty(json!(id))
    }
    fn remove(&mut self, id: u64) -> Option<State> {
        let s = self.states.remove(&id)?;
        self.bytes -= s.buffered();
        self.observe();
        self.metrics
            .active_crypto_states
            .fetch_sub(1, Ordering::Relaxed);
        Some(s)
    }
    pub fn execute(&mut self, op: &str, args: &Value, a: &[u8]) -> TaskResult {
        let id = args[0].as_u64().ok_or_else(invalid)?;
        if op == "cipher.drop" {
            self.remove(id);
            return empty(Value::Null);
        }
        if op == "cipher.final" {
            return body(match self.remove(id).ok_or_else(invalid)? {
                #[cfg(target_os="linux")]
                State::Wrap(s) => s.finish()?,
                State::Cbc(s) => s.finish()?,
                State::Xts(s) if !s.used => {
                    return Err("ERR_CRYPTO_INVALID_STATE: Unsupported state".into())
                }
                State::Xts(_) | State::Ctr(_) => Vec::new(),
                State::Aead(s) => {
                    s.finish(&self.metrics, args[1].as_u64().unwrap_or(16) as usize)?
                }
            });
        }
        // Fail closed on operation failure, including budget or counter exhaustion.
        let s = self.states.get_mut(&id).ok_or_else(invalid)?;
        let old = s.buffered();
        let allowed = MAX_BUFFERED - (self.bytes - old);
        let result = (|| match (op, s) {
            #[cfg(target_os="linux")]
            ("cipher.update", State::Wrap(s)) => body(s.update(a)?),
            #[cfg(target_os="linux")]
            ("cipher.padding", State::Wrap(_)) => Err(invalid()),
            ("cipher.update", State::Xts(s)) => body(s.update(a)?),
            ("cipher.update", State::Cbc(s)) => body(s.update(a, &self.metrics)?),
            ("cipher.update", State::Ctr(s)) => {
                let mut out = vec![0; a.len()];
                s.apply(InOutBuf::new(a, &mut out).map_err(|_| invalid())?)?;
                self.metrics
                    .crypto_cipher_direct
                    .fetch_add(a.len() as u64, Ordering::Relaxed);
                body(out)
            }
            ("cipher.update", State::Aead(s)) => {
                if !a.is_empty() {
                    s.started = true;
                    append(
                        &mut s.data,
                        a,
                        MAX_MESSAGE,
                        allowed - s.aad.capacity(),
                        16,
                        &self.metrics,
                    )?
                }
                body(Vec::new())
            }
            ("cipher.aad", State::Aead(s)) if !s.started => {
                append(
                    &mut s.aad,
                    a,
                    MAX_AAD,
                    allowed - s.data.capacity(),
                    0,
                    &self.metrics,
                )?;
                empty(Value::Null)
            }
            ("cipher.tag", State::Aead(s)) if !s.encrypt && s.tag.is_none() => {
                if !(12..=16).contains(&a.len()) {
                    return Err(auth());
                }
                s.tag = Some(a.to_vec());
                empty(Value::Null)
            }
            ("cipher.padding", State::Cbc(s)) if !s.started => {
                s.padding = args[1].as_bool().ok_or_else(invalid)?;
                empty(Value::Null)
            }
            ("cipher.padding", State::Ctr(_) | State::Aead(_) | State::Xts(_)) => {
                empty(Value::Null)
            }
            _ => Err(invalid()),
        })();
        self.bytes = self.bytes - old + self.states.get(&id).map_or(0, State::buffered);
        self.observe();
        if result.is_err() {
            self.remove(id);
        }
        result
    }
}
impl Drop for CipherTable {
    fn drop(&mut self) {
        self.metrics
            .active_crypto_states
            .fetch_sub(self.states.len(), Ordering::Relaxed);
        self.metrics
            .crypto_cipher_buffered
            .store(0, Ordering::Relaxed);
    }
}
// One-shot WebCrypto computation: caller already transferred exactly one
// owned input snapshot. Mutate that same Vec and return it to JS ownership.
pub(super) fn owned(
    op: &str,
    key: &[u8],
    mut input: Zeroizing<Vec<u8>>,
    msg: usize,
    iv_len: usize,
    m: &BinaryMetrics,
    args: &Value,
) -> TaskResult {
    if msg + iv_len > input.len() {
        return Err(invalid());
    }
    let encrypt = op.ends_with(".encrypt");
    let mode = op.split('.').next().ok_or_else(invalid)?;
    let is_aead = matches!(mode, "aes-gcm" | "aes-ocb" | "chacha20-poly1305");
    if is_aead {
        if encrypt && msg > MAX_MESSAGE {
            return Err("ERR_OUT_OF_RANGE: AEAD output budget".into());
        }
        if input.len() - msg - iv_len > MAX_AAD {
            return Err("ERR_OUT_OF_RANGE: AEAD AAD budget".into());
        }
    } else if input.len() != msg + iv_len {
        return Err(invalid());
    }

    let name = if mode == "chacha20-poly1305" {
        mode.to_owned()
    } else {
        format!(
            "aes-{}-{}",
            key.len() * 8,
            mode.strip_prefix("aes-").ok_or_else(invalid)?
        )
    };
    let iv = &input[msg..msg + iv_len];
    let tag_len = args[0].as_u64().unwrap_or(16) as usize;
    if mode == "aes-ocb" || (mode == "aes-gcm" && (iv_len != 12 || key.len() == 24 || tag_len != 16)) {
        if !(12..=16).contains(&tag_len) {
            return Err(auth());
        }
        let (data, rest) = input.split_at_mut(msg);
        let (iv, aad) = rest.split_at(iv_len);
        let len = if encrypt {
            msg
        } else {
            msg.checked_sub(tag_len).ok_or_else(auth)?
        };
        let (data, tag) = data.split_at_mut(len);
        let tag = (!encrypt).then_some(&*tag);
        let output = match mode {
            #[cfg(target_os = "linux")]
            "aes-ocb" => gcm::ocb(key, iv, aad, data, tag, tag_len)?,
            "aes-gcm" => gcm::apply(key, iv, aad, data, tag, tag_len)?,
            _ => return Err("ENOTSUP: authenticated cipher".into()),
        };
        input[len..].zeroize();
        input.truncate(len);
        input.extend_from_slice(&output);
    } else if is_aead {
        let k = aead::LessSafeKey::new(
            aead::UnboundKey::new(aead_algorithm(&name)?, key).map_err(|_| invalid())?,
        );
        let n = nonce(iv)?;
        let (data, rest) = input.split_at_mut(msg);
        let aad = aead::Aad::from(&rest[iv_len..]);
        let valid_len = if encrypt {
            let tag = k
                .seal_in_place_separate_tag(n, aad, data)
                .map_err(|_| auth())?;
            input[msg..].zeroize();
            input.truncate(msg);
            input.extend_from_slice(tag.as_ref());
            msg + 16
        } else {
            k.open_in_place(n, aad, data).map_err(|_| auth())?.len()
        };
        if !encrypt {
            input[valid_len..].zeroize();
            input.truncate(valid_len)
        }
    } else {
        if mode == "aes-ctr" {
            let mut c = counter(&name, key, iv, args[0].as_u64().unwrap_or(128))?;
            input[msg..].zeroize();
            input.truncate(msg);
            c.apply(InOutBuf::from(input.as_mut_slice()))?
        } else if mode == "aes-cbc" {
            let mut c = block_mode(&name, key, iv, encrypt)?;
            input[msg..].zeroize();
            input.truncate(msg);
            if encrypt {
                let next = (msg / 16 + 1) * 16;
                input.resize(next, 0);
                let block = GenericArray::<u8, U16>::from_mut_slice(&mut input[next - 16..]);
                Pkcs7::pad(block, msg % 16);
            } else if msg == 0 || msg % 16 != 0 {
                return Err(invalid());
            }
            c.process(InOutBuf::from(input.as_mut_slice()));
            if !encrypt {
                let len = msg - 16 + unpad(&input[msg - 16..])?;
                input[len..].zeroize();
                input.truncate(len)
            }
        } else {
            return Err(invalid());
        }
    }
    m.crypto_inplace_bytes
        .fetch_add(msg as u64, Ordering::Relaxed);
    body(std::mem::take(&mut *input))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cipher_capacity_and_fail_closed() {
        let m = Arc::new(BinaryMetrics::default());
        let mut t = CipherTable::new(m.clone());
        let key = [0u8; 32];
        let iv = [0u8; 12];
        let a = vec![0; MAX_MESSAGE];
        for i in 1..=4 {
            t.insert(i, "aes-256-gcm", &key, &iv, true).unwrap();
            t.execute("cipher.update", &json!([i]), &a).unwrap();
        }
        assert_eq!(
            m.crypto_cipher_buffered.load(Ordering::Relaxed),
            MAX_BUFFERED
        );
        t.insert(5, "aes-256-gcm", &key, &iv, true).unwrap();
        assert!(t.execute("cipher.update", &json!([5]), &[1]).is_err());
        assert!(t.execute("cipher.final", &json!([5]), &[]).is_err());
        assert_eq!(m.active_crypto_states.load(Ordering::Relaxed), 4);
        drop(t);
        assert_eq!(m.crypto_cipher_buffered.load(Ordering::Relaxed), 0);
        assert_eq!(m.active_crypto_states.load(Ordering::Relaxed), 0);
    }
    #[test]
    fn owned_aead_output_budget_rejects_before_delivery() {
        let m = BinaryMetrics::default();
        let k = [0u8; 32];
        let msg = MAX_BINARY - 12;
        // Input is within the native task limit; GCM tag would make output
        // exceed the binary read contract. Reject instead of retaining an unread result.
        let input = Zeroizing::new(vec![0; MAX_BINARY]);
        assert!(owned("aes-gcm.encrypt", &k, input, msg, 12, &m, &Value::Null).is_err());
        assert_eq!(m.crypto_inplace_bytes.load(Ordering::Relaxed), 0);
    }
    #[test]
    fn cbc_arbitrary_fragmentation_matches_in_place() {
        let m = BinaryMetrics::default();
        let k = [9u8; 32];
        let iv = [1u8; 16];
        for size in [0, 1, 15, 16, 17, 31, 32, 33, 63, 64, 65, 113, 257] {
            let data = (0..size).map(|i| i as u8).collect::<Vec<_>>();
            let mut owned_input = Zeroizing::new(data.clone());
            owned_input.extend_from_slice(&iv);
            let expected = owned(
                "aes-cbc.encrypt",
                &k,
                owned_input,
                data.len(),
                16,
                &m,
                &Value::Null,
            )
            .unwrap()
            .bytes
            .unwrap();
            for chunk in [1, 2, 7, 15, 16, 17, 31, 32, 33, 65] {
                let mut enc = match State::new("aes-256-cbc", &k, &iv, true).unwrap() {
                    State::Cbc(s) => s,
                    _ => unreachable!(),
                };
                let mut encrypted = Vec::new();
                for a in data.chunks(chunk) {
                    encrypted.extend(enc.update(a, &m).unwrap())
                }
                encrypted.extend(enc.finish().unwrap());
                assert_eq!(encrypted, expected);
                let mut dec = match State::new("aes-256-cbc", &k, &iv, false).unwrap() {
                    State::Cbc(s) => s,
                    _ => unreachable!(),
                };
                let mut out = Vec::new();
                for a in encrypted.chunks(chunk) {
                    out.extend(dec.update(a, &m).unwrap())
                }
                out.extend(dec.finish().unwrap());
                assert_eq!(out, data)
            }
        }
    }
}
