//! Stateful finite-field DH for node:crypto. The JS object owns an opaque handle.
//! RustCrypto handles primality checks and secret exponentiation.
use super::{body, empty, fill, primes, CryptoTable, TaskResult};
use crypto_bigint::{BoxedUint, Resize};
use crypto_primes::{is_prime, Flavor};
use serde_json::{json, Value};
use std::sync::{atomic::Ordering, OnceLock};
use zeroize::Zeroizing;

const INVALID: &str = "ERR_CRYPTO_OPERATION_FAILED: Invalid DH parameters";
const SMALL: &str = "ERR_OSSL_DH_MODULUS_TOO_SMALL: modulus too small";
const LARGE: &str = "ERR_OSSL_DH_MODULUS_TOO_LARGE: modulus too large";
const BAD_GENERATOR: &str = "ERR_OSSL_DH_BAD_GENERATOR: bad generator";
const FAILED: &str = "ERR_CRYPTO_OPERATION_FAILED: Failed to compute shared secret";
const MAX_BYTES: usize = 10_000 / 8;

fn groups() -> &'static [(&'static str, BoxedUint)] {
    static GROUPS: OnceLock<Vec<(&str, BoxedUint)>> = OnceLock::new();
    GROUPS.get_or_init(|| {
        include_str!("modp.txt")
            .lines()
            .filter_map(|line| {
                let (name, hex) = line.split_once(' ')?;
                Some((
                    name,
                    BoxedUint::from_be_hex(hex, (hex.len() * 4) as u32).into_option()?,
                ))
            })
            .collect()
    })
}

fn normalized(input: &[u8]) -> &[u8] {
    &input[input.iter().position(|b| *b != 0).unwrap_or(input.len())..]
}

pub(super) struct Exchange {
    prime: BoxedUint,
    generator: BoxedUint,
    flags: u32,
    public: Option<Vec<u8>>,
    private: Option<Zeroizing<BoxedUint>>,
}

impl Exchange {
    fn new(args: &Value, p: &[u8], g: &[u8]) -> Result<Self, String> {
        let g = normalized(g);
        if g.len() > MAX_BYTES || g.is_empty() || (g.len() == 1 && g[0] < 2) {
            return Err(BAD_GENERATOR.into());
        }
        let generator = BoxedUint::from_be_slice_vartime(g);
        let (prime, known) = if let Some(name) = args[0].as_str() {
            let (_, p) = groups()
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .ok_or("ERR_CRYPTO_UNKNOWN_DH_GROUP: Unknown DH group")?;
            (p.clone(), true)
        } else if let Some(bits) = args[0].as_i64() {
            if bits < 512 {
                return Err(SMALL.into());
            }
            if bits > 10_000 {
                return Err(LARGE.into());
            }
            let raw = primes::generate(&json!([bits, true, false]), &[], &[])?
                .bytes
                .ok_or(INVALID)?;
            (BoxedUint::from_be_slice_vartime(&raw), true)
        } else {
            let raw = normalized(p);
            if raw.len() > MAX_BYTES {
                return Err(LARGE.into());
            }
            let p = if raw.is_empty() {
                BoxedUint::zero()
            } else {
                BoxedUint::from_be_slice_vartime(raw)
            };
            let known = groups().iter().any(|(_, canonical)| canonical == &p);
            (p, known)
        };
        if prime.bit_width_vartime() >= 512 && generator >= prime {
            return Err(BAD_GENERATOR.into());
        }
        // Node exposes DH_check flags even when a parameter set cannot be used.
        let mut flags = if prime.bit_width_vartime() < 512 {
            128
        } else {
            0
        };
        if prime <= BoxedUint::one() || generator >= prime.wrapping_sub(BoxedUint::one()) {
            flags |= 8
        }
        if !known {
            if prime == BoxedUint::from(2u8) {
                flags |= 3;
            } else if !is_prime(Flavor::Any, &prime) {
                flags |= 1
            } else if !is_prime(Flavor::Safe, &prime) {
                flags |= 2
            }
        }
        Ok(Self {
            prime,
            generator,
            flags,
            private: None,
            public: None,
        })
    }

    // Reserve space for both key halves up front, including word padding.
    fn weight(&self) -> usize {
        self.prime.bits_precision() as usize / 8 * 3 + self.generator.bits_precision() as usize / 8
    }
    fn width(&self) -> usize {
        self.prime.bit_width_vartime().div_ceil(8) as usize
    }

    fn check(&self) -> Result<(), String> {
        if self.flags & 128 != 0 {
            return Err(SMALL.into());
        }
        if self.flags != 0 {
            return Err(INVALID.into());
        }
        Ok(())
    }

    fn generate(&mut self) -> TaskResult {
        self.check()?;
        if self.private.is_none() {
            // Fixed-width random exponents, rounded up beyond the RFC 7919
            // short-exponent recommendations for each supported modulus size.
            let len = match self.prime.bit_width_vartime() {
                0..=2048 => 32,
                2049..=3072 => 40,
                3073..=4096 => 48,
                4097..=6144 => 56,
                _ => 64,
            };
            let mut bytes = Zeroizing::new(vec![0; len]);
            fill(&mut bytes)?;
            bytes[0] |= 0x80;
            self.private = Some(Zeroizing::new(
                BoxedUint::from_be_slice(&bytes, (len * 8) as u32).map_err(|_| INVALID)?,
            ));
        }
        let private = self.private.as_ref().ok_or(INVALID)?;
        let modulus = self.prime.as_odd_vartime().ok_or(INVALID)?;
        let public = self
            .generator
            .clone()
            .try_resize(self.prime.bits_precision())
            .ok_or(INVALID)?
            .pow_mod(private, modulus)
            .to_be_bytes_trimmed_vartime()
            .into_vec();
        self.public = Some(public.clone());
        body(public)
    }

    fn compute(&self, data: &[u8]) -> TaskResult {
        self.check()?;
        let data = normalized(data);
        let large = "ERR_CRYPTO_INVALID_KEYLEN: Supplied key is too large";
        if data.len() > self.width() {
            return Err(large.into());
        }
        if data.is_empty() || (data.len() == 1 && data[0] < 2) {
            return Err("ERR_CRYPTO_INVALID_KEYLEN: Supplied key is too small".into());
        }
        let peer =
            BoxedUint::from_be_slice(data, self.prime.bits_precision()).map_err(|_| large)?;
        if peer >= self.prime.wrapping_sub(BoxedUint::one()) {
            return Err(large.into());
        }
        let private = self.private.as_ref().ok_or(FAILED)?;
        let modulus = self.prime.as_odd_vartime().ok_or(INVALID)?;
        let secret = Zeroizing::new(peer.pow_mod(private, modulus));
        let output = Zeroizing::new(secret.to_be_bytes().into_vec());
        body(output[output.len() - self.width()..].to_vec())
    }

    fn execute(&mut self, op: &str, data: &[u8]) -> TaskResult {
        const NO_PUBLIC: &str =
            "ERR_CRYPTO_INVALID_STATE: No public key - did you forget to generate one?";
        const NO_PRIVATE: &str =
            "ERR_CRYPTO_INVALID_STATE: No private key - did you forget to generate one?";
        match op {
            "dh.generate" => self.generate(),
            "dh.compute" => self.compute(data),
            "dh.prime" => body(self.prime.to_be_bytes_trimmed_vartime().into_vec()),
            "dh.generator" => body(self.generator.to_be_bytes_trimmed_vartime().into_vec()),
            "dh.public" => body(self.public.as_ref().ok_or(NO_PUBLIC)?.clone()),
            "dh.private" => body(
                self.private
                    .as_ref()
                    .ok_or(NO_PRIVATE)?
                    .to_be_bytes_trimmed_vartime()
                    .into_vec(),
            ),
            "dh.setPublic" | "dh.setPrivate" => {
                let bytes = normalized(data);
                if bytes.len() > self.width() {
                    return Err("ERR_CRYPTO_INVALID_KEYLEN: Supplied key is too large".into());
                }
                if op == "dh.setPrivate" {
                    let key = BoxedUint::from_be_slice(bytes, self.prime.bits_precision())
                        .map_err(|_| INVALID)?;
                    let key = Zeroizing::new(key);
                    if *key <= BoxedUint::one() || *key >= self.prime.wrapping_sub(BoxedUint::one())
                    {
                        return Err(INVALID.into());
                    }
                    self.private = Some(key);
                } else {
                    self.public = Some(bytes.to_vec());
                }
                empty(Value::Null)
            }
            _ => Err("EINVAL: DH operation".into()),
        }
    }
}

impl CryptoTable {
    pub(super) fn dh_operation(
        &mut self,
        op: &str,
        args: &Value,
        a: &[u8],
        b: &[u8],
    ) -> TaskResult {
        if op != "dh.new" {
            let id = args[0].as_u64().ok_or(INVALID)?;
            return self
                .dh
                .get_mut(&id)
                .ok_or("EINVAL: DH handle")?
                .execute(op, a);
        }
        let dh = Exchange::new(args, a, b)?;
        if self.keys.len() + self.asym.len() + self.dh.len() >= 16384
            || self.key_bytes + dh.weight() > 16 * 1024 * 1024
        {
            return Err("ENOBUFS: key budget".into());
        }
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or("ENOBUFS: DH identifiers")?;
        let flags = dh.flags;
        self.key_bytes += dh.weight();
        self.dh.insert(id, dh);
        self.metrics
            .active_crypto_keys
            .fetch_add(1, Ordering::Relaxed);
        empty(json!({"id":id,"verifyError":flags}))
    }
    pub(super) fn drop_dh(&mut self, id: u64) {
        if let Some(dh) = self.dh.remove(&id) {
            self.key_bytes -= dh.weight();
            self.metrics
                .active_crypto_keys
                .fetch_sub(1, Ordering::Relaxed);
        }
    }
}
