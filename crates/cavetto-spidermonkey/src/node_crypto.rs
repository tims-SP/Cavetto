//! Generation-owned cryptographic state. All primitives come from audited
//! dependencies; synchronous inputs are borrowed for the duration of JSAPI's
//! no-GC scope. No JS references or borrowed pointers cross a worker boundary.
use super::node_asymmetric::{self, AsymKey};
use super::node_binary::{BinaryMetrics, MAX_BINARY, TaskResult, body, empty};
use hmac::{Hmac, Mac};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};
use sha2::Digest;
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

#[cfg(not(target_os = "wasi"))]
pub(super) fn tls_provider() -> rustls::crypto::CryptoProvider {
    #[cfg(feature = "node-compat-aws-lc")]
    {
        rustls::crypto::aws_lc_rs::default_provider()
    }
    #[cfg(not(feature = "node-compat-aws-lc"))]
    #[expect(
        deprecated,
        reason = "ring provider is the default rustls backend unless node-compat-aws-lc is enabled; install_default is deprecated but is the process-wide provider hook"
    )]
    {
        rustls::crypto::ring::default_provider()
    }
}

trait HashState: Send {
    fn update(&mut self, input: &[u8]);
    fn finish(self: Box<Self>) -> Vec<u8>;
    fn duplicate(&self) -> Box<dyn HashState>;
}
struct DigestState<D>(D);
impl<D: Digest + Clone + Send + 'static> HashState for DigestState<D> {
    fn update(&mut self, input: &[u8]) {
        self.0.update(input);
    }
    fn finish(self: Box<Self>) -> Vec<u8> {
        self.0.finalize().to_vec()
    }
    fn duplicate(&self) -> Box<dyn HashState> {
        Box::new(Self(self.0.clone()))
    }
}
struct MacState<M>(M);
impl<M: Mac + Clone + Send + 'static> HashState for MacState<M> {
    fn update(&mut self, input: &[u8]) {
        self.0.update(input);
    }
    fn finish(self: Box<Self>) -> Vec<u8> {
        self.0.finalize().into_bytes().to_vec()
    }
    fn duplicate(&self) -> Box<dyn HashState> {
        Box::new(Self(self.0.clone()))
    }
}
fn state(algorithm: &str, key: Option<&[u8]>) -> Result<Box<dyn HashState>, String> {
    macro_rules! digest {
        ($d:ty) => {{
            match key {
                Some(k) => Box::new(MacState(
                    <Hmac<$d> as Mac>::new_from_slice(k).map_err(|_| "EINVAL: HMAC key")?,
                )),
                None => Box::new(DigestState(<$d>::new())),
            }
        }};
    }
    Ok(
        match algorithm.to_ascii_lowercase().replace('-', "").as_str() {
            "sha1" => digest!(sha1::Sha1),
            "sha224" => digest!(sha2::Sha224),
            "sha256" => digest!(sha2::Sha256),
            "sha384" => digest!(sha2::Sha384),
            "sha512" => digest!(sha2::Sha512),
            "md5" => digest!(md5::Md5),
            _ => return Err("ERR_CRYPTO_INVALID_DIGEST: unsupported digest".into()),
        },
    )
}
fn algorithm(args: &Value) -> Result<&str, String> {
    args[0].as_str().ok_or_else(|| "EINVAL: digest".into())
}
fn number(v: &Value, min: u64, max: u64) -> Result<usize, String> {
    v.as_u64()
        .filter(|n| (min..=max).contains(n))
        .map(|n| n as usize)
        .ok_or_else(|| "ERR_OUT_OF_RANGE: crypto budget or invalid integer".into())
}
struct Secret {
    bytes: Arc<Zeroizing<Vec<u8>>>,
    algorithm: String,
    extractable: bool,
    usages: Vec<String>,
}
pub(super) enum CryptoLease {
    Asym(Arc<AsymKey>),
    Secret(Arc<Zeroizing<Vec<u8>>>, Arc<BinaryMetrics>),
}
impl CryptoLease {
    pub(super) fn weight(&self) -> usize {
        match self {
            Self::Asym(k) => k.weight(),
            Self::Secret(k, _) => k.len(),
        }
    }
}
struct AsymEntry {
    key: Arc<AsymKey>,
    spec: Value,
    weight: usize,
}
pub(super) struct CryptoTable {
    asym: HashMap<u64, AsymEntry>,
    ciphers: super::node_cipher::CipherTable,
    signatures: HashMap<u64, Zeroizing<Vec<u8>>>,
    signature_bytes: usize,
    keys: HashMap<u64, Secret>,
    key_bytes: usize,
    states: HashMap<u64, Box<dyn HashState>>,
    next: u64,
    metrics: Arc<BinaryMetrics>,
}
impl CryptoTable {
    pub fn new(metrics: Arc<BinaryMetrics>) -> Self {
        Self {
            ciphers: super::node_cipher::CipherTable::new(metrics.clone()),
            keys: HashMap::new(),
            asym: HashMap::new(),
            signatures: HashMap::new(),
            signature_bytes: 0,
            key_bytes: 0,
            states: HashMap::new(),
            next: 1,
            metrics,
        }
    }
    fn insert(&mut self, s: Box<dyn HashState>) -> TaskResult {
        if self.states.len() + self.signatures.len() >= 256 {
            return Err("ENOBUFS: live hash budget".into());
        }
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .ok_or("ENOBUFS: hash identifiers")?;
        self.states.insert(id, s);
        self.metrics
            .active_crypto_states
            .fetch_add(1, Ordering::Relaxed);
        empty(json!(id))
    }
    fn remove(&mut self, id: u64) -> Option<Box<dyn HashState>> {
        let s = self.states.remove(&id)?;
        self.metrics
            .active_crypto_states
            .fetch_sub(1, Ordering::Relaxed);
        Some(s)
    }
    pub(super) fn key_insert(&mut self, args: &Value, bytes: Vec<u8>) -> TaskResult {
        self.insert_secret(args, Arc::new(Zeroizing::new(bytes)))
    }
    fn insert_secret(&mut self, args: &Value, bytes: Arc<Zeroizing<Vec<u8>>>) -> TaskResult {
        let algorithm = args[0].as_str().ok_or("EINVAL: key algorithm")?;
        let extractable = args[1].as_bool().ok_or("EINVAL: key extractability")?;
        let allowed: &[&str] = match algorithm {
            "HMAC" => &["sign", "verify"],
            "AES-GCM" if matches!(bytes.len(), 16 | 32) => &["encrypt", "decrypt"],
            "AES-CBC" | "AES-CTR" if matches!(bytes.len(), 16 | 24 | 32) => &["encrypt", "decrypt"],
            "NODE-SECRET" if extractable => &["sign", "verify", "encrypt", "decrypt", "deriveBits"],
            "PBKDF2" | "HKDF" if !extractable => &["deriveBits", "deriveKey"],
            _ => return Err("EINVAL: unsupported secret key parameters".into()),
        };
        let usages = args[2]
            .as_array()
            .ok_or("EINVAL: key usages")?
            .iter()
            .map(|v| {
                v.as_str()
                    .filter(|s| allowed.contains(s))
                    .map(str::to_owned)
                    .ok_or("EINVAL: key usage")
            })
            .collect::<Result<Vec<_>, _>>()?;
        if usages.is_empty()
            || bytes.is_empty() && !matches!(algorithm, "PBKDF2" | "NODE-SECRET")
            || bytes.len() > MAX_BINARY
        {
            return Err("EINVAL: key parameters".into());
        }
        if self.keys.len() + self.asym.len() >= 16384
            || bytes.len() > 64 * 1024
            || self.key_bytes + bytes.len() > 16 * 1024 * 1024
        {
            return Err("ENOBUFS: crypto key budget".into());
        }
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or("ENOBUFS: key identifiers")?;
        self.key_bytes += bytes.len();
        self.keys.insert(
            id,
            Secret {
                bytes,
                algorithm: algorithm.into(),
                extractable,
                usages,
            },
        );
        let active = self
            .metrics
            .active_crypto_keys
            .fetch_add(1, Ordering::Relaxed)
            + 1;
        self.metrics
            .peak_crypto_keys
            .fetch_max(active, Ordering::Relaxed);
        empty(json!(id))
    }
    pub fn key_material(&self, id: u64, op: &str, usage: &str) -> Result<CryptoLease, String> {
        let k = self.keys.get(&id).ok_or("EINVAL: key handle")?;
        let valid = match (k.algorithm.as_str(), op, usage) {
            ("HMAC", "hmac", "sign" | "verify")
            | ("AES-GCM", "aes-gcm.encrypt", "encrypt")
            | ("AES-GCM", "aes-gcm.decrypt", "decrypt")
            | ("AES-CBC", "aes-cbc.encrypt", "encrypt")
            | ("AES-CBC", "aes-cbc.decrypt", "decrypt")
            | ("AES-CTR", "aes-ctr.encrypt", "encrypt")
            | ("AES-CTR", "aes-ctr.decrypt", "decrypt")
            | ("NODE-SECRET", "hkdf", "deriveBits")
            | ("PBKDF2" | "HKDF", "pbkdf2" | "hkdf", "deriveBits" | "deriveKey") => true,
            _ => false,
        };
        if !valid || !k.usages.iter().any(|u| u == usage) {
            return Err("EACCES: key usage".into());
        }
        Ok(CryptoLease::Secret(k.bytes.clone(), self.metrics.clone()))
    }
    fn insert_asym(&mut self, key: AsymKey, spec: &Value) -> TaskResult {
        self.insert_asym_arc(Arc::new(key), spec)
    }
    fn insert_asym_arc(&mut self, key: Arc<AsymKey>, spec: &Value) -> TaskResult {
        key.check_spec(spec)?;
        let weight = key.weight();
        if self.keys.len() + self.asym.len() >= 16384 || self.key_bytes + weight > 16 * 1024 * 1024
        {
            return Err("ENOBUFS: crypto key budget".into());
        }
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or("ENOBUFS: key identifiers")?;
        let mut desc = key.description();
        desc["id"] = json!(id);
        self.key_bytes += weight;
        self.asym.insert(
            id,
            AsymEntry {
                key,
                spec: spec.clone(),
                weight,
            },
        );
        let active = self
            .metrics
            .active_crypto_keys
            .fetch_add(1, Ordering::Relaxed)
            + 1;
        self.metrics
            .peak_crypto_keys
            .fetch_max(active, Ordering::Relaxed);
        empty(desc)
    }
    fn drop_asym(&mut self, id: u64) {
        if let Some(k) = self.asym.remove(&id) {
            self.key_bytes -= k.weight;
            self.metrics
                .active_crypto_keys
                .fetch_sub(1, Ordering::Relaxed);
        }
    }
    pub(super) fn generated_pair(&mut self, spec: &Value, der: &[u8]) -> TaskResult {
        let mut private = spec.clone();
        private["format"] = json!("pkcs8");
        private["type"] = json!("private");
        let mut public = spec.clone();
        public["type"] = json!("public");
        public["extractable"] = json!(true);
        if spec["algorithm"] != "NODE" {
            let usages = spec["usages"].as_array().ok_or("EINVAL: key usages")?;
            let algorithm = spec["algorithm"].as_str().unwrap_or("");
            let agreement = matches!(algorithm, "ECDH" | "X25519");
            let (private_usage, public_usage) = if spec["algorithm"] == "RSA-OAEP" {
                ("decrypt", "encrypt")
            } else if agreement {
                ("deriveBits", "")
            } else {
                ("sign", "verify")
            };
            let (private_usages, public_usages): (Vec<&str>, Vec<&str>) = if agreement {
                let valid = !usages.is_empty()
                    && usages
                        .iter()
                        .all(|u| matches!(u.as_str(), Some("deriveBits" | "deriveKey")));
                if !valid {
                    return Err("EACCES: key generation usages".into());
                }
                let mut private = Vec::new();
                for u in usages {
                    if let Some(u) = u.as_str() {
                        if !private.contains(&u) {
                            private.push(u);
                        }
                    }
                }
                (private, Vec::new())
            } else if spec["algorithm"] == "RSA-OAEP" {
                let valid = usages.iter().all(|u| {
                    matches!(
                        u.as_str(),
                        Some("encrypt" | "decrypt" | "wrapKey" | "unwrapKey")
                    )
                });
                if !valid {
                    return Err("EACCES: key generation usages".into());
                }
                (
                    usages
                        .iter()
                        .filter_map(|u| match u.as_str() {
                            Some("decrypt") => Some("decrypt"),
                            Some("unwrapKey") => Some("unwrapKey"),
                            _ => None,
                        })
                        .collect(),
                    usages
                        .iter()
                        .filter_map(|u| match u.as_str() {
                            Some("encrypt") => Some("encrypt"),
                            Some("wrapKey") => Some("wrapKey"),
                            _ => None,
                        })
                        .collect(),
                )
            } else {
                let valid = usages.contains(&json!(private_usage))
                    && usages
                        .iter()
                        .all(|u| u == private_usage || u == public_usage);
                if !valid {
                    return Err("EACCES: key generation usages".into());
                }
                (
                    vec![private_usage],
                    if usages.contains(&json!(public_usage)) {
                        vec![public_usage]
                    } else {
                        vec![]
                    },
                )
            };
            private["usages"] = json!(private_usages);
            public["usages"] = json!(public_usages);
        }
        let key = node_asymmetric::import(&private, der)?;
        let pubkey = key.public_only();
        let private_desc = self.insert_asym(key, &private)?.value;
        match self.insert_asym(pubkey, &public) {
            Ok(public_desc) => {
                empty(json!({"privateKey":private_desc,"publicKey":public_desc.value}))
            }
            Err(e) => {
                self.drop_asym(private_desc["id"].as_u64().unwrap());
                Err(e)
            }
        }
    }
    pub(super) fn asym_key(
        &self,
        id: u64,
        op: &str,
        args: &Value,
        usage: &str,
    ) -> Result<Arc<AsymKey>, String> {
        let k = self.asym.get(&id).ok_or("EINVAL: asymmetric key handle")?;
        let algorithm = k.spec["algorithm"]
            .as_str()
            .ok_or("EINVAL: key algorithm")?;
        let expected = match op {
            "asym.sign" => "sign",
            "asym.verify" => "verify",
            "asym.encrypt" => "encrypt",
            "asym.decrypt" => "decrypt",
            "asym.derive" => "deriveBits",
            _ => return Err("EINVAL: asymmetric operation".into()),
        };
        if op == "asym.derive" {
            if !matches!(usage, "deriveBits" | "deriveKey") {
                return Err("EACCES: key operation usage".into());
            }
        } else if usage != expected {
            return Err("EACCES: key operation usage".into());
        }
        if algorithm != "NODE" {
            if !k.spec["usages"]
                .as_array()
                .is_some_and(|u| u.iter().any(|v| v == usage))
                || k.key.private()
                    != matches!(usage, "sign" | "decrypt" | "deriveBits" | "deriveKey")
            {
                return Err("EACCES: key usage".into());
            }
            let valid = match algorithm {
                "RSASSA-PKCS1-V1_5" => {
                    matches!(op, "asym.sign" | "asym.verify")
                        && args["hash"] == k.spec["hash"]
                        && args["padding"] == "pkcs1"
                }
                "RSA-PSS" => {
                    matches!(op, "asym.sign" | "asym.verify")
                        && args["hash"] == k.spec["hash"]
                        && args["padding"] == "pss"
                }
                "RSA-OAEP" => {
                    matches!(op, "asym.encrypt" | "asym.decrypt")
                        && args["hash"] == k.spec["hash"]
                        && args["padding"] == "oaep"
                }
                "ECDSA" => args["encoding"] == "p1363",
                "ED25519" => args["hash"] == "",
                "ECDH" => {
                    matches!(op, "asym.derive")
                        && args["curve"] == k.spec["curve"]
                        && k.key.description()["curve"] == k.spec["curve"]
                }
                "X25519" => {
                    matches!(op, "asym.derive")
                        && args["curve"] == "X25519"
                        && k.spec["curve"] == "X25519"
                }
                _ => false,
            };
            if !valid {
                return Err("EACCES: key algorithm".into());
            }
        }
        Ok(k.key.clone())
    }
    fn remove_sig(&mut self, id: u64) -> Option<Zeroizing<Vec<u8>>> {
        let v = self.signatures.remove(&id)?;
        self.signature_bytes -= v.capacity();
        self.metrics
            .active_crypto_states
            .fetch_sub(1, Ordering::Relaxed);
        Some(v)
    }
    pub fn execute(
        &mut self,
        op: &str,
        args: &Value,
        a: &[u8],
        b: &[u8],
        c: &[u8],
        aad: &[u8],
    ) -> TaskResult {
        let id = args[0].as_u64().unwrap_or(0);
        match op {
            "cipher.new" => {
                let name = args["name"].as_str().ok_or("EINVAL: cipher name")?;
                let enc = args["encrypt"].as_bool().ok_or("EINVAL: cipher mode")?;
                let key = if let Some(id) = args["key"].as_u64() {
                    let k = self.keys.get(&id).ok_or("EINVAL: key handle")?;
                    if k.algorithm != "NODE-SECRET" {
                        return Err("EACCES: Node cipher requires a Node secret key".into());
                    }
                    k.bytes.as_slice()
                } else {
                    a
                };
                let id = self.next;
                self.next = self
                    .next
                    .checked_add(1)
                    .ok_or("ENOBUFS: cipher identifier")?;
                self.ciphers.insert(id, name, key, b, enc)
            }
            op if op.starts_with("cipher.") => self.ciphers.execute(op, args, a),
            "key.alias" => {
                let k = self.keys.get(&id).ok_or("EINVAL: key handle")?;
                if k.algorithm != "NODE-SECRET" || !k.extractable || args[1][0] == "NODE-SECRET" {
                    return Err("EACCES: secret key conversion".into());
                }
                self.insert_secret(&args[1], k.bytes.clone())
            }
            "key.equals" => {
                let k = self.keys.get(&id).ok_or("EINVAL: key handle")?;
                let l = self
                    .keys
                    .get(&args[1].as_u64().unwrap_or(0))
                    .ok_or("EINVAL: key handle")?;
                if k.algorithm != "NODE-SECRET" || l.algorithm != "NODE-SECRET" {
                    return Err("EACCES: key comparison".into());
                }
                empty(json!(
                    k.bytes.len() == l.bytes.len() && bool::from(k.bytes.ct_eq(l.bytes.as_slice()))
                ))
            }
            "hmac.key.new" => {
                let k = self.keys.get(&id).ok_or("EINVAL: key handle")?;
                if k.algorithm != "NODE-SECRET" {
                    return Err("EACCES: Node HMAC key".into());
                }
                self.insert(state(
                    args[1].as_str().ok_or("EINVAL: digest")?,
                    Some(k.bytes.as_slice()),
                )?)
            }
            "hkdf.key" => {
                let k = self.keys.get(&id).ok_or("EINVAL: key handle")?;
                if k.algorithm != "NODE-SECRET" {
                    return Err("EACCES: Node HKDF key".into());
                }
                stateless("hkdf", &args[1], k.bytes.as_slice(), a, b, &[])
            }
            "asym.import" => self.insert_asym(node_asymmetric::import(args, a)?, args),
            "asym.generate" => self.generated_pair(args, &node_asymmetric::generate(args)?),
            "asym.public" => {
                let k = self.asym.get(&id).ok_or("EINVAL: asymmetric key handle")?;
                if k.spec["algorithm"] != "NODE" {
                    return Err("EACCES: private key conversion".into());
                }
                self.insert_asym(
                    k.key.public_only(),
                    &json!({"algorithm":"NODE","type":"public","extractable":true,"usages":[]}),
                )
            }
            "asym.equals" => {
                let a = self.asym.get(&id).ok_or("EINVAL: asymmetric key handle")?;
                let b = self
                    .asym
                    .get(&args[1].as_u64().unwrap_or(0))
                    .ok_or("EINVAL: asymmetric key handle")?;
                if a.spec["algorithm"] != "NODE" || b.spec["algorithm"] != "NODE" {
                    return Err("EACCES: key comparison".into());
                }
                empty(json!(a.key.equals(&b.key)))
            }
            "asym.toCryptoKey" => {
                let entry = self
                    .asym
                    .get(&args["id"].as_u64().unwrap_or(0))
                    .ok_or("EINVAL: asymmetric key handle")?;
                let spec = &args["spec"];
                if entry.spec["algorithm"] != "NODE"
                    || spec["algorithm"] == "NODE"
                    || entry.spec["extractable"] != true && spec["extractable"] == true
                {
                    return Err("EACCES: key conversion".into());
                }
                self.insert_asym_arc(entry.key.clone(), spec)
            }
            "asym.export" => {
                let k = self
                    .asym
                    .get(&args["id"].as_u64().unwrap_or(0))
                    .ok_or("EINVAL: asymmetric key handle")?;
                if k.spec["extractable"] != true && args["internal"] != true {
                    return Err("EACCES: key is nonextractable".into());
                }
                k.key.export(
                    args["format"].as_str().unwrap_or(""),
                    args["type"].as_str().unwrap_or(""),
                    args["cipher"].as_str(),
                    args["passphraseB64"].as_str(),
                )
            }
            "asym.sign" | "asym.verify" | "asym.encrypt" | "asym.decrypt" | "asym.derive" => self
                .asym_key(
                    args["id"].as_u64().unwrap_or(0),
                    op,
                    &args["params"],
                    match op {
                        "asym.sign" => "sign",
                        "asym.verify" => "verify",
                        "asym.encrypt" => "encrypt",
                        "asym.derive" => "deriveBits",
                        _ => "decrypt",
                    },
                )?
                .operation(op, &args["params"], a, b),
            "sig.new" => {
                if self.states.len() + self.signatures.len() >= 256 {
                    return Err("ENOBUFS: live crypto state budget".into());
                }
                let id = self.next;
                self.next = self
                    .next
                    .checked_add(1)
                    .ok_or("ENOBUFS: signature identifiers")?;
                self.signatures.insert(id, Zeroizing::new(Vec::new()));
                self.metrics
                    .active_crypto_states
                    .fetch_add(1, Ordering::Relaxed);
                empty(json!(id))
            }
            "sig.update" => {
                let v = self
                    .signatures
                    .get_mut(&id)
                    .ok_or("EINVAL: signature state")?;
                let len = v.len() + a.len();
                if len > MAX_BINARY || self.signature_bytes - v.capacity() + len > 32 * 1024 * 1024
                {
                    return Err("ENOBUFS: signature buffer budget".into());
                }
                let old = v.capacity();
                if len > old {
                    let remaining = 32 * 1024 * 1024 - (self.signature_bytes - old);
                    let capacity = len
                        .max(old.saturating_mul(2))
                        .min(MAX_BINARY)
                        .min(remaining);
                    let mut next = Zeroizing::new(Vec::new());
                    next.try_reserve_exact(capacity)
                        .map_err(|_| "ENOBUFS: signature allocation")?;
                    next.extend_from_slice(v);
                    self.metrics
                        .crypto_input_copied
                        .fetch_add(v.len() as u64, Ordering::Relaxed);
                    *v = next;
                }
                self.signature_bytes = self.signature_bytes - old + v.capacity();
                if self.signature_bytes > 32 * 1024 * 1024 {
                    self.remove_sig(id);
                    return Err("ENOBUFS: signature buffer budget".into());
                }
                v.extend_from_slice(a);
                self.metrics
                    .crypto_input_copied
                    .fetch_add(a.len() as u64, Ordering::Relaxed);
                empty(Value::Null)
            }
            "sig.finish" => {
                let data = self.remove_sig(id).ok_or("EINVAL: signature state")?;
                let op = args[1].as_str().ok_or("EINVAL: signature operation")?;
                self.asym_key(
                    args[2].as_u64().unwrap_or(0),
                    op,
                    &args[3],
                    if op == "asym.sign" { "sign" } else { "verify" },
                )?
                .operation(op, &args[3], &data, a)
            }
            "sig.drop" => {
                self.remove_sig(id);
                empty(Value::Null)
            }
            "key.import" => {
                self.metrics
                    .crypto_key_imported
                    .fetch_add(a.len() as u64, Ordering::Relaxed);
                self.key_insert(args, a.to_vec())
            }
            "key.generate" => {
                let mut v = vec![0; number(&args[3], 1, 512)?];
                fill(&mut v)?;
                self.key_insert(args, v)
            }
            "key.export" => {
                let k = self.keys.get(&id).ok_or("EINVAL: key handle")?;
                if !k.extractable {
                    return Err("EACCES: key is nonextractable".into());
                }
                body(k.bytes.to_vec())
            }
            "key.drop" => {
                self.drop_asym(id);
                if let Some(k) = self.keys.remove(&id) {
                    self.key_bytes -= k.bytes.len();
                    self.metrics
                        .active_crypto_keys
                        .fetch_sub(1, Ordering::Relaxed);
                }
                empty(Value::Null)
            }
            "hash.new" => self.insert(state(algorithm(args)?, None)?),
            "hmac.new" => self.insert(state(algorithm(args)?, Some(a))?),
            "hash.update" => {
                self.states
                    .get_mut(&id)
                    .ok_or("ERR_CRYPTO_HASH_FINALIZED: invalid hash")?
                    .update(a);
                empty(Value::Null)
            }
            "hash.copy" => {
                let s = self
                    .states
                    .get(&id)
                    .ok_or("ERR_CRYPTO_HASH_FINALIZED: invalid hash")?
                    .duplicate();
                self.insert(s)
            }
            "hash.digest" => body(
                self.remove(id)
                    .ok_or("ERR_CRYPTO_HASH_FINALIZED: invalid hash")?
                    .finish(),
            ),
            "hash.drop" => {
                self.remove(id);
                empty(Value::Null)
            }
            _ => stateless(op, args, a, b, c, aad),
        }
    }
}
impl Drop for CryptoTable {
    fn drop(&mut self) {
        self.metrics
            .active_crypto_states
            .fetch_sub(self.states.len() + self.signatures.len(), Ordering::Relaxed);
        self.metrics
            .active_crypto_keys
            .fetch_sub(self.keys.len() + self.asym.len(), Ordering::Relaxed);
    }
}
pub(super) fn fill(out: &mut [u8]) -> Result<(), String> {
    SystemRandom::new()
        .fill(out)
        .map_err(|_| "EIO: OS randomness unavailable".into())
}
pub(super) fn stateless(
    op: &str,
    args: &Value,
    a: &[u8],
    b: &[u8],
    c: &[u8],
    _aad: &[u8],
) -> TaskResult {
    match op {
        "random" => {
            let mut out = vec![0; number(&args[0], 0, MAX_BINARY as u64)?];
            fill(&mut out)?;
            body(out)
        }
        "digest" | "hmac" => {
            let mut s = state(algorithm(args)?, (op == "hmac").then_some(b))?;
            s.update(a);
            body(s.finish())
        }
        "equal" => {
            if a.len() != b.len() {
                return Err("ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH: unequal buffer lengths".into());
            }
            empty(json!(bool::from(a.ct_eq(b))))
        }
        "pbkdf2" => {
            // Bound blocking work, including derived-block count. The async
            // path uses the existing bounded native job queue.
            let iterations = number(&args[1], 1, 1_000_000)?;
            let len = number(&args[2], 1, 512)?;
            let mut out = vec![0; len];
            let alg = algorithm(args)?.to_ascii_lowercase().replace('-', "");
            let size = match alg.as_str() {
                "sha1" => 20,
                "sha224" => 28,
                "sha256" => 32,
                "sha384" => 48,
                "sha512" => 64,
                _ => return Err("ERR_CRYPTO_INVALID_DIGEST: PBKDF2 digest".into()),
            };
            if iterations * len.div_ceil(size) > 2_000_000 {
                return Err("ERR_OUT_OF_RANGE: PBKDF2 work budget".into());
            }
            // ring's optimized implementation for its supported algorithms.
            let r = match alg.as_str() {
                "sha1" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA1),
                "sha256" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA256),
                "sha384" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA384),
                "sha512" => Some(ring::pbkdf2::PBKDF2_HMAC_SHA512),
                _ => None,
            };
            if let Some(alg) = r {
                ring::pbkdf2::derive(
                    alg,
                    std::num::NonZeroU32::new(iterations as u32).unwrap(),
                    b,
                    a,
                    &mut out,
                );
            } else {
                pbkdf2::pbkdf2_hmac::<sha2::Sha224>(a, b, iterations as u32, &mut out);
            }
            body(out)
        }
        "scrypt" => {
            let n = number(&args[0], 2, 1 << 20)?;
            if !n.is_power_of_two() {
                return Err("ERR_CRYPTO_INVALID_SCRYPT_PARAMS: N must be a power of two".into());
            }
            let r = number(&args[1], 1, 32)?;
            let p = number(&args[2], 1, 16)?;
            let len = number(&args[3], 1, 512)?;
            if n.saturating_mul(r).saturating_mul(p) > 16_000_000 {
                return Err("ERR_CRYPTO_INVALID_SCRYPT_PARAMS: scrypt work budget".into());
            }
            let params = scrypt::Params::new(n.trailing_zeros() as u8, r as u32, p as u32, len)
                .map_err(|_| {
                    "ERR_CRYPTO_INVALID_SCRYPT_PARAMS: invalid scrypt params".to_string()
                })?;
            let mut out = vec![0; len];
            scrypt::scrypt(a, b, &params, &mut out)
                .map_err(|_| "EIO: scrypt derivation failed".to_string())?;
            body(out)
        }
        "hkdf" => {
            use ring::hkdf;
            struct Length(usize);
            impl hkdf::KeyType for Length {
                fn len(&self) -> usize {
                    self.0
                }
            }
            let (alg, hashlen) = match algorithm(args)?
                .to_ascii_lowercase()
                .replace('-', "")
                .as_str()
            {
                "sha1" => (hkdf::HKDF_SHA1_FOR_LEGACY_USE_ONLY, 20),
                "sha256" => (hkdf::HKDF_SHA256, 32),
                "sha384" => (hkdf::HKDF_SHA384, 48),
                "sha512" => (hkdf::HKDF_SHA512, 64),
                _ => return Err("ERR_CRYPTO_INVALID_DIGEST: HKDF digest".into()),
            };
            let n = number(&args[1], 0, hashlen * 255)?;
            if c.len() > 1024 {
                return Err("ERR_OUT_OF_RANGE: HKDF info".into());
            }
            let prk = hkdf::Salt::new(alg, b).extract(a);
            let info = [c];
            let mut out = vec![0; n];
            prk.expand(&info, Length(n))
                .map_err(|_| "EINVAL: HKDF length")?
                .fill(&mut out)
                .map_err(|_| "EIO: HKDF expansion")?;
            body(out)
        }
        _ => Err("ENOTSUP: crypto operation".into()),
    }
}
pub(super) fn is_cipher(op: &str) -> bool {
    matches!(
        op,
        "aes-gcm.encrypt"
            | "aes-gcm.decrypt"
            | "aes-cbc.encrypt"
            | "aes-cbc.decrypt"
            | "aes-ctr.encrypt"
            | "aes-ctr.decrypt"
    )
}
pub(super) fn lease_sync(
    lease: CryptoLease,
    op: &str,
    args: &Value,
    a: &[u8],
    b: &[u8],
    c: &[u8],
    d: &[u8],
) -> TaskResult {
    match lease {
        CryptoLease::Asym(k) => k.operation(op, args, a, b),
        CryptoLease::Secret(k, m) => {
            if is_cipher(op) {
                if !b.is_empty() {
                    return Err("EINVAL: cipher key payload".into());
                }
                let mut input =
                    Zeroizing::new(Vec::with_capacity(a.len() + c.len() + d.len() + 32));
                for s in [a, c, d] {
                    input.extend_from_slice(s)
                }
                m.crypto_input_copied
                    .fetch_add(input.len() as u64, Ordering::Relaxed);
                super::node_cipher::owned(op, k.as_slice(), input, a.len(), c.len(), &m)
            } else {
                let (a, b) = if matches!(op, "pbkdf2" | "hkdf") {
                    (k.as_slice(), b)
                } else {
                    (a, k.as_slice())
                };
                stateless(op, args, a, b, c, d)
            }
        }
    }
}
#[cfg(not(target_os = "wasi"))]
pub(super) fn task(args: &Value, input: Vec<u8>, key: Option<CryptoLease>) -> TaskResult {
    let input = Zeroizing::new(input);
    let split = number(&args[2], 0, input.len() as u64)?;
    let (a, rest) = input.split_at(split);
    let split = number(&args[3], 0, rest.len() as u64)?;
    let (b, rest) = rest.split_at(split);
    let split = number(&args[4], 0, rest.len() as u64)?;
    let (c, aad) = rest.split_at(split);
    let op = args[0].as_str().ok_or("EINVAL: crypto task")?;
    if let Some(CryptoLease::Asym(key)) = &key {
        let mut result = key.operation(op, &args[1], a, b)?;
        if op == "asym.derive" && !args[5].is_null() {
            result.value = json!({"derived_key": args[5]});
        }
        return Ok(result);
    }
    if let Some(CryptoLease::Secret(k, m)) = &key {
        if is_cipher(op) {
            if !b.is_empty() {
                return Err("EINVAL: cipher key payload".into());
            }
            let al = a.len();
            let cl = c.len();
            return super::node_cipher::owned(op, k.as_slice(), input, al, cl, m);
        }
    }
    if op == "asym.generate" {
        let mut r = empty(Value::Null)?;
        r.generated = Some((args[1].clone(), node_asymmetric::generate(&args[1])?));
        return Ok(r);
    }
    let (a, b) = if let Some(CryptoLease::Secret(k, _)) = &key {
        if matches!(op, "pbkdf2" | "hkdf") {
            (k.as_slice(), b)
        } else {
            (a, k.as_slice())
        }
    } else {
        (a, b)
    };
    let mut result = stateless(op, &args[1], a, b, c, aad)?;
    if matches!(op, "pbkdf2" | "hkdf") && !args[5].is_null() {
        result.value = json!({"derived_key":args[5]});
    }
    Ok(result)
}
