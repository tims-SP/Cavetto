//! Portable asymmetric signing provider. ring and RustCrypto perform private-key signing;
//! RustCrypto DER/curve libraries handle standard key encoding and validation.
//! No custom RSA arithmetic or signature scheme is implemented here.
use super::node_binary::{body, empty, TaskResult};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine as _,
};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use pkcs8::{
    der::{
        asn1::{AnyRef, BitStringRef, OctetStringRef, UintRef},
        Decode, Encode, Tag,
    },
    DecodePrivateKey, EncodePrivateKey, EncryptedPrivateKeyInfo, PrivateKeyInfo,
};
use ring::{
    rand::{SecureRandom as _, SystemRandom},
    signature::{self, KeyPair},
};
use rsa::{
    oaep::{DecryptingKey, EncryptingKey},
    pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey},
    pss::{SigningKey as PssSigningKey, VerifyingKey as PssVerifyingKey},
    signature::{RandomizedSigner as _, Verifier as _},
    traits::{Decryptor, PublicKeyParts as _, RandomizedEncryptor},
    PrivateKey as RsaPrivateKey, PublicKey as RsaPublicKey,
};
use serde_json::{json, Value};
use spki::{AlgorithmIdentifierRef, ObjectIdentifier, SubjectPublicKeyInfoRef};
use zeroize::Zeroizing;

type R<T> = Result<T, String>;
fn invalid<T>(_: T) -> String {
    "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: invalid or unsupported key encoding".into()
}
const RSA_PSS: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.10");
const RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const BP256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.36.3.3.2.8.1.1.7");
const K256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.10");
const P521: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.35");
const P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
#[cfg(target_os = "linux")]
mod dsa_keys;
pub(super) mod spkac;
#[cfg(target_os = "linux")]
mod okp448;
mod kem;
#[cfg(target_os = "linux")]
mod pbes2;
#[cfg(target_os = "linux")]
mod pss_mgf;
#[cfg(target_os = "linux")]
const ED448_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.113");
#[cfg(target_os = "linux")]
const X448_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.111");
const ED: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");
const X25519_OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.110");

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Kind {
    MlKem(kem::Variant),
    #[cfg(target_os = "linux")]
    Dsa,
    Rsa,
    P256,
    P384,
    Brainpool,
    K256,
    P521,
    #[cfg(target_os = "linux")]
    Ed448,
    #[cfg(target_os = "linux")]
    X448,
    Ed25519,
    X25519,
}
impl Kind {
    fn algorithm(self) -> AlgorithmIdentifierRef<'static> {
        let (oid, parameters) = match self {
            #[cfg(target_os = "linux")]
            Self::Dsa => (dsa_keys::OID, None),
            Self::Rsa => (RSA, Some(AnyRef::NULL)),
            Self::P256 => (
                EC,
                Some(AnyRef::new(Tag::ObjectIdentifier, P256.as_bytes()).expect("static OID")),
            ),
            Self::P384 => (
                EC,
                Some(AnyRef::new(Tag::ObjectIdentifier, P384.as_bytes()).expect("static OID")),
            ),
            Self::Brainpool => (
                EC,
                Some(AnyRef::new(Tag::ObjectIdentifier, BP256.as_bytes()).expect("static OID")),
            ),
            Self::K256 => (
                EC,
                Some(AnyRef::new(Tag::ObjectIdentifier, K256.as_bytes()).expect("static OID")),
            ),
            Self::P521 => (
                EC,
                Some(AnyRef::new(Tag::ObjectIdentifier, P521.as_bytes()).expect("static OID")),
            ),
            #[cfg(target_os = "linux")]
            Self::Ed448 => (ED448_OID, None),
            #[cfg(target_os = "linux")]
            Self::X448 => (X448_OID, None),
            Self::Ed25519 => (ED, None),
            Self::X25519 => (X25519_OID, None),
            Self::MlKem(v) => (v.oid(), None),
        };
        AlgorithmIdentifierRef { oid, parameters }
    }
    fn from_algorithm(a: AlgorithmIdentifierRef<'_>) -> R<Self> {
        if a.parameters.is_none() {
            if let Some(v) = kem::Variant::from_oid(a.oid) {
                return Ok(Self::MlKem(v));
            }
        }
        match a.oid {
            RSA if a.parameters.is_none() || a.parameters == Some(AnyRef::NULL) => Ok(Self::Rsa),
            EC => match a
                .parameters
                .and_then(|p| p.decode_as::<ObjectIdentifier>().ok())
            {
                Some(P256) => Ok(Self::P256),
                Some(P384) => Ok(Self::P384),
                Some(BP256) => Ok(Self::Brainpool),
                Some(K256) => Ok(Self::K256),
                Some(P521) => Ok(Self::P521),
                _ => Err("ENOTSUP: EC curve".into()),
            },
            #[cfg(target_os = "linux")]
            ED448_OID if a.parameters.is_none() => Ok(Self::Ed448),
            #[cfg(target_os = "linux")]
            X448_OID if a.parameters.is_none() => Ok(Self::X448),
            ED if a.parameters.is_none() => Ok(Self::Ed25519),
            X25519_OID if a.parameters.is_none() => Ok(Self::X25519),
            _ => Err("ENOTSUP: key algorithm".into()),
        }
    }
    fn name(self) -> &'static str {
        match self {
            #[cfg(target_os = "linux")]
            Self::Dsa => "dsa",
            Self::Rsa => "rsa",
            Self::P256 | Self::P384 | Self::P521 | Self::Brainpool | Self::K256 => "ec",
            #[cfg(target_os = "linux")]
            Self::Ed448 => "ed448",
            #[cfg(target_os = "linux")]
            Self::X448 => "x448",
            Self::Ed25519 => "ed25519",
            Self::X25519 => "x25519",
            Self::MlKem(v) => v.name(),
        }
    }
    fn curve(self) -> &'static str {
        match self {
            Self::P256 => "P-256",
            Self::P384 => "P-384",
            Self::Brainpool => "brainpoolP256r1",
            Self::K256 => "secp256k1",
            Self::P521 => "P-521",
            #[cfg(target_os = "linux")]
            Self::Ed448 => "Ed448",
            #[cfg(target_os = "linux")]
            Self::X448 => "X448",
            Self::Ed25519 => "Ed25519",
            Self::X25519 => "X25519",
            Self::MlKem(v) => v.name(),
            #[cfg(target_os = "linux")]
            Self::Dsa => "",
            Self::Rsa => "",
        }
    }
    fn curve_oid(self) -> R<ObjectIdentifier> {
        match self {
            Self::P256 => Ok(P256),
            Self::P384 => Ok(P384),
            Self::Brainpool => Ok(BP256),
            Self::K256 => Ok(K256),
            Self::P521 => Ok(P521),
            _ => Err(invalid(())),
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
    MlKem(Zeroizing<[u8; 64]>),
    MlKemExpanded(Zeroizing<Vec<u8>>),
    #[cfg(target_os = "linux")]
    Dsa(Box<dsa::SigningKey>),
    Rsa,
    Ec(signature::EcdsaKeyPair),
    Brainpool,
    K256,
    P521,
    #[cfg(target_os = "linux")]
    Okp448(okp448::Key),
    Ed(signature::Ed25519KeyPair),
    X25519,
}
enum Agreement {
    P256(p256::SecretKey),
    P384(p384::SecretKey),
    K256(k256::SecretKey),
    Brainpool(bp256::r1::SecretKey),
    P521(p521::SecretKey),
    X25519(x25519_dalek::StaticSecret),
}
pub(super) struct AsymKey {
    kind: Kind,
    public: Vec<u8>,
    private: Option<Private>,
    export_der: Option<Zeroizing<Vec<u8>>>,
    // A restricted public key must never be reinterpreted as unrestricted
    // RSA. Preserve its complete SubjectPublicKeyInfo, including parameters.
    pss_spki: Option<Vec<u8>>,
    rsa_public: Option<RsaPublicKey>,
    rsa_private: Option<RsaPrivateKey>,
    agreement: Option<Agreement>,
}
// Encode restrictions in the key itself, so they survive export, import,
// public-key derivation, worker cloning and subsequent operation checks.
fn pss_pkcs8(der: &[u8], spec: &Value, bits: usize) -> R<Zeroizing<Vec<u8>>> {
    let hash = spec["hash"].as_str().ok_or("EINVAL: RSA-PSS digest")?;
    let salt = spec["saltLength"]
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .ok_or("EINVAL: RSA-PSS salt length")?;
    pss_salt_len(
        (bits - 1).div_ceil(8),
        hash,
        Some(&spec["saltLength"]),
        true,
    )?;
    let params = match hash {
        "sha256" => pkcs1::RsaPssParams::new::<sha2::Sha256>(salt),
        "sha384" => pkcs1::RsaPssParams::new::<sha2::Sha384>(salt),
        "sha512" => pkcs1::RsaPssParams::new::<sha2::Sha512>(salt),
        _ => return Err("ENOTSUP: RSA-PSS digest".into()),
    }
    .to_der()
    .map_err(invalid)?;
    let algorithm = AlgorithmIdentifierRef {
        oid: RSA_PSS,
        parameters: Some(AnyRef::from_der(&params).map_err(invalid)?),
    };
    let plain = PrivateKeyInfo::from_der(der).map_err(invalid)?;
    Ok(Zeroizing::new(
        PrivateKeyInfo::new(algorithm, plain.private_key)
            .to_der()
            .map_err(invalid)?,
    ))
}

fn pss_private(der: &[u8], info: &PrivateKeyInfo<'_>, extractable: bool) -> R<AsymKey> {
    if info.public_key.is_some() {
        return Err(invalid(()));
    }
    let plain = wrap_private(Kind::Rsa, info.private_key)?;
    let mut key = AsymKey::from_private(Kind::Rsa, &plain, false)?;
    let spki = SubjectPublicKeyInfoRef {
        algorithm: info.algorithm,
        subject_public_key: BitStringRef::new(0, &key.public).map_err(invalid)?,
    }
    .to_der()
    .map_err(invalid)?;
    if info.algorithm.parameters.is_some() {
        pss_details(&spki).ok_or_else(|| invalid(()))?;
    }
    key.pss_spki = Some(spki);
    key.export_der = extractable.then(|| Zeroizing::new(der.to_vec()));
    Ok(key)
}

// A negative or oversized salt length cannot describe a usable PSS key.
// Node exposes the public modulus and exponent for inspection in this
// case. Decode each field as DER and never create an operational handle.
#[cfg(target_os = "linux")]
fn unusable_pss_salt(params: AnyRef<'_>) -> bool {
    use pkcs8::der::{Reader, TagMode::Explicit, TagNumber};
    params.sequence(|reader| {
        let _: Option<AlgorithmIdentifierRef<'_>> = reader.context_specific(TagNumber::N0, Explicit)?;
        let _: Option<spki::AlgorithmIdentifier<AlgorithmIdentifierRef<'_>>> =
            reader.context_specific(TagNumber::N1, Explicit)?;
        let salt: Option<i128> = reader.context_specific(TagNumber::N2, Explicit)?;
        let _: Option<pkcs1::TrailerField> = reader.context_specific(TagNumber::N3, Explicit)?;
        Ok(salt.is_some_and(|length| length < 0 || length > i128::from(u32::MAX)))
    }).unwrap_or(false)
}

fn pss_details(spki: &[u8]) -> Option<Value> {
    fn hash_name(oid: ObjectIdentifier) -> Option<&'static str> {
        match oid.to_string().as_str() {
            "1.3.14.3.2.26" => Some("sha1"),
            "2.16.840.1.101.3.4.2.4" => Some("sha224"),
            "2.16.840.1.101.3.4.2.1" => Some("sha256"),
            "2.16.840.1.101.3.4.2.2" => Some("sha384"),
            "2.16.840.1.101.3.4.2.3" => Some("sha512"),
            _ => None,
        }
    }
    let info = SubjectPublicKeyInfoRef::from_der(spki).ok()?;
    let params = info.algorithm.parameters?;
    let pss = params.decode_as::<pkcs1::RsaPssParams<'_>>().ok()?;
    if pss.mask_gen.oid != ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.8") {
        return None;
    }
    let hash = hash_name(pss.hash.oid)?;
    let mgf = hash_name(pss.mask_gen.parameters?.oid)?;
    Some(json!({"hashAlgorithm":hash,"mgf1HashAlgorithm":mgf,"saltLength":pss.salt_len}))
}

fn agreement_signature_error(hash: &str) -> String {
    if hash.is_empty() {
        "ENOTSUP: no default digest".into()
    } else {
        "ENOTSUP: operation not supported for this keytype".into()
    }
}

impl AsymKey {
    // Node accepts legacy PKCS#1 encodings for inspecting public metadata.
    // Only validated keys receive a provider handle for cryptographic use.
    #[cfg(target_os = "linux")]
    fn parse_node_rsa_public(bytes: &[u8]) -> R<Self> {
        use x509_parser::der_parser::ber::{parse_ber_sequence, BerObjectContent};
        let (_, object) = parse_ber_sequence(bytes).map_err(invalid)?;
        let [n, e] = object.as_sequence().map_err(invalid)?.as_slice() else {
            return Err(invalid(()));
        };
        if n.header.is_constructed() || e.header.is_constructed() {
            return Err(invalid(()));
        }
        let (BerObjectContent::Integer(n), BerObjectContent::Integer(e)) = (&n.content, &e.content)
        else {
            return Err(invalid(()));
        };
        let public = pkcs1::RsaPublicKey {
            modulus: UintRef::new(n).map_err(invalid)?,
            public_exponent: UintRef::new(if e.is_empty() { &[0] } else { e }).map_err(invalid)?,
        }
        .to_der()
        .map_err(invalid)?;
        let key = pkcs1::RsaPublicKey::from_der(&public).map_err(invalid)?;
        let (n, e) = (key.modulus.as_bytes(), key.public_exponent.as_bytes());
        if n.is_empty() || e.len() > 5 || n.len() > 512 {
            return Err(invalid(()));
        }
        if rsa_validate(n, e).is_ok() {
            return Self::from_public(Kind::Rsa, &public);
        }
        Ok(Self {
            kind: Kind::Rsa,
            public,
            private: None,
            export_der: None,
            pss_spki: None,
            rsa_public: None,
            rsa_private: None,
            agreement: None,
        })
    }

    fn from_public(kind: Kind, raw: &[u8]) -> R<Self> {
        let public = match kind {
            Kind::MlKem(v) => v.validate(raw)?,
            #[cfg(target_os = "linux")]
            Kind::Dsa => return Err(invalid(())),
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
            Kind::Brainpool => bp256::elliptic_curve::PublicKey::<bp256::BrainpoolP256r1>::from_sec1_bytes(raw)
                .map_err(invalid)?
                .to_sec1_bytes()
                .into_vec(),
            Kind::K256 => k256::PublicKey::from_sec1_bytes(raw)
                .map_err(invalid)?
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
            Kind::P521 => p521::PublicKey::from_sec1_bytes(raw)
                .map_err(invalid)?
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
            #[cfg(target_os = "linux")]
            Kind::Ed448 | Kind::X448 => {
                okp448::public(kind, raw)?;
                raw.to_vec()
            }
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
            pss_spki: None,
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
        if matches!(kind, Kind::P256 | Kind::P384 | Kind::P521 | Kind::Brainpool | Kind::K256) {
            let inner = sec1::EcPrivateKey::from_der(p.private_key).map_err(invalid)?;
            let expected = kind.curve_oid()?;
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
            Kind::MlKem(v) => v.private(der, p.private_key)?,
            #[cfg(target_os = "linux")]
            Kind::Dsa => return Err(invalid(())),
            Kind::Rsa => {
                let parsed = pkcs1::RsaPrivateKey::from_der(p.private_key).map_err(invalid)?;
                if parsed.other_prime_infos.is_some() {
                    return Err("ENOTSUP: multi-prime RSA".into());
                }
                rsa_validate(parsed.modulus.as_bytes(), parsed.public_exponent.as_bytes())?;
                use rsa::pkcs1::{EncodeRsaPrivateKey as _, EncodeRsaPublicKey as _};
                let rsa_key =
                    RsaPrivateKey::from_pkcs1_der(p.private_key).map_err(|_| invalid(()))?;
                rsa_key.validate().map_err(|_| invalid(()))?;
                // The decoder derives CRT fields. Reject non-canonical or
                // inconsistent input instead of silently repairing a key.
                use subtle::ConstantTimeEq as _;
                let encoded = rsa_key.to_pkcs1_der().map_err(invalid)?;
                if !bool::from(encoded.as_bytes().ct_eq(p.private_key)) {
                    return Err(invalid(()));
                }
                let pubkey = rsa_key
                    .to_public_key()
                    .to_pkcs1_der()
                    .map_err(invalid)?
                    .as_bytes()
                    .to_vec();
                rsa_private = Some(rsa_key);
                (
                    Private::Rsa,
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
            Kind::Brainpool => {
                use bp256::pkcs8::{DecodePrivateKey as _, EncodePrivateKey as _};
                let key = bp256::r1::SecretKey::from_pkcs8_der(der).map_err(invalid)?;
                let public = key.public_key().to_sec1_bytes().into_vec();
                let der = Zeroizing::new(key.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec());
                agreement = Some(Agreement::Brainpool(key));
                (Private::Brainpool, public, der)
            }
            Kind::K256 => {
                let s = k256::SecretKey::from_pkcs8_der(der).map_err(invalid)?;
                let q = s.public_key().to_encoded_point(false);
                let der = Zeroizing::new(s.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec());
                agreement = Some(Agreement::K256(s));
                (Private::K256, q.as_bytes().to_vec(), der)
            }
            Kind::P521 => {
                let s = p521::SecretKey::from_pkcs8_der(der).map_err(invalid)?;
                let q = s.public_key().to_encoded_point(false);
                let der = Zeroizing::new(s.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec());
                agreement = Some(Agreement::P521(s));
                (Private::P521, q.as_bytes().to_vec(), der)
            }
            #[cfg(target_os = "linux")]
            Kind::Ed448 | Kind::X448 => {
                let raw = OctetStringRef::from_der(p.private_key).map_err(invalid)?;
                let (key, public) = okp448::private(kind, raw.as_bytes())?;
                let der = wrap_private(kind, p.private_key)?;
                (Private::Okp448(key), public, der)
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
            pss_spki: None,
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
            pss_spki: self.pss_spki.clone(),
            rsa_public: self.rsa_public.clone(),
            rsa_private: None,
            agreement: None,
        }
    }
    pub(super) fn equals(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.pss_spki == other.pss_spki
            && self.private() == other.private()
            && self.public == other.public
    }
    pub(super) fn weight(&self) -> usize {
        // Conservative accounting includes parsed provider state, not merely DER.
        2048 + self.public.len() * 8
            + self.pss_spki.as_ref().map_or(0, Vec::len)
            + self.export_der.as_ref().map_or(0, |v| v.len() * 2)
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
                let mut result = self
                    .pss_spki
                    .as_deref()
                    .and_then(pss_details)
                    .unwrap_or_else(|| json!({}));
                result["modulusLength"] = json!(bits);
                result["publicExponent"] = json!(e);
                result
            }
            #[cfg(target_os = "linux")]
            Kind::Dsa => dsa_keys::details(&self.public).unwrap_or_else(|_| json!({})),
            Kind::P256 => json!({"namedCurve":"prime256v1"}),
            Kind::P384 => json!({"namedCurve":"secp384r1"}),
            Kind::Brainpool => json!({"namedCurve":"brainpoolP256r1"}),
            Kind::K256 => json!({"namedCurve":"secp256k1"}),
            Kind::P521 => json!({"namedCurve":"secp521r1"}),
            #[cfg(target_os = "linux")]
            Kind::Ed448 | Kind::X448 => json!({}),
            Kind::Ed25519 => json!({}),
            Kind::X25519 | Kind::MlKem(_) => json!({}),
        };
        json!({"type":if self.private(){"private"}else{"public"},"kind":if self.pss_spki.is_some() { "rsa-pss" } else { self.kind.name() },"curve":self.kind.curve(),"details":details})
    }
    pub(super) fn check_spec(&self, spec: &Value) -> R<()> {
        let t = spec["type"].as_str().unwrap_or("any");
        if t != "any" && t != if self.private() { "private" } else { "public" } {
            return Err(invalid(()));
        }
        let algorithm = spec["algorithm"].as_str().unwrap_or("NODE");
        if self.kind == Kind::Rsa && self.rsa_public.is_none() && algorithm != "NODE" {
            return Err(invalid(()));
        }
        if self.pss_spki.is_some() && algorithm != "NODE" {
            return Err("ENOTSUP: restricted RSA-PSS key conversion".into());
        }
        let valid = match algorithm {
            "NODE" => true,
            "RSASSA-PKCS1-V1_5" | "RSA-PSS" | "RSA-OAEP" => {
                let hash = spec["hash"].as_str().unwrap_or("");
                self.kind == Kind::Rsa
                    && (sha2_or_sha3_digest(hash) || hash == "sha1")
            }
            "ECDSA" => {
                matches!(self.kind, Kind::P256 | Kind::P384 | Kind::P521)
                    && spec["curve"] == self.kind.curve()
            }
            #[cfg(target_os = "linux")]
            "ED448" => self.kind == Kind::Ed448,
            #[cfg(target_os = "linux")]
            "X448" => self.kind == Kind::X448,
            "ED25519" => self.kind == Kind::Ed25519,
            "ECDH" => {
                matches!(self.kind, Kind::P256 | Kind::P384 | Kind::P521)
                    && spec["curve"] == self.kind.curve()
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
                ("ECDH" | "X25519" | "X448", true) => &["deriveBits", "deriveKey"],
                ("ECDH" | "X25519" | "X448", false) => &[],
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
        if self.pss_spki.is_some() && format == "jwk" {
            return Err("ERR_CRYPTO_JWK_UNSUPPORTED_KEY_TYPE: RSA-PSS".into());
        }
        if self.pss_spki.is_some()
            && (!matches!(format, "pem" | "der")
                || !matches!((self.private(), typ), (true, "pkcs8") | (false, "spki")))
        {
            return Err("ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS: restricted RSA-PSS keys require SPKI or PKCS#8".into());
        }
        if cipher.is_some() || passphrase_b64.is_some() {
            let encoded = passphrase_b64.ok_or("EINVAL: encrypted export requires passphrase")?;
            let cipher = cipher.ok_or("EINVAL: encrypted export requires cipher")?;
            if !matches!(cipher, "aes-256-cbc" | "aes-128-cbc")
                && !(cfg!(target_os = "linux") && cipher == "aes-128-ecb")
            {
                return Err("ENOTSUP: encrypted key export cipher".into());
            }
            let password = Zeroizing::new(
                STANDARD
                    .decode(encoded)
                    .map_err(|_| "EINVAL: passphrase encoding")?,
            );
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
            let encrypt_cbc = || -> R<Vec<u8>> {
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
                Ok(doc.as_bytes().to_vec())
            };
            #[cfg(target_os = "linux")]
            let encrypted = if cipher == "aes-128-ecb" {
                pbes2::encode(der, &password).map_err(invalid)?
            } else {
                encrypt_cbc()?
            };
            #[cfg(not(target_os = "linux"))]
            let encrypted = encrypt_cbc()?;
            return match format {
                "der" => body(encrypted),
                "pem" => body(
                    pkcs8::der::pem::encode_string(
                        "ENCRYPTED PRIVATE KEY",
                        pkcs8::der::pem::LineEnding::LF,
                        &encrypted,
                    )
                    .map_err(invalid)?
                    .into_bytes(),
                ),
                _ => Err("ENOTSUP: key export encoding".into()),
            };
        }
        if typ == "raw-seed" || (format == "jwk" && matches!(self.private, Some(Private::MlKemExpanded(_)))) {
            if let Some(Private::MlKem(seed)) = &self.private {
                if self.export_der.is_none() {
                    return Err("EACCES: key is nonextractable".into());
                }
                return body(seed.to_vec());
            }
            return Err("ERR_CRYPTO_OPERATION_FAILED: key does not have an available seed".into());
        }
        if format == "jwk" {
            return body(serde_json::to_vec(&self.jwk()?).map_err(invalid)?);
        }
        if !self.private()
            && typ == "raw-compressed"
            && matches!(self.kind, Kind::P256 | Kind::P384 | Kind::P521 | Kind::K256 | Kind::Brainpool)
        {
            let raw = if self.kind == Kind::Brainpool {
                use elliptic_curve::sec1::ToSec1Point;
                elliptic_curve::PublicKey::<bp256::BrainpoolP256r1>::from_sec1_bytes(&self.public)
                    .map_err(invalid)?
                    .to_sec1_point(true)
                    .as_bytes()
                    .to_vec()
            } else if self.kind == Kind::P256 {
                p256::PublicKey::from_sec1_bytes(&self.public)
                    .map_err(invalid)?
                    .to_encoded_point(true)
                    .as_bytes()
                    .to_vec()
            } else if self.kind == Kind::K256 {
                k256::PublicKey::from_sec1_bytes(&self.public)
                    .map_err(invalid)?
                    .to_encoded_point(true)
                    .as_bytes()
                    .to_vec()
            } else if self.kind == Kind::P521 {
                p521::PublicKey::from_sec1_bytes(&self.public)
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
                Some(Agreement::K256(s)) => s.to_bytes().to_vec(),
                Some(Agreement::Brainpool(s)) => s.to_bytes().to_vec(),
                Some(Agreement::P521(s)) => s.to_bytes().to_vec(),
                Some(Agreement::X25519(s)) => Zeroizing::new(s.to_bytes().to_vec()).to_vec(),
                None => {
                    let der = self
                        .export_der
                        .as_deref()
                        .ok_or("EACCES: key is nonextractable")?;
                    let info = PrivateKeyInfo::from_der(der).map_err(invalid)?;
                    OctetStringRef::from_der(info.private_key)
                        .map_err(invalid)?
                        .as_bytes()
                        .to_vec()
                }
            };
            return match format {
                "der" | "raw" => body(raw),
                _ => Err("ENOTSUP: key export encoding".into()),
            };
        }
        let (label, der) = match (self.private(), typ) {
            #[cfg(target_os = "linux")]
            (false, "spki") if self.kind == Kind::Dsa => {
                ("PUBLIC KEY", Zeroizing::new(self.public.clone()))
            }
            (false, "spki") if self.pss_spki.is_some() => (
                "PUBLIC KEY",
                Zeroizing::new(self.pss_spki.clone().ok_or_else(|| invalid(()))?),
            ),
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
            (true, "sec1")
                if matches!(self.kind, Kind::P256 | Kind::P384 | Kind::P521 | Kind::Brainpool | Kind::K256) =>
            {
                let v = self
                    .export_der
                    .as_ref()
                    .ok_or("EACCES: key is nonextractable")?;
                let p = PrivateKeyInfo::from_der(v).map_err(invalid)?;
                let mut inner = sec1::EcPrivateKey::from_der(p.private_key).map_err(invalid)?;
                inner.parameters = Some(sec1::EcParameters::NamedCurve(self.kind.curve_oid()?));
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
            Kind::MlKem(v) => json!({"kty":"AKP","alg":v.name().to_ascii_uppercase(),"pub":b(&self.public)}),
            Kind::Rsa => {
                let k = pkcs1::RsaPublicKey::from_der(&self.public).map_err(invalid)?;
                json!({"kty":"RSA","n":b(k.modulus.as_bytes()),"e":b(k.public_exponent.as_bytes())})
            }
            #[cfg(target_os = "linux")]
            Kind::Dsa => return Err("ERR_CRYPTO_JWK_UNSUPPORTED_KEY_TYPE: DSA".into()),
            Kind::Brainpool => {
                return Err("ERR_CRYPTO_JWK_UNSUPPORTED_CURVE: Unsupported JWK EC curve: brainpoolP256r1.".into());
            }
            Kind::P256 | Kind::P384 | Kind::P521 | Kind::K256 => {
                let n = (self.public.len() - 1) / 2;
                json!({"kty":"EC","crv":self.kind.curve(),"x":b(&self.public[1..1+n]),"y":b(&self.public[1+n..])})
            }
            #[cfg(target_os = "linux")]
            Kind::Ed448 | Kind::X448 => {
                json!({"kty":"OKP","crv":self.kind.curve(),"x":b(&self.public)})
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
                #[cfg(target_os = "linux")]
                Kind::Dsa => return Err("ERR_CRYPTO_JWK_UNSUPPORTED_KEY_TYPE: DSA".into()),
                Kind::Brainpool => return Err(invalid(())),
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
                Kind::K256 => {
                    j["d"] = json!(b(&k256::SecretKey::from_pkcs8_der(der)
                        .map_err(invalid)?
                        .to_bytes()))
                }
                Kind::P521 => {
                    j["d"] = json!(b(&p521::SecretKey::from_pkcs8_der(der)
                        .map_err(invalid)?
                        .to_bytes()))
                }
                #[cfg(target_os = "linux")]
                Kind::Ed448 | Kind::X448 => {
                    let p = PrivateKeyInfo::from_der(der).map_err(invalid)?;
                    j["d"] = json!(b(OctetStringRef::from_der(p.private_key)
                        .map_err(invalid)?
                        .as_bytes()))
                }
                Kind::Ed25519 => {
                    let p = PrivateKeyInfo::from_der(der).map_err(invalid)?;
                    j["d"] = json!(b(OctetStringRef::from_der(p.private_key)
                        .map_err(invalid)?
                        .as_bytes()))
                }
                Kind::MlKem(_) => match &self.private {
                    Some(Private::MlKem(seed)) => j["priv"] = json!(b(seed.as_ref())),
                    _ => return Err(invalid(())),
                },
                Kind::X25519 => match &self.agreement {
                    Some(Agreement::X25519(s)) => j["d"] = json!(b(&s.to_bytes())),
                    _ => return Err("EACCES: key is nonextractable".into()),
                },
            }
        }
        Ok(j)
    }
    pub(super) fn operation(&self, op: &str, args: &Value, data: &[u8], sig: &[u8]) -> TaskResult {
        if matches!(op, "asym.encapsulate" | "asym.decapsulate") {
            return kem::operation(self, op, data);
        }
        #[cfg(target_os = "linux")]
        if self.kind == Kind::Dsa {
            return dsa_keys::operation(self, op, args, data, sig);
        }
        if self.kind == Kind::Rsa {
            self.operational_rsa_public()?;
        }
        if let Some(spki) = &self.pss_spki {
            if !matches!(op, "asym.sign" | "asym.verify") || args["padding"] != "pss" {
                return Err("EINVAL: illegal or unsupported padding mode".into());
            }
            // Absent parameters denote a PSS-only key with no digest or
            // salt constraint. An explicit sequence uses its encoded defaults.
            if SubjectPublicKeyInfoRef::from_der(spki)
                .map_err(invalid)?
                .algorithm
                .parameters
                .is_some()
            {
                let details = pss_details(spki).ok_or_else(|| invalid(()))?;
                let hash = args["hash"].as_str().ok_or("EINVAL: RSA-PSS digest")?;
                let key = self.rsa_public.as_ref().ok_or_else(|| invalid(()))?;
                let minimum = details["saltLength"]
                    .as_u64()
                    .ok_or("EINVAL: RSA-PSS salt length")? as usize;
                let length = pss_salt_len(
                    pss_encoded_len(key),
                    hash,
                    args.get("salt"),
                    op == "asym.sign",
                )?;
                if length.is_some_and(|n| n < minimum) {
                    return Err("EINVAL: pss saltlen too small".into());
                }
                if details["hashAlgorithm"] != hash {
                    return Err("EINVAL: digest not allowed".into());
                }
                if details["mgf1HashAlgorithm"] != hash {
                    #[cfg(target_os = "linux")]
                    {
                        let mgf = details["mgf1HashAlgorithm"].as_str().ok_or_else(|| invalid(()))?;
                        let exact = pss_salt_len(pss_encoded_len(key), hash, args.get("salt"), true)?
                            .ok_or("EINVAL: RSA-PSS salt length")?;
                        if exact < minimum {
                            return Err("EINVAL: pss saltlen too small".into());
                        }
                        let lengths = [exact, minimum];
                        return pss_mgf::operation(
                            self, hash, mgf, if length.is_none() { &lengths } else { &lengths[..1] },
                            data, (op == "asym.verify").then_some(sig),
                        );
                    }
                    #[cfg(not(target_os = "linux"))]
                    return Err("ENOTSUP: independent RSA-PSS MGF1 digest".into());
                }
                if !sha2_or_sha3_digest(hash) {
                    return Err("ENOTSUP: restricted RSA-PSS digest".into());
                }
                if op == "asym.verify" {
                    // An implicit length accepts the declared minimum or the
                    // provider's default signing length, both checked explicitly.
                    if length.is_none()
                        && rsa_pss_verify(key, hash, data, sig, Some(&json!(minimum)))?
                    {
                        return empty(json!(true));
                    }
                    let exact = pss_salt_len(pss_encoded_len(key), hash, args.get("salt"), true)?
                        .ok_or("EINVAL: RSA-PSS salt length")?;
                    return empty(json!(
                        exact >= minimum
                            && rsa_pss_verify(key, hash, data, sig, Some(&json!(exact)))?
                    ));
                }
            }
        }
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
            #[cfg(target_os = "linux")]
            Kind::Dsa => false,
            Kind::Rsa if padding == "pss" => {
                (sha2_or_sha3_digest(hash) || hash == "sha1") && pss_salt_valid(args.get("salt"))
            }
            Kind::Rsa => padding == "pkcs1" && sha2_or_sha3_digest(hash),
            Kind::Brainpool => false,
            Kind::P256 | Kind::P384 | Kind::P521 | Kind::K256 => {
                sha2_or_sha3_digest(hash) && matches!(encoding, "der" | "p1363")
            }
            #[cfg(target_os = "linux")]
            Kind::Ed448 => hash.is_empty(),
            Kind::Ed25519 => hash.is_empty(),
            #[cfg(target_os = "linux")]
            Kind::X448 => return Err(agreement_signature_error(hash)),
            Kind::X25519 | Kind::MlKem(_) => return Err(agreement_signature_error(hash)),
        };
        if !valid {
            return Err("ENOTSUP: signature algorithm or padding parameters".into());
        }
        if matches!(self.kind, Kind::P521 | Kind::K256)
            || (self.kind == Kind::P256 && hash != "sha256")
            || (self.kind == Kind::P384 && hash != "sha384")
        {
            return self.ec_signature(hash, encoding, sign, data, sig);
        }
        if sign {
            let k = self
                .private
                .as_ref()
                .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required")?;
            let rng = SystemRandom::new();
            let out = match k {
                Private::MlKem(_) | Private::MlKemExpanded(_) => return Err(agreement_signature_error(hash)),
                Private::Rsa => {
                    let key = self
                        .rsa_private
                        .as_ref()
                        .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: RSA key unavailable")?;
                    if padding == "pss" {
                        rsa_pss_sign(key, hash, data, args.get("salt"))?
                    } else {
                        rsa_pkcs1_sign(key, hash, data)?
                    }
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
                #[cfg(target_os = "linux")]
                Private::Dsa(_) => return Err(invalid(())),
                Private::Ed(k) => k.sign(data).as_ref().to_vec(),
                #[cfg(target_os = "linux")]
                Private::Okp448(key) => return okp448::sign(key, data),
                Private::Brainpool | Private::X25519 | Private::P521 | Private::K256 => {
                    return Err("ENOTSUP: signature algorithm".into())
                }
            };
            body(out)
        } else if self.kind == Kind::Rsa {
            let key = self.rsa_public.as_ref().ok_or_else(|| invalid(()))?;
            let verified = if padding == "pss" {
                rsa_pss_verify(key, hash, data, sig, args.get("salt"))?
            } else {
                rsa_pkcs1_verify(key, hash, data, sig)?
            };
            empty(json!(verified))
        } else {
            let alg: &dyn signature::VerificationAlgorithm =
                match (self.kind, padding, hash, encoding) {
                    (Kind::P256, _, _, "der") => &signature::ECDSA_P256_SHA256_ASN1,
                    (Kind::P256, _, _, "p1363") => &signature::ECDSA_P256_SHA256_FIXED,
                    (Kind::P384, _, _, "der") => &signature::ECDSA_P384_SHA384_ASN1,
                    (Kind::P384, _, _, "p1363") => &signature::ECDSA_P384_SHA384_FIXED,
                    #[cfg(target_os = "linux")]
                    (Kind::Ed448, _, _, _) => return okp448::verify(&self.public, data, sig),
                    (Kind::Ed25519, _, _, _) => &signature::ED25519,
                    _ => unreachable!(
                        "validated (kind, padding, hash, encoding) combinations are exhaustive"
                    ),
                };
            empty(json!(signature::UnparsedPublicKey::new(alg, &self.public)
                .verify(data, sig)
                .is_ok()))
        }
    }
    fn ec_signature(
        &self,
        hash: &str,
        encoding: &str,
        sign: bool,
        data: &[u8],
        sig: &[u8],
    ) -> TaskResult {
        use p521::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
        use sha2::Digest as _;
        let mut digest = match hash {
            "sha256" => sha2::Sha256::digest(data).to_vec(),
            "sha384" => sha2::Sha384::digest(data).to_vec(),
            "sha512" => sha2::Sha512::digest(data).to_vec(),
            "sha3256" => sha3::Sha3_256::digest(data).to_vec(),
            "sha3384" => sha3::Sha3_384::digest(data).to_vec(),
            "sha3512" => sha3::Sha3_512::digest(data).to_vec(),
            _ => return Err(invalid(())),
        };
        // SEC1 treats a short digest as an unsigned, left-zero-extended
        // integer. RustCrypto requires at least half a field element.
        if self.kind == Kind::P521 && digest.len() == 32 {
            let mut padded = vec![0; 66];
            padded[34..].copy_from_slice(&digest);
            digest = padded;
        }
        macro_rules! provider {
            ($curve:ident, $variant:ident) => {{
                use $curve::ecdsa::{Signature, SigningKey, VerifyingKey};
                if sign {
                    let Some(Agreement::$variant(secret)) = &self.agreement else {
                        return Err(
                            "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required".into()
                        );
                    };
                    let key = SigningKey::from_slice(&secret.to_bytes()).map_err(invalid)?;
                    let signature: Signature = key.sign_prehash(&digest).map_err(invalid)?;
                    body(if encoding == "der" {
                        signature.to_der().as_bytes().to_vec()
                    } else {
                        signature.to_bytes().to_vec()
                    })
                } else {
                    let key = VerifyingKey::from_sec1_bytes(&self.public).map_err(invalid)?;
                    let signature = if encoding == "der" {
                        Signature::from_der(sig)
                    } else {
                        Signature::from_slice(sig)
                    };
                    empty(json!(
                        signature.is_ok_and(|s| key.verify_prehash(&digest, &s).is_ok())
                    ))
                }
            }};
        }
        match self.kind {
            Kind::P256 => provider!(p256, P256),
            Kind::P384 => provider!(p384, P384),
            Kind::K256 => provider!(k256, K256),
            Kind::P521 => provider!(p521, P521),
            _ => Err(invalid(())),
        }
    }
    fn derive(&self, args: &Value, peer: &[u8]) -> TaskResult {
        #[cfg(target_os = "linux")]
        if self.kind == Kind::X448 {
            let Some(Private::Okp448(key)) = &self.private else {
                return Err("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required".into());
            };
            return okp448::derive(key, peer, args["length"].as_u64().unwrap_or(0));
        }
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
            Some(Agreement::Brainpool(s)) => {
                let p = elliptic_curve::PublicKey::<bp256::BrainpoolP256r1>::from_sec1_bytes(peer)
                    .map_err(invalid)?;
                elliptic_curve::ecdh::diffie_hellman(s.to_nonzero_scalar(), p.as_affine())
                    .raw_secret_bytes()
                    .to_vec()
            }
            Some(Agreement::K256(s)) => {
                let p = k256::PublicKey::from_sec1_bytes(peer).map_err(invalid)?;
                k256::elliptic_curve::ecdh::diffie_hellman(s.to_nonzero_scalar(), p.as_affine())
                    .raw_secret_bytes()
                    .to_vec()
            }
            Some(Agreement::P521(s)) => {
                let p = p521::PublicKey::from_sec1_bytes(peer).map_err(invalid)?;
                p521::elliptic_curve::ecdh::diffie_hellman(s.to_nonzero_scalar(), p.as_affine())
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
    fn operational_rsa_public(&self) -> R<&RsaPublicKey> {
        let key = self.rsa_public.as_ref().ok_or_else(|| invalid(()))?;
        if key.n().bit_width() < 2048 {
            return Err("ERR_OUT_OF_RANGE: RSA operation requires at least 2048 bits".into());
        }
        Ok(key)
    }

    // Node's privateEncrypt/publicDecrypt are PKCS#1 signature recovery
    // operations. They are distinct from the OAEP encryption API below.
    #[cfg(target_os = "linux")]
    pub(super) fn rsa_recovery(&self, sign: bool, data: &[u8]) -> TaskResult {
        if self.pss_spki.is_some() {
            return Err("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: unrestricted RSA key required".into());
        }
        let key = self.operational_rsa_public()?;
        let size = key.size();
        if (sign && data.len() > size.saturating_sub(11)) || (!sign && data.len() != size) {
            return Err("ERR_OUT_OF_RANGE: RSA input length".into());
        }
        let scheme = rsa::Pkcs1v15Sign::new_unprefixed();
        let failure = "ERR_OSSL_RSA_OPERATION_FAILED: RSA signature recovery failed";
        if sign {
            let private = self
                .rsa_private
                .as_ref()
                .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required")?;
            return body(
                private
                    .sign_with_rng(&mut getrandom::SysRng, scheme, data)
                    .map_err(|_| failure)?,
            );
        }
        // Recover only a candidate message from the public signature. Never
        // expose the encoded representative. Require a full library verification
        // of the original signature, including all padding, before returning it.
        let signature =
            rsa::BoxedUint::from_be_slice(data, (size * 8) as u32).map_err(|_| failure)?;
        let encoded = rsa::hazmat::rsa_encrypt(key, &signature)
            .map_err(|_| failure)?
            .to_be_bytes();
        let message = encoded
            .get(10..)
            .and_then(|tail| tail.iter().position(|&b| b == 0).map(|i| &tail[i + 1..]))
            .ok_or(failure)?;
        key.verify(scheme, message, data).map_err(|_| failure)?;
        body(message.to_vec())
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
        if hash != "sha1" && !sha2_or_sha3_digest(hash) {
            return Err("ENOTSUP: OAEP hash algorithm".into());
        }
        let mgf = args["mgf1Hash"].as_str().unwrap_or(hash);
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
            body(encrypt_oaep(key, hash, mgf, data, label_ref)?)
        } else {
            let key = self
                .rsa_private
                .as_ref()
                .ok_or("ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE: private key required")?;
            body(decrypt_oaep(key, hash, mgf, data, label_ref)?)
        }
    }
}
// RustCrypto's OAEP adapter accepts a distinct MGF1 digest. Dispatch both
// choices explicitly so a requested digest is never silently ignored.
macro_rules! oaep_mask {
    ($apply:ident, $digest:ty, $mgf:expr) => {
        match $mgf {
            "sha1" => $apply!($digest, sha1_11::Sha1),
            "sha256" => $apply!($digest, rsa::sha2::Sha256),
            "sha3256" => $apply!($digest, sha3_12::Sha3_256),
            "sha384" => $apply!($digest, rsa::sha2::Sha384),
            "sha3384" => $apply!($digest, sha3_12::Sha3_384),
            "sha512" => $apply!($digest, rsa::sha2::Sha512),
            "sha3512" => $apply!($digest, sha3_12::Sha3_512),
            _ => Err("ERR_OSSL_EVP_INVALID_DIGEST: MGF1 hash".into()),
        }
    };
}
fn encrypt_oaep(
    key: &RsaPublicKey,
    hash: &str,
    mgf: &str,
    data: &[u8],
    label: Option<&[u8]>,
) -> R<Vec<u8>> {
    let mapped = |e: rsa::Error| match e {
        rsa::Error::MessageTooLong => {
            "ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE: data too large for key size".to_string()
        }
        _ => format!("EIO: RSA OAEP encryption failed: {e}"),
    };
    macro_rules! encrypt {
        ($digest:ty, $mask:ty) => {{
            let key = match label {
                Some(label) => EncryptingKey::<$digest, $mask>::new_with_label(key.clone(), label),
                None => EncryptingKey::<$digest, $mask>::new(key.clone()),
            };
            let mut rng = getrandom::SysRng;
            key.encrypt_with_rng(&mut rng, data).map_err(mapped)
        }};
    }
    match hash {
        "sha1" => oaep_mask!(encrypt, sha1_11::Sha1, mgf),
        "sha256" => oaep_mask!(encrypt, rsa::sha2::Sha256, mgf),
        "sha3256" => oaep_mask!(encrypt, sha3_12::Sha3_256, mgf),
        "sha384" => oaep_mask!(encrypt, rsa::sha2::Sha384, mgf),
        "sha3384" => oaep_mask!(encrypt, sha3_12::Sha3_384, mgf),
        "sha512" => oaep_mask!(encrypt, rsa::sha2::Sha512, mgf),
        "sha3512" => oaep_mask!(encrypt, sha3_12::Sha3_512, mgf),
        _ => Err("ENOTSUP: OAEP hash algorithm".into()),
    }
}
fn decrypt_oaep(
    key: &RsaPrivateKey,
    hash: &str,
    mgf: &str,
    data: &[u8],
    label: Option<&[u8]>,
) -> R<Vec<u8>> {
    let mapped = |e: rsa::Error| match e {
        rsa::Error::Decryption | rsa::Error::InvalidPadLen | rsa::Error::InvalidPaddingScheme => {
            "ERR_OSSL_RSA_OAEP_DECODING_ERROR: OAEP decoding error".to_string()
        }
        _ => format!("ERR_OSSL_RSA_OAEP_DECODING_ERROR: OAEP decoding error ({e})"),
    };
    macro_rules! decrypt {
        ($digest:ty, $mask:ty) => {{
            let key = match label {
                Some(label) => DecryptingKey::<$digest, $mask>::new_with_label(key.clone(), label),
                None => DecryptingKey::<$digest, $mask>::new(key.clone()),
            };
            Decryptor::decrypt(&key, data).map_err(mapped)
        }};
    }
    match hash {
        "sha1" => oaep_mask!(decrypt, sha1_11::Sha1, mgf),
        "sha256" => oaep_mask!(decrypt, rsa::sha2::Sha256, mgf),
        "sha3256" => oaep_mask!(decrypt, sha3_12::Sha3_256, mgf),
        "sha384" => oaep_mask!(decrypt, rsa::sha2::Sha384, mgf),
        "sha3384" => oaep_mask!(decrypt, sha3_12::Sha3_384, mgf),
        "sha512" => oaep_mask!(decrypt, rsa::sha2::Sha512, mgf),
        "sha3512" => oaep_mask!(decrypt, sha3_12::Sha3_512, mgf),
        _ => Err("ENOTSUP: OAEP hash algorithm".into()),
    }
}
fn pss_salt_valid(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(v) => v.as_i64().is_some_and(|salt| salt >= -2),
    }
}
fn sha2_or_sha3_digest(hash: &str) -> bool {
    matches!(
        hash,
        "sha256" | "sha384" | "sha512" | "sha3256" | "sha3384" | "sha3512"
    )
}
fn digest_len(hash: &str) -> usize {
    match hash {
        "sha1" => 20,
        "sha256" | "sha3256" => 32,
        "sha384" | "sha3384" => 48,
        "sha512" | "sha3512" => 64,
        _ => 0,
    }
}
// RFC 8017 uses emBits = modBits - 1. A 2049-bit key has a 257-byte
// signature but only 256 bytes available to the PSS encoding.
fn pss_encoded_len(key: &impl rsa::traits::PublicKeyParts) -> usize {
    (key.n().bit_width() as usize - 1).div_ceil(8)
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
fn rsa_pkcs1_verify(key: &RsaPublicKey, hash: &str, data: &[u8], sig: &[u8]) -> R<bool> {
    use rsa::{
        pkcs1v15::{Signature, VerifyingKey},
        sha2::{Sha256, Sha384, Sha512},
    };
    if sig.len() != key.size() {
        return Ok(false);
    }
    let Ok(signature) = Signature::try_from(sig) else {
        return Ok(false);
    };
    macro_rules! verify {
        ($digest:ty) => {{
            VerifyingKey::<$digest>::new(key.clone())
                .verify(data, &signature)
                .is_ok()
        }};
    }
    match hash {
        "sha256" => Ok(verify!(Sha256)),
        "sha384" => Ok(verify!(Sha384)),
        "sha512" => Ok(verify!(Sha512)),
        "sha3256" => Ok(verify!(sha3_12::Sha3_256)),
        "sha3384" => Ok(verify!(sha3_12::Sha3_384)),
        "sha3512" => Ok(verify!(sha3_12::Sha3_512)),
        _ => Err("ENOTSUP: RSA PKCS#1 hash".into()),
    }
}

fn rsa_pkcs1_sign(key: &RsaPrivateKey, hash: &str, data: &[u8]) -> R<Vec<u8>> {
    use rsa::{
        pkcs1v15::SigningKey,
        sha2::{Sha256, Sha384, Sha512},
    };
    macro_rules! sign {
        ($digest:ty) => {{
            let sig = SigningKey::<$digest>::new(key.clone())
                .try_sign_with_rng(&mut getrandom::SysRng, data)
                .map_err(|_| "EIO: RSA signature")?;
            let bytes: Box<[u8]> = sig.into();
            Ok(bytes.into_vec())
        }};
    }
    match hash {
        "sha256" => sign!(Sha256),
        "sha3256" => sign!(sha3_12::Sha3_256),
        "sha384" => sign!(Sha384),
        "sha3384" => sign!(sha3_12::Sha3_384),
        "sha512" => sign!(Sha512),
        "sha3512" => sign!(sha3_12::Sha3_512),
        _ => Err("ENOTSUP: RSA PKCS#1 hash".into()),
    }
}
fn rsa_pss_sign(key: &RsaPrivateKey, hash: &str, data: &[u8], salt: Option<&Value>) -> R<Vec<u8>> {
    let salt_len = pss_salt_len(pss_encoded_len(key), hash, salt, true)?.unwrap_or(0);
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
        "sha3256" => Ok(sign!(sha3_12::Sha3_256)),
        "sha384" => Ok(sign!(rsa::sha2::Sha384)),
        "sha3384" => Ok(sign!(sha3_12::Sha3_384)),
        "sha512" => Ok(sign!(rsa::sha2::Sha512)),
        "sha3512" => Ok(sign!(sha3_12::Sha3_512)),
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
    if sig.len() != key.size() {
        return Ok(false);
    }
    let salt_len = pss_salt_len(pss_encoded_len(key), hash, salt, false)?;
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
        "sha3256" => Ok(verify!(sha3_12::Sha3_256)),
        "sha384" => Ok(verify!(rsa::sha2::Sha384)),
        "sha3384" => Ok(verify!(sha3_12::Sha3_384)),
        "sha512" => Ok(verify!(rsa::sha2::Sha512)),
        "sha3512" => Ok(verify!(sha3_12::Sha3_512)),
        _ => Err("ENOTSUP: RSA-PSS hash".into()),
    }
}
fn rsa_validate(n: &[u8], e: &[u8]) -> R<()> {
    if n.is_empty() || e.is_empty() || e.len() > 5 {
        return Err(invalid(()));
    }
    let bits = n.len() * 8 - n[0].leading_zeros() as usize;
    let exponent = e.iter().fold(0u64, |v, x| (v << 8) | *x as u64);
    // Parsing for WebCrypto import/export uses the provider's supported
    // encodings. Keep the stricter size policy for operations and generation.
    if !(RsaPublicKey::MIN_SIZE..=4096).contains(&bits)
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
    if j["kty"] == "AKP" && spec["algorithm"] == "NODE" {
        let variant = j["alg"].as_str().and_then(kem::Variant::parse).ok_or_else(|| invalid(()))?;
        if j["alg"] != variant.name().to_ascii_uppercase() {
            return Err(invalid(()));
        }
        let public = URL_SAFE_NO_PAD.decode(j["pub"].as_str().ok_or_else(|| invalid(()))?).map_err(invalid)?;
        let kind = Kind::MlKem(variant);
        if let Some(raw) = j.get("priv") {
            let seed = Zeroizing::new(URL_SAFE_NO_PAD.decode(raw.as_str().ok_or_else(|| invalid(()))?).map_err(invalid)?);
            let der = variant.encode_seed(&seed)?;
            let key = AsymKey::from_private(kind, &der, spec["extractable"] == true)?;
            if key.public != public {
                return Err(invalid(()));
            }
            return Ok(key);
        }
        return AsymKey::from_public(kind, &public);
    }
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
                ("RSASSA-PKCS1-V1_5", Some("sha1"), _) => "RS1",
                ("RSA-PSS", Some("sha1"), _) => "PS1",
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
                ("ECDSA", _, Some("P-521")) => "ES512",
                ("ED25519" | "ED448", _, _) => "EdDSA",
                ("ECDH", _, Some("P-256")) => "ECDH-ES",
                ("ECDH", _, Some("P-384")) => "ECDH-ES+A256KW",
                ("X25519" | "X448", _, _) => "ECDH-ES",
                _ => "",
            };
            if expected.is_empty() || alg != expected {
                return Err("EINVAL: JWK algorithm mismatch".into());
            }
        }
        let expected_use = if matches!(
            spec["algorithm"].as_str(),
            Some("RSA-OAEP" | "ECDH" | "X25519" | "X448")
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
                Some("secp256k1") => (Kind::K256, 32),
                Some("P-521") => (Kind::P521, 66),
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
            } else if kind == Kind::K256 {
                k256::SecretKey::from_slice(&d)
                    .map_err(invalid)?
                    .to_pkcs8_der()
                    .map_err(invalid)?
            } else if kind == Kind::P521 {
                p521::SecretKey::from_slice(&d)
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
        #[cfg(target_os = "linux")]
        Some("OKP") if j["crv"] == "Ed448" || j["crv"] == "X448" => {
            let kind = if j["crv"] == "Ed448" {
                Kind::Ed448
            } else {
                Kind::X448
            };
            let x = get("x")?;
            if !private {
                return AsymKey::from_public(kind, &x);
            }
            let d = get("d")?;
            let inner = Zeroizing::new(
                OctetStringRef::new(&d)
                    .map_err(invalid)?
                    .to_der()
                    .map_err(invalid)?,
            );
            let key = AsymKey::from_private(kind, &wrap_private(kind, &inner)?, extractable)?;
            if key.public != *x {
                return Err(invalid(()));
            }
            Ok(key)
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
            let decoded = STANDARD
                .decode(encoded)
                .map_err(|_| "EINVAL: passphrase encoding")?;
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
        let info = EncryptedPrivateKeyInfo::from_der(bytes);
        #[cfg(target_os = "linux")]
        if info.is_err() {
            return pbes2::decode(bytes, pw)
                .map_err(|_| "ERR_OSSL_BAD_DECRYPT: unable to decrypt private key".into());
        }
        let info = info.map_err(invalid)?;
        let doc = info
            .decrypt(pw)
            .map_err(|_| "ERR_OSSL_BAD_DECRYPT: unable to decrypt private key")?;
        Ok(Zeroizing::new(doc.as_bytes().to_vec()))
    };
    let k = if format == "jwk" {
        from_jwk(raw, spec)?
    } else {
        let (typ, decoded) = if format == "pem" {
            // A PEM file can contain comments or additional objects. Read
            // the first complete block and retain the decoder's label checks.
            let mut offset = 0;
            let mut start = None;
            let mut block = raw;
            for line in raw.split_inclusive(|&c| c == b'\n') {
                if start.is_none() && line.starts_with(b"-----BEGIN ") {
                    start = Some(offset);
                }
                offset += line.len();
                if let Some(pos) = start {
                    if line.starts_with(b"-----END ") {
                        block = &raw[pos..offset];
                        break;
                    }
                }
            }
            let (label, der) = pkcs8::der::pem::decode_vec(block).map_err(invalid)?;
            let (typ, der) = match label {
                "PRIVATE KEY" => ("pkcs8", Zeroizing::new(der)),
                "ENCRYPTED PRIVATE KEY" => ("pkcs8", decrypt_pkcs8(&der)?),
                "PUBLIC KEY" => ("spki", Zeroizing::new(der)),
                #[cfg(target_os = "linux")]
                "CERTIFICATE" if spec["type"] == "public" && spec["algorithm"] == "NODE" => {
                    let (rest, cert) =
                        x509_parser::parse_x509_certificate(&der).map_err(invalid)?;
                    if !rest.is_empty() {
                        return Err(invalid(()));
                    }
                    ("spki", Zeroizing::new(cert.public_key().raw.to_vec()))
                }
                #[cfg(target_os = "linux")]
                "DSA PRIVATE KEY" => ("dsa-private", Zeroizing::new(der)),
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
            #[cfg(target_os = "linux")]
            "dsa-private" => dsa_keys::traditional(bytes, extractable)?,
            "pkcs8" => {
                let p = PrivateKeyInfo::from_der(bytes).map_err(invalid)?;
                #[cfg(target_os = "linux")]
                if p.algorithm.oid == dsa_keys::OID {
                    let key = dsa_keys::private(bytes, extractable)?;
                    return finish_import(key, spec);
                }
                if p.algorithm.oid == RSA_PSS {
                    pss_private(bytes, &p, extractable)?
                } else {
                    AsymKey::from_private(Kind::from_algorithm(p.algorithm)?, bytes, extractable)?
                }
            }
            "spki" => {
                let p = SubjectPublicKeyInfoRef::from_der(bytes).map_err(invalid)?;
                #[cfg(target_os = "linux")]
                if p.algorithm.oid == dsa_keys::OID {
                    return finish_import(dsa_keys::public(bytes)?, spec);
                }
                let raw = p
                    .subject_public_key
                    .as_bytes()
                    .ok_or("EINVAL: public key bitstring")?;
                if p.algorithm.oid == RSA_PSS {
                    #[cfg(target_os = "linux")]
                    {
                        let mut key = AsymKey::from_public(Kind::Rsa, raw)?;
                        if let Some(params) = p.algorithm.parameters {
                            if pss_details(bytes).is_none() {
                                if !unusable_pss_salt(params) {
                                    return Err(invalid(()));
                                }
                                key.rsa_public = None;
                            }
                        }
                        key.pss_spki = Some(bytes.to_vec());
                        key
                    }
                    #[cfg(not(target_os = "linux"))]
                    return Err("ENOTSUP: restricted RSA-PSS public key".into());
                } else {
                    AsymKey::from_public(Kind::from_algorithm(p.algorithm)?, raw)?
                }
            }
            "pkcs1-private" => {
                AsymKey::from_private(Kind::Rsa, &wrap_private(Kind::Rsa, bytes)?, extractable)?
            }
            "pkcs1-public" => {
                #[cfg(target_os = "linux")]
                let public = AsymKey::parse_node_rsa_public(bytes);
                #[cfg(not(target_os = "linux"))]
                let public = {
                    use pkcs8::der::{Reader, SliceReader};
                    let mut reader = SliceReader::new(bytes).map_err(invalid)?;
                    reader
                        .decode::<pkcs1::RsaPublicKey<'_>>()
                        .map_err(invalid)
                        .and_then(|k| {
                            AsymKey::from_public(Kind::Rsa, &k.to_der().map_err(invalid)?)
                        })
                };
                match public {
                    Ok(key) => key,
                    // DER has no label. Node also accepts a PKCS#1 private key
                    // as input when asked to derive the matching public key.
                    Err(_) if format == "pkcs1" => {
                        let der = wrap_private(Kind::Rsa, bytes)?;
                        AsymKey::from_private(Kind::Rsa, &der, false)?.public_only()
                    }
                    Err(error) => return Err(error),
                }
            }
            "sec1" => {
                // Standalone SEC1 requires an explicit named curve. PKCS#8
                // may omit the inner curve because its outer identifier is authoritative.
                let inner = sec1::EcPrivateKey::from_der(bytes).map_err(invalid)?;
                let kind = match inner.parameters.and_then(|p| p.named_curve()) {
                    Some(P256) => Kind::P256,
                    Some(P384) => Kind::P384,
                    Some(BP256) => Kind::Brainpool,
                    Some(K256) => Kind::K256,
                    Some(P521) => Kind::P521,
                    _ => return Err("ENOTSUP: standalone SEC1 named curve required".into()),
                };
                AsymKey::from_private(kind, &wrap_private(kind, bytes)?, extractable)?
            }
            "raw-seed" if spec["algorithm"] == "NODE" && spec["type"] == "private" => {
                let v = spec["curve"].as_str().and_then(kem::Variant::parse).ok_or_else(|| invalid(()))?;
                let der = v.encode_seed(bytes)?;
                AsymKey::from_private(Kind::MlKem(v), &der, extractable)?
            }
            "raw" => {
                let kind = match spec["curve"].as_str() {
                    Some("P-256") => Kind::P256,
                    Some("P-384") => Kind::P384,
                    Some("secp256k1") => Kind::K256,
                    Some("brainpoolP256r1") if spec["algorithm"] == "NODE" => Kind::Brainpool,
                    Some("P-521") => Kind::P521,
                    #[cfg(target_os = "linux")]
                    Some("Ed448") => Kind::Ed448,
                    #[cfg(target_os = "linux")]
                    Some("X448") => Kind::X448,
                    Some("X25519") => Kind::X25519,
                    Some("Ed25519") if spec["algorithm"] == "NODE" => Kind::Ed25519,
                    _ if spec["algorithm"] == "ED25519" => Kind::Ed25519,
                    Some(name) if spec["algorithm"] == "NODE" => Kind::MlKem(
                        kem::Variant::parse(name).ok_or("ENOTSUP: raw key curve")?,
                    ),
                    _ => return Err("ENOTSUP: raw key curve".into()),
                };
                if spec["type"] == "private" {
                    let der = match kind {
                        Kind::Brainpool => {
                            use bp256::pkcs8::EncodePrivateKey as _;
                            let secret = bp256::r1::SecretKey::from_slice(bytes).map_err(invalid)?;
                            Zeroizing::new(secret.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec())
                        }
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
                        Kind::K256 => Zeroizing::new(
                            k256::SecretKey::from_slice(bytes)
                                .map_err(invalid)?
                                .to_pkcs8_der()
                                .map_err(invalid)?
                                .as_bytes()
                                .to_vec(),
                        ),
                        Kind::P521 => Zeroizing::new(
                            p521::SecretKey::from_slice(bytes)
                                .map_err(invalid)?
                                .to_pkcs8_der()
                                .map_err(invalid)?
                                .as_bytes()
                                .to_vec(),
                        ),
                        #[cfg(target_os = "linux")]
                        Kind::X448 | Kind::Ed448 if spec["algorithm"] == "NODE" => {
                            let inner = Zeroizing::new(
                                OctetStringRef::new(bytes)
                                    .map_err(invalid)?
                                    .to_der()
                                    .map_err(invalid)?,
                            );
                            wrap_private(kind, &inner)?
                        }
                        Kind::X25519 | Kind::Ed25519 if bytes.len() == 32 => {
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
    finish_import(k, spec)
}
fn finish_import(k: AsymKey, spec: &Value) -> R<AsymKey> {
    let k = if spec["algorithm"] == "NODE" && spec["type"] == "public" && k.private() {
        k.public_only()
    } else {
        k
    };
    k.check_spec(spec)?;
    Ok(k)
}
pub(super) fn generate(spec: &Value) -> R<Zeroizing<Vec<u8>>> {
    if let Some(v) = spec["curve"].as_str().and_then(kem::Variant::parse) {
        return v.generate();
    }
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
        {
            use rsa::pkcs8::EncodePrivateKey as _;
            let mut rng = getrandom::SysRng;
            let key = if exponent == 65_537 {
                RsaPrivateKey::new(&mut rng, bits as usize)
            } else {
                RsaPrivateKey::new_with_exp(&mut rng, bits as usize, rsa::BoxedUint::from(exponent))
            }
            .map_err(|e| format!("EIO: RSA key generation failed: {e}"))?;
            let der = key.to_pkcs8_der().map_err(invalid)?;
            if let Some(pss) = spec.get("pss") {
                return pss_pkcs8(der.as_bytes(), pss, bits as usize);
            }
            return Ok(Zeroizing::new(der.as_bytes().to_vec()));
        }
    }
    let kind = match spec["curve"].as_str() {
        Some("P-256") => Kind::P256,
        Some("P-384") => Kind::P384,
        Some("brainpoolP256r1") => {
            use bp256::{elliptic_curve::Generate as _, pkcs8::EncodePrivateKey as _};
            let key = bp256::r1::SecretKey::try_generate().map_err(invalid)?;
            return Ok(Zeroizing::new(key.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec()));
        }
        Some("secp256k1") => {
            let key = k256::SecretKey::random(&mut k256::elliptic_curve::rand_core::OsRng);
            return Ok(Zeroizing::new(
                key.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec(),
            ));
        }
        Some("P-521") => {
            let key = p521::SecretKey::random(&mut p521::elliptic_curve::rand_core::OsRng);
            return Ok(Zeroizing::new(
                key.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec(),
            ));
        }
        #[cfg(target_os = "linux")]
        Some(curve @ ("Ed448" | "X448")) => return okp448::generate(curve),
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

    #[cfg(target_os = "linux")]
    #[test]
    fn encrypted_pkcs8_roundtrip_rejects_invalid_input() {
        let key = fixture_key();
        let der = key.export_der.as_deref().expect("extractable fixture");
        let ciphertext = pbes2::encode(der, b"test password").expect("encode PKCS#8");
        let second = pbes2::encode(der, b"test password").expect("fresh salt");
        assert_ne!(ciphertext, second);
        let decoded = pbes2::decode(&ciphertext, b"test password").expect("decode PKCS#8");
        assert!(decoded.as_slice() == der.as_slice());
        assert!(pbes2::decode(&ciphertext, b"wrong").is_err());
        assert!(pbes2::decode(&ciphertext[1..], b"test password").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ed448_invalid_point_never_verifies() {
        let mut identity = [0; 57];
        identity[0] = 1;
        let mut sig = [0; 114];
        sig[0] = 1;
        let key = AsymKey::from_public(Kind::Ed448, &identity).expect("Ed448 encoding");
        let result = key.operation("asym.verify", &json!({}), b"message", &sig).expect("verify");
        assert_eq!(result.value, json!(false));
        assert!(AsymKey::from_public(Kind::Ed448, &identity[..56]).is_err());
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
        assert!(key
            .encrypt_or_decrypt("asym.decrypt", &wrong, &ciphertext)
            .is_err());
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
        assert!(key
            .operation(
                "asym.sign",
                &json!({"padding":"pss","hash":"sha256","salt":999}),
                data,
                &[]
            )
            .is_err());
        assert!(key
            .operation(
                "asym.sign",
                &json!({"padding":"pss","hash":"md5","salt":32}),
                data,
                &[]
            )
            .is_err());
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
