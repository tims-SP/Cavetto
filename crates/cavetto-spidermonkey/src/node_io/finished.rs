//! Spec: docs/specs/node-compat.md
//! rustls does not retain the public Finished values on CommonState. Use its
//! provider interface to observe only Handshake messages within a single
//! handshake. rustls still performs all cryptography and verification. The
//! caller publishes the two values only after a successful handshake.
use base64::{engine::general_purpose::STANDARD, Engine};
use rustls::{
    crypto::{cipher::*, CryptoProvider},
    CipherSuiteCommon, ConnectionTrafficSecrets, ContentType, Error, SupportedCipherSuite as Suite,
    Tls12CipherSuite, Tls13CipherSuite,
};
use serde_json::{json, Value};
use std::{cell::RefCell, future::Future, sync::OnceLock};

#[derive(Default)]
struct Direction {
    header: [u8; 4],
    used: usize,
    remaining: usize,
    finished: Option<Vec<u8>>,
}

impl Direction {
    fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.remaining == 0 {
                if self.finished.is_some() {
                    return;
                }
                let n = (4 - self.used).min(bytes.len());
                self.header[self.used..self.used + n].copy_from_slice(&bytes[..n]);
                self.used += n;
                bytes = &bytes[n..];
                if self.used != 4 {
                    return;
                }
                self.used = 0;
                let [kind, a, b, c] = self.header;
                self.remaining = u32::from_be_bytes([0, a, b, c]) as usize;
                // TLS 1.2 verify_data is 12 bytes. TLS 1.3 uses SHA256 or SHA384.
                if kind == 20 && matches!(self.remaining, 12 | 32 | 48) {
                    self.finished = Some(Vec::with_capacity(self.remaining));
                }
            }
            let n = self.remaining.min(bytes.len());
            if let Some(data) = self.finished.as_mut() {
                data.extend_from_slice(&bytes[..n]);
            }
            self.remaining -= n;
            bytes = &bytes[n..];
        }
    }
    fn publish(&self, info: &mut Value, name: &str) {
        if self.remaining != 0 {
            return;
        }
        if let Some(data) = &self.finished {
            info[name] = json!(STANDARD.encode(data));
        }
    }
}

#[derive(Default)]
pub(crate) struct Finished {
    local: Direction,
    peer: Direction,
}

tokio::task_local! {static CURRENT:RefCell<Finished>;}

pub(crate) async fn scope<F: Future>(f: F) -> F::Output {
    CURRENT.scope(RefCell::new(Finished::default()), f).await
}
pub(crate) async fn measure<F: Future>(f: F) -> (F::Output, Finished) {
    scope(async move {
        let result = f.await;
        (result, CURRENT.with(|v| v.take()))
    })
    .await
}
pub(crate) fn describe(info: &mut Value) {
    let _ = CURRENT.try_with(|v| v.take().publish(info));
}
impl Finished {
    pub(crate) fn publish(self, info: &mut Value) {
        self.local.publish(info, "finished");
        self.peer.publish(info, "peerFinished");
    }
}

struct Sending(Box<dyn MessageEncrypter>);
impl MessageEncrypter for Sending {
    fn encrypt(
        &mut self,
        msg: OutboundPlainMessage<'_>,
        seq: u64,
    ) -> Result<OutboundOpaqueMessage, Error> {
        if msg.typ == ContentType::Handshake {
            let _ = CURRENT.try_with(|v| v.borrow_mut().local.feed(&msg.payload.to_vec()));
        }
        self.0.encrypt(msg, seq)
    }
    fn encrypted_payload_len(&self, len: usize) -> usize {
        self.0.encrypted_payload_len(len)
    }
}
struct Receiving(Box<dyn MessageDecrypter>);
impl MessageDecrypter for Receiving {
    fn decrypt<'a>(
        &mut self,
        msg: InboundOpaqueMessage<'a>,
        seq: u64,
    ) -> Result<InboundPlainMessage<'a>, Error> {
        let msg = self.0.decrypt(msg, seq)?;
        if msg.typ == ContentType::Handshake {
            super::client_tickets::handshake(msg.payload);
            let _ = CURRENT.try_with(|v| v.borrow_mut().peer.feed(msg.payload));
        }
        Ok(msg)
    }
}

// Forward each operation to the exact selected backend. No keys are retained
// here. This adapter does not enable key export or change the provider's policy.
struct V13(&'static dyn Tls13AeadAlgorithm);
impl Tls13AeadAlgorithm for V13 {
    fn encrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageEncrypter> {
        Box::new(Sending(self.0.encrypter(key, iv)))
    }
    fn decrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageDecrypter> {
        Box::new(Receiving(self.0.decrypter(key, iv)))
    }
    fn key_len(&self) -> usize {
        self.0.key_len()
    }
    fn fips(&self) -> bool {
        self.0.fips()
    }
    fn extract_keys(
        &self,
        key: AeadKey,
        iv: Iv,
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        self.0.extract_keys(key, iv)
    }
}
struct V12(&'static dyn Tls12AeadAlgorithm);
impl Tls12AeadAlgorithm for V12 {
    fn encrypter(&self, key: AeadKey, iv: &[u8], extra: &[u8]) -> Box<dyn MessageEncrypter> {
        Box::new(Sending(self.0.encrypter(key, iv, extra)))
    }
    fn decrypter(&self, key: AeadKey, iv: &[u8]) -> Box<dyn MessageDecrypter> {
        Box::new(Receiving(self.0.decrypter(key, iv)))
    }
    fn key_block_shape(&self) -> KeyBlockShape {
        self.0.key_block_shape()
    }
    fn fips(&self) -> bool {
        self.0.fips()
    }
    fn extract_keys(
        &self,
        key: AeadKey,
        iv: &[u8],
        explicit: &[u8],
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        self.0.extract_keys(key, iv, explicit)
    }
}

fn common(c: &CipherSuiteCommon) -> CipherSuiteCommon {
    CipherSuiteCommon {
        suite: c.suite,
        hash_provider: c.hash_provider,
        confidentiality_limit: c.confidentiality_limit,
    }
}
enum Algorithm {
    Tls12(V12),
    Tls13(V13),
}
enum Wrapped {
    Tls12(Tls12CipherSuite),
    Tls13(Tls13CipherSuite),
}

pub(crate) fn provider() -> CryptoProvider {
    // The compiled-in provider is fixed. Allocate static algorithm descriptors
    // once, in the same order. These never contain connection state.
    static ALGORITHMS: OnceLock<Vec<Algorithm>> = OnceLock::new();
    static SUITES: OnceLock<Vec<Wrapped>> = OnceLock::new();
    let mut p = crate::node_crypto::tls_provider();
    let algorithms = ALGORITHMS.get_or_init(|| {
        p.cipher_suites
            .iter()
            .map(|s| match s {
                Suite::Tls12(s) => Algorithm::Tls12(V12(s.aead_alg)),
                Suite::Tls13(s) => Algorithm::Tls13(V13(s.aead_alg)),
            })
            .collect()
    });
    let suites = SUITES.get_or_init(|| {
        p.cipher_suites
            .iter()
            .zip(algorithms)
            .map(|pair| match pair {
                (Suite::Tls12(s), Algorithm::Tls12(alg)) => Wrapped::Tls12(Tls12CipherSuite {
                    common: common(&s.common),
                    prf_provider: s.prf_provider,
                    kx: s.kx,
                    sign: s.sign,
                    aead_alg: alg,
                }),
                (Suite::Tls13(s), Algorithm::Tls13(alg)) => Wrapped::Tls13(Tls13CipherSuite {
                    common: common(&s.common),
                    hkdf_provider: s.hkdf_provider,
                    quic: s.quic,
                    aead_alg: alg,
                }),
                _ => unreachable!("compiled-in rustls provider changed"),
            })
            .collect()
    });
    p.cipher_suites = suites
        .iter()
        .map(|s| match s {
            Wrapped::Tls12(s) => Suite::Tls12(s),
            Wrapped::Tls13(s) => Suite::Tls13(s),
        })
        .collect();
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shares_provider_contract() {
        let wrapped = provider();
        let base = crate::node_crypto::tls_provider();
        assert_eq!(wrapped.cipher_suites, base.cipher_suites);
        assert_eq!(wrapped.fips(), base.fips());
    }
    #[test]
    fn fragmented_and_coalesced_messages() {
        let mut d = Direction::default();
        let mut info = json!({});
        d.feed(&[11, 0, 0, 3, 21]);
        d.feed(&[1, 2, 20, 0]);
        d.feed(&[0, 12, 1, 2]);
        d.publish(&mut info, "value");
        assert!(info["value"].is_null());
        d.feed(&[3; 10]);
        d.feed(&[20, 0, 0, 12]);
        d.publish(&mut info, "value");
        assert_eq!(
            STANDARD
                .decode(info["value"].as_str().unwrap())
                .unwrap()
                .len(),
            12
        );
    }
}
