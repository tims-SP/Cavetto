//! Portable asymmetric signing provider. ring performs private-key signing;
//! RustCrypto DER/curve libraries handle standard key encoding and validation.
//! No custom RSA arithmetic or signature scheme is implemented here.
use super::node_binary::{TaskResult, body, empty};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use pkcs8::{
    DecodePrivateKey, EncodePrivateKey, EncryptedPrivateKeyInfo, PrivateKeyInfo,
    der::{
        Decode, Encode, Tag,
        asn1::{AnyRef, BitStringRef, OctetStringRef, UintRef},
    },
};
use ring::{
    rand::{SecureRandom as _, SystemRandom},
    signature::{self, KeyPair},
};
use rsa::{
    PrivateKey as RsaPrivateKey, PublicKey as RsaPublicKey,
    oaep::{DecryptingKey, EncryptingKey},
    pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey},
    pss::{SigningKey as PssSigningKey, VerifyingKey as PssVerifyingKey},
    signature::{RandomizedSigner as _, Verifier as _},
    traits::{Decryptor, PublicKeyParts as _, RandomizedEncryptor},
};
use serde_json::{Value, json};
use spki::{AlgorithmIdentifierRef, ObjectIdentifier, SubjectPublicKeyInfoRef};
use zeroize::Zeroizing;

type R<T> = Result<T, String>;
fn invalid<T>(_: T) -> String {
    "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: invalid or unsupported key encoding".into()
}
const RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
const ED: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");
const X25519_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.110");

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Kind {
    Rsa,
    P256,
    P384,
    Ed25519,
    X25519,
}
impl Kind {
    fn algorithm(self) -> AlgorithmIdentifierRef<'static> {
        let (oid, parameters) = match self {
            Self::Rsa => (RSA, Some(AnyRef::NULL)),
            Self::P256 => (
                EC,
                Some(AnyRef::new(Tag::ObjectIdentifier, P256.as_bytes()).expect("static OID")),
            ),
            Self::P384 => (
                EC,
                Some(AnyRef::new(Tag::ObjectIdentifier, P384.as_bytes()).expect("static OID")),
            ),
            Self::Ed25519 => (ED, None),
            Self::X25519 => (X25519_OID, None),
        };
        AlgorithmIdentifierRef { oid, parameters }
    }
    fn from_algorithm(a: AlgorithmIdentifierRef<'_>) -> R<Self> {
        match a.oid {
            RSA if a.parameters.is_none() || a.parameters == Some(AnyRef::NULL) => Ok(Self::Rsa),
            EC => match a
                .parameters
                .and_then(|p| p.decode_as::<ObjectIdentifier>().ok())
            {
                Some(P256) => Ok(Self::P256),
                Some(P384) => Ok(Self::P384),
                _ => Err("ENOTSUP: EC curve".into()),
            },
            ED if a.parameters.is_none() => Ok(Self::Ed25519),
            X25519_OID if a.parameters.is_none() => Ok(Self::X25519),
            _ => Err("ENOTSUP: key algorithm".into()),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Rsa => "rsa",
            Self::P256 | Self::P384 => "ec",
            Self::Ed25519 => "ed25519",
            Self::X25519 => "x25519",
        }
    }
    fn curve(self) -> &'static str {
        match self {
            Self::P256 => "P-256",
            Self::P384 => "P-384",
            Self::Ed25519 => "Ed25519",
            Self::X25519 => "X25519",
            Self::Rsa => "",
        }
    }
    fn ec_sign(self) -> &'static signature::EcdsaSigningAlgorithm {
        match self {
            Self::P256 => &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            Self::P384 => &signature::ECDSA_P384_SHA384_FIXED_SIGNING,
            _ => unreachable!("ec_sign is only called for EC key kinds (P256/P384)"),
        }
    }
}
enum Private {
    Rsa(signature::RsaKeyPair),
    Ec(signature::EcdsaKeyPair),
    Ed(signature::Ed25519KeyPair),
    X25519,
}
enum Agreement {
    P256(p256::SecretKey),
    P384(p384::SecretKey),
    X25519(x25519_dalek::StaticSecret),
}
pub(super) struct AsymKey {
    kind: Kind,
    public: Vec<u8>,
    private: Option<Private>,
    export_der: Option<Zeroizing<Vec<u8>>>,
    rsa_public: Option<RsaPublicKey>,
    rsa_private: Option<RsaPrivateKey>,
    agreement: Option<Agreement>,
}
impl AsymKey {
    fn from_public(kind: Kind, raw: &[u8]) -> R<Self> {
        let public = match kind {
            Kind::Rsa => {
                let k = pkcs1::RsaPublicKey::from_der(raw).map_err(invalid)?;
                rsa_validate(k.modulus.as_bytes(), k.public_exponent.as_bytes())?;
                k.to_der().map_err(invalid)?
            }
            Kind::P256 => p256::PublicKey::from_sec1_bytes(raw)
                .map_err(invalid)?
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
            Kind::P384 => p384::PublicKey::from_sec1_bytes(raw)
                .map_err(invalid)?
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
            Kind::Ed25519 if raw.len() == 32 => raw.to_vec(),
            Kind::Ed25519 => return Err(invalid(())),
            Kind::X25519 if raw.len() == 32 => raw.to_vec(),
            Kind::X25519 => return Err(invalid(())),
        };
        let rsa_public = if kind == Kind::Rsa {
            Some(RsaPublicKey::from_pkcs1_der(&public).map_err(invalid)?)
        } else {
            None
        };
        Ok(Self {
            kind,
            public,
            private: None,
            export_der: None,
            rsa_public,
            rsa_private: None,
            agreement: None,
        })
    }
    fn from_private(kind: Kind, der: &[u8], extractable: bool) -> R<Self> {
        let p = PrivateKeyInfo::from_der(der).map_err(invalid)?;
        if Kind::from_algorithm(p.algorithm)? != kind {
            return Err(invalid(()));
        }
        if matches!(kind, Kind::P256 | Kind::P384) {
            let inner = sec1::EcPrivateKey::from_der(p.private_key).map_err(invalid)?;
            let expected = if kind == Kind::P256 { P256 } else { P384 };
            if inner
                .parameters
                .is_some_and(|v| v.named_curve() != Some(expected))
            {
                return Err(invalid(()));
            }
        }
        let mut rsa_private: Option<RsaPrivateKey> = None;
        let mut agreement: Option<Agreement> = None;
        let (private, public, canonical) = match kind {
            Kind::Rsa => {
                let parsed = pkcs1::RsaPrivateKey::from_der(p.private_key).map_err(invalid)?;
                if parsed.other_prime_infos.is_some() {
                    return Err("ENOTSUP: multi-prime RSA".into());
                }
                rsa_validate(parsed.modulus.as_bytes(), parsed.public_exponent.as_bytes())?;
                let key = signature::RsaKeyPair::from_der(p.private_key).map_err(invalid)?;
                let rsa_key =
                    RsaPrivateKey::from_pkcs1_der(p.private_key).map_err(|_| invalid(()))?;
                rsa_key.validate().map_err(|_| invalid(()))?;
                rsa_private = Some(rsa_key);
                let pubkey = key.public().as_ref().to_vec();
                (
                    Private::Rsa(key),
                    pubkey,
                    Zeroizing::new(
                        PrivateKeyInfo::new(kind.algorithm(), p.private_key)
                            .to_der()
                            .map_err(invalid)?,
                    ),
                )
            }
            Kind::P256 => {
                let s = p256::SecretKey::from_pkcs8_der(der).map_err(invalid)?;
                let q = s.public_key().to_encoded_point(false);
                let k = signature::EcdsaKeyPair::from_private_key_and_public_key(
                    kind.ec_sign(),
                    &s.to_bytes(),
                    q.as_bytes(),
                    &SystemRandom::new(),
                )
                .map_err(invalid)?;
                let der = Zeroizing::new(s.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec());
                agreement = Some(Agreement::P256(s));
                (Private::Ec(k), q.as_bytes().to_vec(), der)
            }
            Kind::P384 => {
                let s = p384::SecretKey::from_pkcs8_der(der).map_err(invalid)?;
                let q = s.public_key().to_encoded_point(false);
                let k = signature::EcdsaKeyPair::from_private_key_and_public_key(
                    kind.ec_sign(),
                    &s.to_bytes(),
                    q.as_bytes(),
                    &SystemRandom::new(),
                )
                .map_err(invalid)?;
                let der = Zeroizing::new(s.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec());
                agreement = Some(Agreement::P384(s));
                (Private::Ec(k), q.as_bytes().to_vec(), der)
            }
            Kind::Ed25519 => {
                // RFC 8410 private key is an OCTET STRING containing the seed. ring
                // verifies an embedded public key when present; a v1 PKCS#8 key has none.
                let k =
                    signature::Ed25519KeyPair::from_pkcs8_maybe_unchecked(der).map_err(invalid)?;
                let q = k.public_key().as_ref().to_vec();
                (
                    Private::Ed(k),
                    q,
                    Zeroizing::new(
                        PrivateKeyInfo::new(kind.algorithm(), p.private_key)
                            .to_der()
                            .map_err(invalid)?,
                    ),
                )
            }
            Kind::X25519 => {
                let raw = OctetStringRef::from_der(p.private_key).map_err(invalid)?;
                let raw: [u8; 32] = raw.as_bytes().try_into().map_err(invalid)?;
                let secret = x25519_dalek::StaticSecret::from(raw);
                let q = x25519_dalek::PublicKey::from(&secret).to_bytes().to_vec();
                agreement = Some(Agreement::X25519(secret));
                (
                    Private::X25519,
                    q,
                    Zeroizing::new(
                        PrivateKeyInfo::new(kind.algorithm(), p.private_key)
                            .to_der()
                            .map_err(invalid)?,
                    ),
                )
            }
        };
        if let Some(q) = p.public_key {
            if q != public {
                return Err(invalid(()));
            }
        }
        let rsa_public = if kind == Kind::Rsa {
            Some(RsaPublicKey::from_pkcs1_der(&public).map_err(invalid)?)
        } else {
            None
        };
        Ok(Self {
            kind,
            public,
            private: Some(private),
            export_der: extractable.then_some(canonical),
            rsa_public,
            rsa_private,
            agreement,
        })
    }
    pub(super) fn private(&self) -> bool {
        self.private.is_some() || self.agreement.is_some()
    }
    pub(super) fn public_only(&self) -> Self {
        Self {
            kind: self.kind,
            public: self.public.clone(),
            private: None,
            export_der: None,
            rsa_public: self.rsa_public.clone(),
            rsa_private: None,
            agreement: None,
        }
    }
    pub(super) fn equals(&self, other: &Self) -> bool {
        self.kind == other.kind && self.private() == other.private() && self.public == other.public
    }
    pub(super) fn weight(&self) -> usize {
        // Conservative accounting includes parsed provider state, not merely DER.
        2048 + self.public.len() * 8 + self.export_der.as_ref().map_or(0, |v| v.len() * 2)
    }
    pub(super) fn description(&self) -> Value {
        let details = match self.kind {
            Kind::Rsa => {
                let k = pkcs1::RsaPublicKey::from_der(&self.public).expect("validated RSA");
                let n = k.modulus.as_bytes();
                let bits = n.len() * 8 - n[0].leading_zeros() as usize;
                let e = k
                    .public_exponent
                    .as_bytes()
                    .iter()
                    .fold(0u64, |v, b| (v << 8) | (*b as u64));
                json!({"modulusLength":bits,"publicExponent":e})
            }
            Kind::P256 => json!({"namedCurve":"prime256v1"}),
            Kind::P384 => json!({"namedCurve":"secp384r1"}),
            Kind::Ed25519 => json!({}),
            Kind::X25519 => json!({}),
        };
        json!({"type":if self.private(){"private"}else{"public"},"kind":self.kind.name(),"curve":self.kind.curve(),"details":details})
    }
    pub(super) fn check_spec(&self, spec: &Value) -> R<()> {
        let t = spec["type"].as_str().unwrap_or("any");
        if t != "any" && t != if self.private() { "private" } else { "public" } {
            return Err(invalid(()));
        }
        let algorithm = spec["algorithm"].as_str().unwrap_or("NODE");
        let valid = match algorithm {
            "NODE" => true,
            "RSASSA-PKCS1-V1_5" | "RSA-PSS" => {
                self.kind == Kind::Rsa
                    && matches!(spec["hash"].as_str(), Some("sha256" | "sha384" | "sha512"))
            }
            "RSA-OAEP" => {
                self.kind == Kind::Rsa
                    && matches!(
                        spec["hash"].as_str(),
                        Some("sha1" | "sha256" | "sha384" | "sha512")
                    )
            }
            "ECDSA" => {
                matches!(self.kind, Kind::P256 | Kind::P384) && spec["curve"] == self.kind.curve()
            }
            "ED25519" => self.kind == Kind::Ed25519,
            "ECDH" => {
                matches!(self.kind, Kind::P256 | Kind::P384) && spec["curve"] == self.kind.curve()
            }
            "X25519" => self.kind == Kind::X25519,
            _ => false,
        };
        if !valid {
            return Err("EINVAL: key algorithm mismatch".into());
        }
        let usage = spec["usages"].as_array().ok_or("EINVAL: key usages")?;
        if algorithm != "NODE" {
            let allowed: &[&str] = match (algorithm, self.private()) {
                ("RSA-OAEP", true) => &["decrypt", "unwrapKey"],
                ("RSA-OAEP", false) => &["encrypt", "wrapKey"],
                ("ECDH" | "X25519", true) => &["deriveBits", "deriveKey"],
                ("ECDH" | "X25519", false) => &[],
                (_, true) => &["sign"],
                (_, false) => &["verify"],
            };
            if usage
                .iter()
                .any(|v| !v.as_str().is_some_and(|u| allowed.contains(&u)))
                || (self.private() && usage.is_empty() && algorithm != "RSA-OAEP")
            {
                return Err("EACCES: key usage".into());
            }
        }
        Ok(())
    }
    pub(super) fn export(
        &self,
        format: &str,
        typ: &str,
        cipher: Option<&str>,
        passphrase_b64: Option<&str>,
    ) -> TaskResult {
        if cipher.is_some() || passphrase_b64.is_some() {
            let encoded = passphrase_b64.ok_or("EINVAL: encrypted export requires passphrase")?;
            let cipher = cipher.ok_or("EINVAL: encrypted export requires cipher")?;
            if !matches!(cipher, "aes-256-cbc" | "aes-128-cbc") {
                return Err("ENOTSUP: encrypted key export cipher".into());
            }
            let password = Zeroizing::new(STANDARD.decode(encoded).map_err(|_| "EINVAL: passphrase encoding")?);
            if password.len() > 1024 {
                return Err("ERR_OUT_OF_RANGE: passphrase budget".into());
            }
            if !self.private() || typ != "pkcs8" {
                return Err("EINVAL: encrypted export requires a private pkcs8 key".into());
            }
            let der = self
                .export_der
                .as_ref()
                .ok_or("EACCES: key is nonextractable")?;
            let info = PrivateKeyInfo::from_der(der).map_err(invalid)?;
            let mut salt = [0u8; 16];
            let mut iv = [0u8; 16];
            {
                use pkcs8::rand_core::{OsRng, RngCore as _};
                let mut rng = OsRng;
                rng.fill_bytes(&mut salt);
                rng.fill_bytes(&mut iv);
            }
            let params = if cipher == "aes-256-cbc" {
                pkcs8::pkcs5::pbes2::Parameters::pbkdf2_sha256_aes256cbc(10_000, &salt, &iv)
            } else {
                pkcs8::pkcs5::pbes2::Parameters::pbkdf2_sha256_aes128cbc(10_000, &salt, &iv)
            }
            .map_err(invalid)?;
            let doc = info
                .encrypt_with_params(params, password.as_slice())
                .map_err(|_| "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: key encryption failed")?;
            return match format {
                "der" => body(doc.as_bytes().to_vec()),
                "pem" => body(
                    pkcs8::der::pem::encode_string(
                        "ENCRYPTED PRIVATE KEY",
                        pkcs8::der::pem::LineEnding::LF,
                        doc.as_bytes(),
                    )
                    .map_err(invalid)?
                    .into_bytes(),
                ),
                _ => Err("ENOTSUP: key export encoding".into()),
            };
        }
        if format == "jwk" {
            return body(serde_json::to_vec(&self.jwk()?).map_err(invalid)?);
        }
        if !self.private()
            && typ == "raw-compressed"
            && matches!(self.kind, Kind::P256 | Kind::P384)
        {
            let raw = if self.kind == Kind::P256 {
                p256::PublicKey::from_sec1_bytes(&self.public)
                    .map_err(invalid)?
                    .to_encoded_point(true)
                    .as_bytes()
                    .to_vec()
            } else {
                p384::PublicKey::from_sec1_bytes(&self.public)
                    .map_err(invalid)?
                    .to_encoded_point(true)
                    .as_bytes()
                    .to_vec()
            };
            return body(raw);
        }
        if self.private() && typ == "raw" && self.kind != Kind::Rsa {
            let raw = match &self.agreement {
                Some(Agreement::P256(s)) => s.to_bytes().to_vec(),
                Some(Agreement::P384(s)) => s.to_bytes().to_vec(),
                Some(Agreement::X25519(s)) => Zeroizing::new(s.to_bytes().to_vec()).to_vec(),
                None => return Err("EACCES: key is nonextractable".into()),
            };
            return match format {
                "der" | "raw" => body(raw),
                _ => Err("ENOTSUP: key export encoding".into()),
            };
        }
        let (label, der) = match (self.private(), typ) {
            (false, "spki") => (
                "PUBLIC KEY",
                Zeroizing::new(
                    SubjectPublicKeyInfoRef {
                        algorithm: self.kind.algorithm(),
                        subject_public_key: BitStringRef::new(0, &self.public).map_err(invalid)?,
                    }
                    .to_der()
                    .map_err(invalid)?,
                ),
            ),
            (false, "pkcs1") if self.kind == Kind::Rsa => {
                ("RSA PUBLIC KEY", Zeroizing::new(self.public.clone()))
            }
            (false, "raw") if self.kind != Kind::Rsa => return body(self.public.clone()),
            (true, "pkcs8") => (
                "PRIVATE KEY",
                Zeroizing::new(
                    self.export_der
                        .as_ref()
                        .ok_or("EACCES: key is nonextractable")?
                        .to_vec(),
                ),
            ),
            (true, "pkcs1") if self.kind == Kind::Rsa => (
                "RSA PRIVATE KEY",
                Zeroizing::new(
                    PrivateKeyInfo::from_der(
                        self.export_der
                            .as_ref()
                            .ok_or("EACCES: key is nonextractable")?,
                    )
                    .map_err(invalid)?
                    .private_key
                    .to_vec(),
                ),
            ),
            (true, "sec1") if matches!(self.kind, Kind::P256 | Kind::P384) => {
                let v = self
                    .export_der
                    .as_ref()
                    .ok_or("EACCES: key is nonextractable")?;
                let p = PrivateKeyInfo::from_der(v).map_err(invalid)?;
                let mut inner = sec1::EcPrivateKey::from_der(p.private_key).map_err(invalid)?;
                inner.parameters =
                    Some(sec1::EcParameters::NamedCurve(if self.kind == Kind::P256 {
                        P256
                    } else {
                        P384
                    }));
                let d = Zeroizing::new(inner.to_der().map_err(invalid)?);
                ("EC PRIVATE KEY", d)
            }
            _ => return Err("ENOTSUP: key export format".into()),
        };
        match format {
            "der" => body(der.to_vec()),
            "pem" => body(
                pkcs8::der::pem::encode_string(label, pkcs8::der::pem::LineEnding::LF, &der)
                    .map_err(invalid)?
                    .into_bytes(),
            ),
            _ => Err("ENOTSUP: key export encoding".into()),
        }
    }
    fn jwk(&self) -> R<Value> {
        let b = |v: &[u8]| URL_SAFE_NO_PAD.encode(v);
        let mut j = match self.kind {
            Kind::Rsa => {
                let k = pkcs1::RsaPublicKey::from_der(&self.public).map_err(invalid)?;
                json!({"kty":"RSA","n":b(k.modulus.as_bytes()),"e":b(k.public_exponent.as_bytes())})
            }
            Kind::P256 | Kind::P384 => {
                let n = (self.public.len() - 1) / 2;
                json!({"kty":"EC","crv":self.kind.curve(),"x":b(&self.public[1..1+n]),"y":b(&self.public[1+n..])})
            }
            Kind::Ed25519 => json!({"kty":"OKP","crv":"Ed25519","x":b(&self.public)}),
            Kind::X25519 => json!({"kty":"OKP","crv":"X25519","x":b(&self.public)}),
        };
        if self.private() {
            let der = self
                .export_der
                .as_ref()
                .ok_or("EACCES: key is nonextractable")?;
            match self.kind {
                Kind::Rsa => {
                    let p = PrivateKeyInfo::from_der(der).map_err(invalid)?;
                    let k = pkcs1::RsaPrivateKey::from_der(p.private_key).map_err(invalid)?;
                    for (n, v) in [
                        ("d", k.private_exponent),
                        ("p", k.prime1),
                        ("q", k.prime2),
                        ("dp", k.exponent1),
                        ("dq", k.exponent2),
                        ("qi", k.coefficient),
                    ] {
                        j[n] = json!(b(v.as_bytes()))
                    }
                }
                Kind::P256 => {
                    j["d"] = json!(b(&p256::SecretKey::from_pkcs8_der(der)
                        .map_err(invalid)?
                        .to_bytes()))
                }
                Kind::P384 => {
                    j["d"] = json!(b(&p384::SecretKey::from_pkcs8_der(der)
                        .map_err(invalid)?
                        .to_bytes()))
                }
                Kind::Ed25519 => {
                    let p = PrivateKeyInfo::from_der(der).map_err(invalid)?;
                    j["d"] = json!(b(OctetStringRef::from_der(p.private_key)
                        .map_err(invalid)?
                        .as_bytes()))
                }
                Kind::X25519 => match &self.agreement {
                    Some(Agreement::X25519(s)) => j["d"] = json!(b(&s.to_bytes())),
                    _ => return Err("EACCES: key is nonextractable".into()),
                },
            }
        }
        Ok(j)
    }
    pub(super) fn operation(&self, op: &str, args: &Value, data: &[u8], sig: &[u8]) -> TaskResult {
        if op == "asym.derive" {
            return self.derive(args, data);
        }
        if matches!(op, "asym.encrypt" | "asym.decrypt") {
            return self.encrypt_or_decrypt(op, args, data);
        }
        let hash = args["hash"].as_str().unwrap_or("");
        let padding = args["padding"].as_str().unwrap_or("pkcs1");
        let encoding = args["encoding"].as_str().unwrap_or("der");
        let sign = op == "asym.sign";
        let valid = match self.kind {
            Kind::Rsa if padding == "pss" => {
                matches!(hash, "sha1" | "sha256" | "sha384" | "sha512")
                    && pss_salt_valid(args.get("salt"))
            }
            Kind::Rsa => padding == "pkcs1" && matches!(hash, "sha256" | "sha384" | "sha512"),
            Kind::P256 => hash == "sha256" && matches!(encoding, "der" | "p1363"),
            Kind::P384 => hash == "sha384" && matches!(encoding, "der" | "p1363"),
            Kind::Ed25519 => hash.is_empty(),
            Kind::X25519 => false,
        };
        if !valid {
            return Err("ENOTSUP: signature algorithm or padding parameters".into());
        }
        if sign {
            let k = self
                .private
                .as_ref()
                .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required")?;
            let rng = SystemRandom::new();
            let out = match k {
                Private::Rsa(k) if padding == "pss" => {
                    let key = self
                        .rsa_private
                        .as_ref()
                        .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: RSA key unavailable")?;
                    rsa_pss_sign(key, hash, data, args.get("salt"))?
                }
                Private::Rsa(k) => {
                    let alg: &dyn signature::RsaEncoding = match hash {
                        "sha256" => &signature::RSA_PKCS1_SHA256,
                        "sha384" => &signature::RSA_PKCS1_SHA384,
                        "sha512" => &signature::RSA_PKCS1_SHA512,
                        _ => unreachable!("validated RSA padding/hash pairs are exhaustive"),
                    };
                    let mut out = vec![0; k.public().modulus_len()];
                    k.sign(alg, &rng, data, &mut out)
                        .map_err(|_| "EIO: RSA signature")?;
                    out
                }
                Private::Ec(k) => {
                    let s = k.sign(&rng, data).map_err(|_| "EIO: ECDSA signature")?;
                    if encoding == "p1363" {
                        s.as_ref().to_vec()
                    } else if self.kind == Kind::P256 {
                        p256::ecdsa::Signature::from_slice(s.as_ref())
                            .map_err(invalid)?
                            .to_der()
                            .as_bytes()
                            .to_vec()
                    } else {
                        p384::ecdsa::Signature::from_slice(s.as_ref())
                            .map_err(invalid)?
                            .to_der()
                            .as_bytes()
                            .to_vec()
                    }
                }
                Private::Ed(k) => k.sign(data).as_ref().to_vec(),
                Private::X25519 => return Err("ENOTSUP: signature algorithm".into()),
            };
            body(out)
        } else if self.kind == Kind::Rsa && padding == "pss" {
            let key = self
                .rsa_public
                .as_ref()
                .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: RSA key unavailable")?;
            empty(json!(rsa_pss_verify(
                key,
                hash,
                data,
                sig,
                args.get("salt")
            )?))
        } else {
            let alg: &dyn signature::VerificationAlgorithm =
                match (self.kind, padding, hash, encoding) {
                    (Kind::Rsa, "pkcs1", "sha256", _) => &signature::RSA_PKCS1_2048_8192_SHA256,
                    (Kind::Rsa, "pkcs1", "sha384", _) => &signature::RSA_PKCS1_2048_8192_SHA384,
                    (Kind::Rsa, "pkcs1", "sha512", _) => &signature::RSA_PKCS1_2048_8192_SHA512,
                    (Kind::Rsa, "pss", "sha256", _) => &signature::RSA_PSS_2048_8192_SHA256,
                    (Kind::Rsa, "pss", "sha384", _) => &signature::RSA_PSS_2048_8192_SHA384,
                    (Kind::Rsa, "pss", "sha512", _) => &signature::RSA_PSS_2048_8192_SHA512,
                    (Kind::P256, _, _, "der") => &signature::ECDSA_P256_SHA256_ASN1,
                    (Kind::P256, _, _, "p1363") => &signature::ECDSA_P256_SHA256_FIXED,
                    (Kind::P384, _, _, "der") => &signature::ECDSA_P384_SHA384_ASN1,
                    (Kind::P384, _, _, "p1363") => &signature::ECDSA_P384_SHA384_FIXED,
                    (Kind::Ed25519, _, _, _) => &signature::ED25519,
                    _ => unreachable!(
                        "validated (kind, padding, hash, encoding) combinations are exhaustive"
                    ),
                };
            empty(json!(
                signature::UnparsedPublicKey::new(alg, &self.public)
                    .verify(data, sig)
                    .is_ok()
            ))
        }
    }
    fn derive(&self, args: &Value, peer: &[u8]) -> TaskResult {
        let secret = match &self.agreement {
            Some(Agreement::P256(s)) => {
                let p = p256::PublicKey::from_sec1_bytes(peer).map_err(invalid)?;
                p256::elliptic_curve::ecdh::diffie_hellman(s.to_nonzero_scalar(), p.as_affine())
                    .raw_secret_bytes()
                    .to_vec()
            }
            Some(Agreement::P384(s)) => {
                let p = p384::PublicKey::from_sec1_bytes(peer).map_err(invalid)?;
                p384::elliptic_curve::ecdh::diffie_hellman(s.to_nonzero_scalar(), p.as_affine())
                    .raw_secret_bytes()
                    .to_vec()
            }
            Some(Agreement::X25519(s)) => {
                let raw: [u8; 32] = peer.try_into().map_err(invalid)?;
                let p = x25519_dalek::PublicKey::from(raw);
                let shared = s.diffie_hellman(&p).to_bytes();
                if shared.iter().all(|&b| b == 0) {
                    return Err("EINVAL: low-order X25519 public key".into());
                }
                shared.to_vec()
            }
            None => return Err("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required".into()),
        };
        let len = args["length"].as_u64().unwrap_or(0) as usize;
        if len == 0 || len > secret.len() {
            return Err("EINVAL: derived key length".into());
        }
        body(secret[..len].to_vec())
    }
    fn encrypt_or_decrypt(&self, op: &str, args: &Value, data: &[u8]) -> TaskResult {
        if self.kind != Kind::Rsa {
            return Err("ENOTSUP: RSA encryption requires an RSA key".into());
        }
        let padding = args["padding"].as_str().unwrap_or("oaep");
        if padding != "oaep" {
            return Err("ENOTSUP: only OAEP padding is supported by this provider".into());
        }
        let hash = args["hash"].as_str().unwrap_or("sha1");
        if !matches!(hash, "sha1" | "sha256" | "sha384" | "sha512") {
            return Err("ENOTSUP: OAEP hash algorithm".into());
        }
        let label = match args.get("label") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                if s.len() > 16 * 1024 {
                    return Err("ERR_OUT_OF_RANGE: OAEP label".into());
                }
                Some(Zeroizing::new(
                    STANDARD
                        .decode(s)
                        .map_err(|_| "EINVAL: OAEP label encoding")?,
                ))
            }
            _ => return Err("EINVAL: OAEP label".into()),
        };
        let label_ref = label.as_deref().map(Vec::as_slice);
        if op == "asym.encrypt" {
            let key = self
                .rsa_public
                .as_ref()
                .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: RSA key unavailable")?;
            body(encrypt_oaep(key, hash, data, label_ref)?)
        } else {
            let key = self
                .rsa_private
                .as_ref()
                .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required")?;
            body(decrypt_oaep(key, hash, data, label_ref)?)
        }
    }
}
fn encrypt_oaep(key: &RsaPublicKey, hash: &str, data: &[u8], label: Option<&[u8]>) -> R<Vec<u8>> {
    let mapped = |e: rsa::Error| match e {
        rsa::Error::MessageTooLong => {
            "ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE: data too large for key size".to_string()
        }
        _ => format!("EIO: RSA OAEP encryption failed: {e}"),
    };
    macro_rules! encrypt {
        ($digest:ty) => {{
            let key = match label {
                Some(label) => EncryptingKey::<$digest>::new_with_label(key.clone(), label),
                None => EncryptingKey::<$digest>::new(key.clone()),
            };
            let mut rng = getrandom::SysRng;
            key.encrypt_with_rng(&mut rng, data).map_err(mapped)
        }};
    }
    match hash {
        "sha1" => encrypt!(sha1_11::Sha1),
        "sha256" => encrypt!(rsa::sha2::Sha256),
        "sha384" => encrypt!(rsa::sha2::Sha384),
        "sha512" => encrypt!(rsa::sha2::Sha512),
        _ => Err("ENOTSUP: OAEP hash algorithm".into()),
    }
}
fn decrypt_oaep(key: &RsaPrivateKey, hash: &str, data: &[u8], label: Option<&[u8]>) -> R<Vec<u8>> {
    let mapped = |e: rsa::Error| match e {
        rsa::Error::Decryption | rsa::Error::InvalidPadLen | rsa::Error::InvalidPaddingScheme => {
            "ERR_OSSL_RSA_OAEP_DECODING_ERROR: OAEP decoding error".to_string()
        }
        _ => format!("ERR_OSSL_RSA_OAEP_DECODING_ERROR: OAEP decoding error ({e})"),
    };
    macro_rules! decrypt {
        ($digest:ty) => {{
            let key = match label {
                Some(label) => DecryptingKey::<$digest>::new_with_label(key.clone(), label),
                None => DecryptingKey::<$digest>::new(key.clone()),
            };
            Decryptor::decrypt(&key, data).map_err(mapped)
        }};
    }
    match hash {
        "sha1" => decrypt!(sha1_11::Sha1),
        "sha256" => decrypt!(rsa::sha2::Sha256),
        "sha384" => decrypt!(rsa::sha2::Sha384),
        "sha512" => decrypt!(rsa::sha2::Sha512),
        _ => Err("ENOTSUP: OAEP hash algorithm".into()),
    }
}
fn pss_salt_valid(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(v) => v.as_i64().is_some_and(|salt| salt >= -2),
    }
}
fn digest_len(hash: &str) -> usize {
    match hash {
        "sha1" => 20,
        "sha256" => 32,
        "sha384" => 48,
        "sha512" => 64,
        _ => 0,
    }
}
fn pss_salt_len(
    key_size: usize,
    hash: &str,
    value: Option<&Value>,
    signing: bool,
) -> R<Option<usize>> {
    let hash_len = digest_len(hash);
    if hash_len == 0 || key_size < hash_len + 2 {
        return Err("ERR_OUT_OF_RANGE: RSA-PSS key too small for digest".into());
    }
    let max_salt = key_size - hash_len - 2;
    match value {
        None | Some(Value::Null) => Ok(if signing { Some(max_salt) } else { None }),
        Some(v) => match v.as_i64() {
            Some(-2) => Ok(if signing { Some(max_salt) } else { None }),
            Some(-1) => Ok(Some(hash_len)),
            Some(salt) if salt >= 0 => {
                let salt = salt as usize;
                if salt > max_salt {
                    return Err("ERR_OUT_OF_RANGE: RSA-PSS salt length".into());
                }
                Ok(Some(salt))
            }
            _ => Err("ERR_OUT_OF_RANGE: RSA-PSS salt length".into()),
        },
    }
}
fn rsa_pss_sign(key: &RsaPrivateKey, hash: &str, data: &[u8], salt: Option<&Value>) -> R<Vec<u8>> {
    let salt_len = pss_salt_len(key.size(), hash, salt, true)?.unwrap_or(0);
    macro_rules! sign {
        ($digest:ty) => {{
            let signing = PssSigningKey::<$digest>::new_with_salt_len(key.clone(), salt_len);
            let mut rng = getrandom::SysRng;
            let sig = signing
                .try_sign_with_rng(&mut rng, data)
                .map_err(|_| "EIO: RSA-PSS signature".to_string())?;
            let bytes: Box<[u8]> = sig.into();
            bytes.into_vec()
        }};
    }
    match hash {
        "sha1" => Ok(sign!(sha1_11::Sha1)),
        "sha256" => Ok(sign!(rsa::sha2::Sha256)),
        "sha384" => Ok(sign!(rsa::sha2::Sha384)),
        "sha512" => Ok(sign!(rsa::sha2::Sha512)),
        _ => Err("ENOTSUP: RSA-PSS hash".into()),
    }
}
fn rsa_pss_verify(
    key: &RsaPublicKey,
    hash: &str,
    data: &[u8],
    sig: &[u8],
    salt: Option<&Value>,
) -> R<bool> {
    let salt_len = pss_salt_len(key.size(), hash, salt, false)?;
    let Ok(signature) = rsa::pss::Signature::try_from(sig) else {
        return Ok(false);
    };
    macro_rules! verify {
        ($digest:ty) => {{
            let verifying = match salt_len {
                Some(len) => PssVerifyingKey::<$digest>::new_with_salt_len(key.clone(), len),
                None => PssVerifyingKey::<$digest>::new_with_auto_salt_len(key.clone()),
            };
            verifying.verify(data, &signature).is_ok()
        }};
    }
    match hash {
        "sha1" => Ok(verify!(sha1_11::Sha1)),
        "sha256" => Ok(verify!(rsa::sha2::Sha256)),
        "sha384" => Ok(verify!(rsa::sha2::Sha384)),
        "sha512" => Ok(verify!(rsa::sha2::Sha512)),
        _ => Err("ENOTSUP: RSA-PSS hash".into()),
    }
}
fn rsa_validate(n: &[u8], e: &[u8]) -> R<()> {
    if n.is_empty() || e.is_empty() || e.len() > 5 {
        return Err(invalid(()));
    }
    let bits = n.len() * 8 - n[0].leading_zeros() as usize;
    let exponent = e.iter().fold(0u64, |v, x| (v << 8) | *x as u64);
    if !(2048..=4096).contains(&bits)
        || n.last().unwrap() & 1 == 0
        || exponent < 3
        || exponent > 0x1_ffff_ffff
        || exponent & 1 == 0
    {
        return Err("ERR_OUT_OF_RANGE: RSA key size or exponent policy".into());
    }
    Ok(())
}
fn wrap_private(kind: Kind, inner: &[u8]) -> R<Zeroizing<Vec<u8>>> {
    Ok(Zeroizing::new(
        PrivateKeyInfo::new(kind.algorithm(), inner)
            .to_der()
            .map_err(invalid)?,
    ))
}
fn from_jwk(raw: &[u8], spec: &Value) -> R<AsymKey> {
    struct WipeJson(Value);
    impl Drop for WipeJson {
        fn drop(&mut self) {
            fn clear(v: &mut Value) {
                match v {
                    Value::String(s) => zeroize::Zeroize::zeroize(s),
                    Value::Array(a) => a.iter_mut().for_each(clear),
                    Value::Object(o) => o.values_mut().for_each(clear),
                    _ => {}
                }
            }
            clear(&mut self.0)
        }
    }
    let parsed = WipeJson(serde_json::from_slice(raw).map_err(invalid)?);
    let j = &parsed.0;
    let private = j.get("d").is_some();
    if spec["algorithm"] != "NODE" {
        if j["ext"] == false && spec["extractable"] == true {
            return Err("EACCES: JWK nonextractable".into());
        }
        if let Some(ops) = j.get("key_ops") {
            let ops = ops.as_array().ok_or("EINVAL: JWK key_ops")?;
            if ops
                .iter()
                .enumerate()
                .any(|(i, v)| !v.is_string() || ops[..i].contains(v))
                || spec["usages"]
                    .as_array()
                    .ok_or("EINVAL: usages")?
                    .iter()
                    .any(|u| !ops.contains(u))
            {
                return Err("EACCES: JWK key usage".into());
            }
        }
        if let Some(alg) = j.get("alg") {
            let expected = match (
                spec["algorithm"].as_str().unwrap_or(""),
                spec["hash"].as_str(),
                spec["curve"].as_str(),
            ) {
                ("RSASSA-PKCS1-V1_5", Some("sha256"), _) => "RS256",
                ("RSASSA-PKCS1-V1_5", Some("sha384"), _) => "RS384",
                ("RSASSA-PKCS1-V1_5", Some("sha512"), _) => "RS512",
                ("RSA-PSS", Some("sha256"), _) => "PS256",
                ("RSA-PSS", Some("sha384"), _) => "PS384",
                ("RSA-PSS", Some("sha512"), _) => "PS512",
                ("RSA-OAEP", Some("sha1"), _) => "RSA-OAEP",
                ("RSA-OAEP", Some("sha256"), _) => "RSA-OAEP-256",
                ("RSA-OAEP", Some("sha384"), _) => "RSA-OAEP-384",
                ("RSA-OAEP", Some("sha512"), _) => "RSA-OAEP-512",
                ("ECDSA", _, Some("P-256")) => "ES256",
                ("ECDSA", _, Some("P-384")) => "ES384",
                ("ED25519", _, _) => "EdDSA",
                ("ECDH", _, Some("P-256")) => "ECDH-ES",
                ("ECDH", _, Some("P-384")) => "ECDH-ES+A256KW",
                ("X25519", _, _) => "ECDH-ES",
                _ => "",
            };
            if alg != expected {
                return Err("EINVAL: JWK algorithm mismatch".into());
            }
        }
        let expected_use = if matches!(
            spec["algorithm"].as_str(),
            Some("RSA-OAEP" | "ECDH" | "X25519")
        ) {
            "enc"
        } else {
            "sig"
        };
        if j.get("use").is_some() && j["use"] != expected_use {
            return Err("EACCES: JWK use".into());
        }
    }
    let get = |n: &str| -> R<Zeroizing<Vec<u8>>> {
        let s = j[n].as_str().ok_or("EINVAL: JWK parameter")?;
        if s.len() > 8192 {
            return Err("ERR_OUT_OF_RANGE: JWK field".into());
        }
        Ok(Zeroizing::new(URL_SAFE_NO_PAD.decode(s).map_err(invalid)?))
    };
    let extractable = spec["extractable"] == true;
    match j["kty"].as_str() {
        Some("RSA") => {
            let n = get("n")?;
            let e = get("e")?;
            rsa_validate(&n, &e)?;
            let n1 = UintRef::new(&n).map_err(invalid)?;
            let e1 = UintRef::new(&e).map_err(invalid)?;
            if !private {
                return AsymKey::from_public(
                    Kind::Rsa,
                    &pkcs1::RsaPublicKey {
                        modulus: n1,
                        public_exponent: e1,
                    }
                    .to_der()
                    .map_err(invalid)?,
                );
            }
            if j.get("oth").is_some() {
                return Err("ENOTSUP: multi-prime RSA".into());
            }
            let (d, p, q, dp, dq, qi) = (
                get("d")?,
                get("p")?,
                get("q")?,
                get("dp")?,
                get("dq")?,
                get("qi")?,
            );
            let k = pkcs1::RsaPrivateKey {
                modulus: n1,
                public_exponent: e1,
                private_exponent: UintRef::new(&d).map_err(invalid)?,
                prime1: UintRef::new(&p).map_err(invalid)?,
                prime2: UintRef::new(&q).map_err(invalid)?,
                exponent1: UintRef::new(&dp).map_err(invalid)?,
                exponent2: UintRef::new(&dq).map_err(invalid)?,
                coefficient: UintRef::new(&qi).map_err(invalid)?,
                other_prime_infos: None,
            };
            AsymKey::from_private(
                Kind::Rsa,
                &wrap_private(Kind::Rsa, &Zeroizing::new(k.to_der().map_err(invalid)?))?,
                extractable,
            )
        }
        Some("EC") => {
            let (kind, n) = match j["crv"].as_str() {
                Some("P-256") => (Kind::P256, 32),
                Some("P-384") => (Kind::P384, 48),
                _ => return Err("ENOTSUP: EC curve".into()),
            };
            let x = get("x")?;
            let y = get("y")?;
            if x.len() != n || y.len() != n {
                return Err(invalid(()));
            }
            let mut point = vec![4];
            point.extend_from_slice(&x);
            point.extend_from_slice(&y);
            if !private {
                return AsymKey::from_public(kind, &point);
            }
            let d = get("d")?;
            if d.len() != n {
                return Err(invalid(()));
            }
            let der = if kind == Kind::P256 {
                p256::SecretKey::from_slice(&d)
                    .map_err(invalid)?
                    .to_pkcs8_der()
                    .map_err(invalid)?
            } else {
                p384::SecretKey::from_slice(&d)
                    .map_err(invalid)?
                    .to_pkcs8_der()
                    .map_err(invalid)?
            };
            let k = AsymKey::from_private(kind, der.as_bytes(), extractable)?;
            if k.public != point {
                return Err(invalid(()));
            }
            Ok(k)
        }
        Some("OKP") if j["crv"] == "Ed25519" => {
            let x = get("x")?;
            if !private {
                return AsymKey::from_public(Kind::Ed25519, &x);
            }
            let d = get("d")?;
            signature::Ed25519KeyPair::from_seed_and_public_key(&d, &x).map_err(invalid)?;
            let inner = Zeroizing::new(
                OctetStringRef::new(&d)
                    .map_err(invalid)?
                    .to_der()
                    .map_err(invalid)?,
            );
            AsymKey::from_private(
                Kind::Ed25519,
                &wrap_private(Kind::Ed25519, &inner)?,
                extractable,
            )
        }
        Some("OKP") if j["crv"] == "X25519" => {
            let x = get("x")?;
            if x.len() != 32 {
                return Err(invalid(()));
            }
            if !private {
                return AsymKey::from_public(Kind::X25519, &x);
            }
            let d = get("d")?;
            if d.len() != 32 {
                return Err(invalid(()));
            }
            let inner = Zeroizing::new(
                OctetStringRef::new(&d)
                    .map_err(invalid)?
                    .to_der()
                    .map_err(invalid)?,
            );
            let k = AsymKey::from_private(
                Kind::X25519,
                &wrap_private(Kind::X25519, &inner)?,
                extractable,
            )?;
            if k.public != x.to_vec() {
                return Err(invalid(()));
            }
            Ok(k)
        }
        _ => Err("ENOTSUP: JWK algorithm".into()),
    }
}
pub(super) fn import(spec: &Value, raw: &[u8]) -> R<AsymKey> {
    if raw.len() > 64 * 1024 {
        return Err("ERR_OUT_OF_RANGE: key input budget".into());
    }
    let format = spec["format"].as_str().ok_or("EINVAL: key format")?;
    let extractable = spec["extractable"] == true;
    let password = match spec.get("passphraseB64").and_then(Value::as_str) {
        Some(encoded) => {
            let decoded = STANDARD.decode(encoded).map_err(|_| "EINVAL: passphrase encoding")?;
            if decoded.len() > 1024 {
                return Err("ERR_OUT_OF_RANGE: passphrase budget".into());
            }
            Some(Zeroizing::new(decoded))
        }
        None => None,
    };
    let decrypt_pkcs8 = |bytes: &[u8]| -> R<Zeroizing<Vec<u8>>> {
        let pw = password
            .as_deref()
            .ok_or("EINVAL: encrypted key requires passphrase")?;
        let info = EncryptedPrivateKeyInfo::from_der(bytes).map_err(invalid)?;
        let doc = info
            .decrypt(pw)
            .map_err(|_| "ERR_OSSL_BAD_DECRYPT: unable to decrypt private key")?;
        Ok(Zeroizing::new(doc.as_bytes().to_vec()))
    };
    let k = if format == "jwk" {
        from_jwk(raw, spec)?
    } else {
        let (typ, decoded) = if format == "pem" {
            let (label, der) = pkcs8::der::pem::decode_vec(raw).map_err(invalid)?;
            let (typ, der) = match label {
                "PRIVATE KEY" => ("pkcs8", Zeroizing::new(der)),
                "ENCRYPTED PRIVATE KEY" => ("pkcs8", decrypt_pkcs8(&der)?),
                "PUBLIC KEY" => ("spki", Zeroizing::new(der)),
                "RSA PRIVATE KEY" => ("pkcs1-private", Zeroizing::new(der)),
                "RSA PUBLIC KEY" => ("pkcs1-public", Zeroizing::new(der)),
                "EC PRIVATE KEY" => ("sec1", Zeroizing::new(der)),
                _ => return Err("ENOTSUP: PEM label".into()),
            };
            (typ, der)
        } else {
            let typ = match format {
                "pkcs1" if spec["type"] == "private" => "pkcs1-private",
                "pkcs1" => "pkcs1-public",
                other => other,
            };
            if typ == "pkcs8" && spec["type"] == "private" && password.is_some() {
                ("pkcs8", decrypt_pkcs8(raw)?)
            } else {
                (typ, Zeroizing::new(raw.to_vec()))
            }
        };
        let bytes = decoded.as_slice();
        match typ {
            "pkcs8" => {
                let p = PrivateKeyInfo::from_der(bytes).map_err(invalid)?;
                AsymKey::from_private(Kind::from_algorithm(p.algorithm)?, bytes, extractable)?
            }
            "spki" => {
                let p = SubjectPublicKeyInfoRef::from_der(bytes).map_err(invalid)?;
                AsymKey::from_public(
                    Kind::from_algorithm(p.algorithm)?,
                    p.subject_public_key
                        .as_bytes()
                        .ok_or("EINVAL: public key bitstring")?,
                )?
            }
            "pkcs1-private" => {
                AsymKey::from_private(Kind::Rsa, &wrap_private(Kind::Rsa, bytes)?, extractable)?
            }
            "pkcs1-public" => AsymKey::from_public(Kind::Rsa, bytes)?,
            "sec1" => {
                // Standalone SEC1 requires an explicit named curve. PKCS#8
                // may omit the inner curve because its outer identifier is authoritative.
                let inner = sec1::EcPrivateKey::from_der(bytes).map_err(invalid)?;
                let kind = match inner.parameters.and_then(|p| p.named_curve()) {
                    Some(P256) => Kind::P256,
                    Some(P384) => Kind::P384,
                    _ => return Err("ENOTSUP: standalone SEC1 named curve required".into()),
                };
                AsymKey::from_private(kind, &wrap_private(kind, bytes)?, extractable)?
            }
            "raw" => {
                let kind = match spec["curve"].as_str() {
                    Some("P-256") => Kind::P256,
                    Some("P-384") => Kind::P384,
                    Some("X25519") => Kind::X25519,
                    _ if spec["algorithm"] == "ED25519" => Kind::Ed25519,
                    _ => return Err("ENOTSUP: raw key curve".into()),
                };
                if spec["type"] == "private" {
                    let der = match kind {
                        Kind::P256 => Zeroizing::new(
                            p256::SecretKey::from_slice(bytes)
                                .map_err(invalid)?
                                .to_pkcs8_der()
                                .map_err(invalid)?
                                .as_bytes()
                                .to_vec(),
                        ),
                        Kind::P384 => Zeroizing::new(
                            p384::SecretKey::from_slice(bytes)
                                .map_err(invalid)?
                                .to_pkcs8_der()
                                .map_err(invalid)?
                                .as_bytes()
                                .to_vec(),
                        ),
                        Kind::X25519 if bytes.len() == 32 => {
                            let inner = Zeroizing::new(
                                OctetStringRef::new(bytes)
                                    .map_err(invalid)?
                                    .to_der()
                                    .map_err(invalid)?,
                            );
                            wrap_private(kind, &inner)?
                        }
                        _ => return Err(invalid(())),
                    };
                    AsymKey::from_private(kind, &der, extractable)?
                } else {
                    AsymKey::from_public(kind, bytes)?
                }
            }
            _ => return Err("ENOTSUP: key format".into()),
        }
    };
    let k = if spec["algorithm"] == "NODE" && spec["type"] == "public" && k.private() {
        k.public_only()
    } else {
        k
    };
    k.check_spec(spec)?;
    Ok(k)
}
pub(super) fn generate(spec: &Value) -> R<Zeroizing<Vec<u8>>> {
    if let Some(bits) = spec["modulusLength"].as_u64() {
        if !(2048..=4096).contains(&bits) {
            return Err("ERR_OUT_OF_RANGE: RSA key size policy 2048-4096".into());
        }
        let exponent = match spec.get("publicExponent") {
            None | Some(Value::Null) => 65_537u64,
            Some(v) => v.as_u64().ok_or("EINVAL: RSA public exponent")?,
        };
        if exponent < 3 || exponent > 0x1_ffff_ffff || exponent % 2 == 0 {
            return Err("ERR_OUT_OF_RANGE: RSA public exponent policy".into());
        }
        use rsa::pkcs8::EncodePrivateKey as _;
        let mut rng = getrandom::SysRng;
        let key = if exponent == 65_537 {
            RsaPrivateKey::new(&mut rng, bits as usize)
        } else {
            RsaPrivateKey::new_with_exp(&mut rng, bits as usize, rsa::BoxedUint::from(exponent))
        }
        .map_err(|e| format!("EIO: RSA key generation failed: {e}"))?;
        let der = key.to_pkcs8_der().map_err(invalid)?;
        return Ok(Zeroizing::new(der.as_bytes().to_vec()));
    }
    let kind = match spec["curve"].as_str() {
        Some("P-256") => Kind::P256,
        Some("P-384") => Kind::P384,
        Some("Ed25519") => Kind::Ed25519,
        Some("X25519") => {
            let mut raw = [0u8; 32];
            SystemRandom::new()
                .fill(&mut raw)
                .map_err(|_| "EIO: random")?;
            let inner = Zeroizing::new(
                OctetStringRef::new(&raw)
                    .map_err(invalid)?
                    .to_der()
                    .map_err(invalid)?,
            );
            return wrap_private(Kind::X25519, &inner);
        }
        _ => return Err("ENOTSUP: key generation algorithm; RSA import supported".into()),
    };
    let rng = SystemRandom::new();
    let d = if kind == Kind::Ed25519 {
        signature::Ed25519KeyPair::generate_pkcs8(&rng).map_err(invalid)?
    } else {
        signature::EcdsaKeyPair::generate_pkcs8(kind.ec_sign(), &rng).map_err(invalid)?
    };
    Ok(Zeroizing::new(d.as_ref().to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expect_err(result: TaskResult, message: &str) -> String {
        match result {
            Ok(_) => panic!("{message}"),
            Err(err) => err,
        }
    }

    fn fixture_key() -> AsymKey {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../tools/node-compat/r7-key-fixtures.json"
        ))
        .expect("r7 fixtures");
        let entry = fixtures["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .find(|e| e["type"] == "rsa")
            .expect("rsa fixture");
        let pem = entry["privatePem"].as_str().expect("privatePem");
        let spec = json!({"algorithm":"NODE","format":"pem","type":"private","extractable":true,"usages":[]});
        import(&spec, pem.as_bytes()).expect("import rsa fixture")
    }

    fn oaep_hash(name: &str) -> Value {
        json!({"padding":"oaep","hash":name})
    }

    #[test]
    fn rsa_oaep_round_trips_all_supported_hashes() {
        let key = fixture_key();
        let public = key.public_only();
        for hash in ["sha1", "sha256", "sha384", "sha512"] {
            let args = oaep_hash(hash);
            let encrypted = public
                .encrypt_or_decrypt("asym.encrypt", &args, b"cavetto-oaep")
                .expect("encrypt")
                .bytes
                .expect("ciphertext bytes");
            assert_eq!(encrypted.len(), 256, "hash={hash}");
            let decrypted = key
                .encrypt_or_decrypt("asym.decrypt", &args, &encrypted)
                .expect("decrypt")
                .bytes
                .expect("plaintext bytes");
            assert_eq!(decrypted, b"cavetto-oaep", "hash={hash}");
        }
    }

    #[test]
    fn rsa_oaep_label_must_match_and_ciphertext_must_be_intact() {
        let key = fixture_key();
        let label = STANDARD.encode(b"context-a");
        let mut args = oaep_hash("sha256");
        args["label"] = json!(label);
        let ciphertext = key
            .encrypt_or_decrypt("asym.encrypt", &args, b"secret")
            .expect("encrypt")
            .bytes
            .expect("ciphertext");
        assert_eq!(
            key.encrypt_or_decrypt("asym.decrypt", &args, &ciphertext)
                .expect("decrypt")
                .bytes
                .expect("plaintext"),
            b"secret"
        );
        let mut wrong = oaep_hash("sha256");
        wrong["label"] = json!(STANDARD.encode(b"context-b"));
        assert!(
            key.encrypt_or_decrypt("asym.decrypt", &wrong, &ciphertext)
                .is_err()
        );
        let mut tampered = ciphertext.clone();
        tampered[0] ^= 0x01;
        let err = expect_err(
            key.encrypt_or_decrypt("asym.decrypt", &args, &tampered),
            "tampered ciphertext must fail",
        );
        assert!(err.contains("OAEP"), "unexpected error: {err}");
    }

    #[test]
    fn rsa_oaep_rejects_oversized_plaintext_and_bad_parameters() {
        let key = fixture_key();
        let args = oaep_hash("sha256");
        let too_long = vec![7u8; 256];
        let err = expect_err(
            key.encrypt_or_decrypt("asym.encrypt", &args, &too_long),
            "oversized plaintext must fail",
        );
        assert!(err.contains("DATA_TOO_LARGE"), "unexpected error: {err}");
        let public = key.public_only();
        let err = expect_err(
            public.encrypt_or_decrypt("asym.decrypt", &args, b"x"),
            "public key cannot decrypt",
        );
        assert!(
            err.contains("private key required"),
            "unexpected error: {err}"
        );
        let err = expect_err(
            key.encrypt_or_decrypt(
                "asym.encrypt",
                &json!({"padding":"oaep","hash":"md5"}),
                b"x",
            ),
            "unsupported hash must fail",
        );
        assert!(err.contains("ENOTSUP"), "unexpected error: {err}");
        let err = expect_err(
            key.encrypt_or_decrypt("asym.encrypt", &json!({"padding":"pkcs1"}), b"x"),
            "unsupported padding must fail",
        );
        assert!(err.contains("ENOTSUP"), "unexpected error: {err}");
    }

    #[test]
    fn rsa_generation_honors_policy_and_supports_weba_oaep_keys() {
        let der =
            generate(&json!({"modulusLength":2048,"publicExponent":65537})).expect("generate");
        let spec = json!({
            "algorithm":"RSA-OAEP","format":"pkcs8","type":"private",
            "hash":"sha256","extractable":true,"usages":["decrypt"]
        });
        let key = import(&spec, &der).expect("import RSA-OAEP private key");
        let public = key.public_only();
        let args = json!({"padding":"oaep","hash":"sha256"});
        let cipher = public
            .encrypt_or_decrypt("asym.encrypt", &args, b"webcrypto")
            .expect("encrypt")
            .bytes
            .expect("ciphertext");
        let plain = key
            .encrypt_or_decrypt("asym.decrypt", &args, &cipher)
            .expect("decrypt")
            .bytes
            .expect("plaintext");
        assert_eq!(plain, b"webcrypto");
        assert!(generate(&json!({"modulusLength":1024})).is_err());
        assert!(generate(&json!({"modulusLength":2048,"publicExponent":2})).is_err());
    }

    #[test]
    fn rsa_pss_supports_hashes_and_salt_lengths() {
        let key = fixture_key();
        let public = key.public_only();
        let data = b"cavetto-pss";
        for hash in ["sha1", "sha256", "sha384", "sha512"] {
            for salt in [json!(-2), json!(-1), json!(0), json!(16)] {
                let args = json!({"padding":"pss","hash":hash,"salt":salt});
                let sig = key
                    .operation("asym.sign", &args, data, &[])
                    .expect("sign")
                    .bytes
                    .expect("signature bytes");
                assert_eq!(sig.len(), 256, "hash={hash} salt={salt}");
                let ok = public
                    .operation("asym.verify", &args, data, &sig)
                    .expect("verify")
                    .value;
                assert_eq!(ok, true, "hash={hash} salt={salt}");
            }
        }
        let args = json!({"padding":"pss","hash":"sha256","salt":16});
        let sig = key
            .operation("asym.sign", &args, data, &[])
            .expect("sign")
            .bytes
            .expect("signature");
        let wrong = json!({"padding":"pss","hash":"sha256","salt":32});
        assert_eq!(
            public
                .operation("asym.verify", &wrong, data, &sig)
                .unwrap()
                .value,
            false
        );
        let mut tampered = sig.clone();
        tampered[100] ^= 0x80;
        assert_eq!(
            public
                .operation("asym.verify", &args, data, &tampered)
                .unwrap()
                .value,
            false
        );
        assert!(
            key.operation(
                "asym.sign",
                &json!({"padding":"pss","hash":"sha256","salt":999}),
                data,
                &[]
            )
            .is_err()
        );
        assert!(
            key.operation(
                "asym.sign",
                &json!({"padding":"pss","hash":"md5","salt":32}),
                data,
                &[]
            )
            .is_err()
        );
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
            .collect()
    }

    #[test]
    fn ecdh_and_x25519_derivation_interoperates_with_node_vectors() {
        let raw: Vec<u8> = (1..=32).collect();
        let spec = json!({"algorithm":"NODE","format":"raw","type":"private","extractable":true,"usages":[],"curve":"P-256"});
        let key = import(&spec, &raw).expect("raw P-256 private key");
        let peer = unhex(
            "04143a2728636b2f346ec09aa499a9f0d6ddf78a5a07d4a0b574c77b5c40e340e53f04afeeedd2cfba032d9ea663ee8f347349ffe5e0ebb2dc47aada1c30affb37",
        );
        let out = key
            .operation("asym.derive", &json!({"length":32}), &peer, &[])
            .expect("P-256 derive")
            .bytes
            .expect("secret");
        assert_eq!(
            out,
            unhex("dbec3121790762d2a0631677892d45b9bf8e63775ee6138621309c92f34ff69a")
        );
        let jwk = br#"{"kty":"OKP","crv":"X25519","x":"Pe1gnMCXrXjYUqOjft7ZVQTJkZQ9I96LhIRR2KFflWE","d":"yOXzFekKbTVw4Uk5yRJ17k5h6PwMovOkLkO2DozIg1Q"}"#;
        let spec = json!({"algorithm":"X25519","format":"jwk","type":"private","extractable":true,"usages":["deriveBits"],"curve":"X25519"});
        let key = import(&spec, jwk).expect("X25519 JWK private key");
        let peer = URL_SAFE_NO_PAD
            .decode("ktE54Ri2Ly0ZZ66NayORMmoWc0u8qOBJDCz6fEoWCls")
            .unwrap();
        let out = key
            .operation("asym.derive", &json!({"length":32}), &peer, &[])
            .expect("X25519 derive")
            .bytes
            .expect("secret");
        assert_eq!(
            out,
            unhex("94cfa1048f21fab660cc564a22edee614fb79dbf83fa87d4ed59b706c33f1f56")
        );
    }
}
