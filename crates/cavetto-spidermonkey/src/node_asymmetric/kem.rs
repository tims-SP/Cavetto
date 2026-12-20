//! Node KEM adapters. The providers perform all key validation, encapsulation
//! and decapsulation. Only the returned shared key and ciphertext cross JSAPI.
use super::{body, invalid, Agreement, AsymKey, Kind, ObjectIdentifier, Private, TaskResult, R};
use hpke::{kem, Deserializable, Kem, Serializable};
use ml_kem::{
    kem::{Decapsulate, Encapsulate, KeyExport},
    pkcs8::{DecodePrivateKey, EncodePrivateKey},
};
use rand::SeedableRng;
use zeroize::Zeroizing;

const ENCAP: &str = "ERR_CRYPTO_OPERATION_FAILED: Failed to perform encapsulation";
const DECAP: &str = "ERR_CRYPTO_OPERATION_FAILED: Failed to perform decapsulation";

fn seed() -> R<Zeroizing<[u8; 32]>> {
    let mut bytes = Zeroizing::new([0; 32]);
    super::super::node_crypto::fill(bytes.as_mut())?;
    Ok(bytes)
}

// One binary result for either the synchronous bridge or a worker completion.
// No key bytes are serialized as JSON. The JS adapter splits the two buffers.
fn pair(secret: &[u8], ciphertext: &[u8]) -> TaskResult {
    let size = u16::try_from(secret.len()).map_err(|_| ENCAP)?;
    let mut out = Vec::with_capacity(2 + secret.len() + ciphertext.len());
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(secret);
    out.extend_from_slice(ciphertext);
    body(out)
}

fn encap<K: Kem>(public: &[u8]) -> TaskResult {
    use hpke::rand_core::SeedableRng as _;
    let pk = K::PublicKey::from_bytes(public).map_err(|_| ENCAP)?;
    let mut rng = rand_chacha::ChaCha20Rng::from_seed(*seed()?);
    let (secret, ct) = K::encap(&pk, None, &mut rng).map_err(|_| ENCAP)?;
    pair(&secret.0, &ct.to_bytes())
}
fn decap<K: Kem>(private: &[u8], data: &[u8]) -> TaskResult {
    let sk = K::PrivateKey::from_bytes(private).map_err(|_| DECAP)?;
    let ct = K::EncappedKey::from_bytes(data).map_err(|_| DECAP)?;
    let secret = K::decap(&sk, None, &ct).map_err(|_| DECAP)?;
    body(secret.0.to_vec())
}

pub(super) fn operation(key: &AsymKey, op: &str, data: &[u8]) -> TaskResult {
    if op == "asym.encapsulate" {
        return match key.kind {
            Kind::P256 => encap::<kem::DhP256HkdfSha256>(&key.public),
            Kind::P384 => encap::<kem::DhP384HkdfSha384>(&key.public),
            Kind::P521 => encap::<kem::DhP521HkdfSha512>(&key.public),
            Kind::X25519 => encap::<kem::X25519HkdfSha256>(&key.public),
            Kind::MlKem(v) => v.encapsulate(&key.public),
            _ => Err(ENCAP.into()),
        };
    }
    if let (Kind::MlKem(v), Some(private)) = (key.kind, &key.private) {
        return v.decapsulate(private, data);
    }
    match &key.agreement {
        Some(Agreement::P256(k)) => {
            decap::<kem::DhP256HkdfSha256>(&Zeroizing::new(k.to_bytes())[..], data)
        }
        Some(Agreement::P384(k)) => {
            decap::<kem::DhP384HkdfSha384>(&Zeroizing::new(k.to_bytes())[..], data)
        }
        Some(Agreement::P521(k)) => {
            decap::<kem::DhP521HkdfSha512>(&Zeroizing::new(k.to_bytes())[..], data)
        }
        Some(Agreement::X25519(k)) => decap::<kem::X25519HkdfSha256>(k.as_bytes(), data),
        _ => Err(DECAP.into()),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Variant {
    K512,
    K768,
    K1024,
}

// Dispatch to the concrete RustCrypto type so its key and ciphertext lengths
// are checked by the same implementation that performs the operation.
macro_rules! provider {
    ($v:expr, $body:block) => {
        match $v {
            Variant::K512 => {
                use ml_kem::ml_kem_512 as scheme;
                $body
            }
            Variant::K768 => {
                use ml_kem::ml_kem_768 as scheme;
                $body
            }
            Variant::K1024 => {
                use ml_kem::ml_kem_1024 as scheme;
                $body
            }
        }
    };
}

impl Variant {
    pub(super) fn oid(self) -> ObjectIdentifier {
        match self {
            Self::K512 => ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.4.1"),
            Self::K768 => ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.4.2"),
            Self::K1024 => ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.4.3"),
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::K512 => "ml-kem-512",
            Self::K768 => "ml-kem-768",
            Self::K1024 => "ml-kem-1024",
        }
    }
    pub(super) fn parse(name: &str) -> Option<Self> {
        [Self::K512, Self::K768, Self::K1024]
            .into_iter()
            .find(|v| name.eq_ignore_ascii_case(v.name()))
    }
    pub(super) fn from_oid(oid: ObjectIdentifier) -> Option<Self> {
        [Self::K512, Self::K768, Self::K1024]
            .into_iter()
            .find(|v| v.oid() == oid)
    }
    pub(super) fn validate(self, raw: &[u8]) -> R<Vec<u8>> {
        provider!(self, {
            let pk =
                scheme::EncapsulationKey::new(raw.try_into().map_err(invalid)?).map_err(invalid)?;
            Ok(pk.to_bytes().to_vec())
        })
    }
    // Node also imports the expanded and combined PKCS#8 encodings.
    // Only accept a combined key if both encodings identify the same key.
    #[allow(deprecated)] // Interoperability with the expanded ML-KEM key format.
    pub(super) fn private(
        self,
        der: &[u8],
        inner: &[u8],
    ) -> R<(Private, Vec<u8>, Zeroizing<Vec<u8>>)> {
        use ml_kem::ExpandedKeyEncoding;
        use pkcs8::der::{
            asn1::{OctetStringRef, SequenceOf},
            Decode,
        };
        use subtle::ConstantTimeEq;
        provider!(self, {
            let dk = match inner.first() {
                Some(4) => {
                    let bytes = OctetStringRef::from_der(inner).map_err(invalid)?.as_bytes();
                    let dk =
                        scheme::DecapsulationKey::from_expanded(bytes.try_into().map_err(invalid)?)
                            .map_err(invalid)?;
                    return Ok((
                        Private::MlKemExpanded(Zeroizing::new(bytes.to_vec())),
                        dk.encapsulation_key().to_bytes().to_vec(),
                        Zeroizing::new(der.to_vec()),
                    ));
                }
                Some(0x30) => {
                    let fields =
                        SequenceOf::<OctetStringRef<'_>, 2>::from_der(inner).map_err(invalid)?;
                    let seed = fields.get(0).ok_or_else(|| invalid(()))?.as_bytes();
                    let expanded = fields.get(1).ok_or_else(|| invalid(()))?.as_bytes();
                    let dk = scheme::DecapsulationKey::from_seed(seed.try_into().map_err(invalid)?);
                    let canonical = Zeroizing::new(dk.to_expanded_bytes());
                    if !bool::from(canonical.as_slice().ct_eq(expanded)) {
                        return Err(invalid(()));
                    }
                    dk
                }
                _ => scheme::DecapsulationKey::from_pkcs8_der(der).map_err(invalid)?,
            };
            let seed = Zeroizing::new(dk.to_seed().ok_or_else(|| invalid(()))?.into());
            let pk = dk.encapsulation_key().to_bytes().to_vec();
            let encoded = dk.to_pkcs8_der().map_err(invalid)?;
            Ok((
                Private::MlKem(seed),
                pk,
                Zeroizing::new(encoded.as_bytes().to_vec()),
            ))
        })
    }
    pub(super) fn encode_seed(self, raw: &[u8]) -> R<Zeroizing<Vec<u8>>> {
        provider!(self, {
            let dk = scheme::DecapsulationKey::from_seed(raw.try_into().map_err(invalid)?);
            Ok(Zeroizing::new(
                dk.to_pkcs8_der().map_err(invalid)?.as_bytes().to_vec(),
            ))
        })
    }
    pub(super) fn generate(self) -> R<Zeroizing<Vec<u8>>> {
        let mut bytes = Zeroizing::new([0; 64]);
        super::super::node_crypto::fill(bytes.as_mut())?;
        self.encode_seed(bytes.as_ref())
    }
    fn encapsulate(self, raw: &[u8]) -> TaskResult {
        let mut rng = rand::rngs::StdRng::from_seed(*seed()?);
        provider!(self, {
            let pk =
                scheme::EncapsulationKey::new(raw.try_into().map_err(invalid)?).map_err(invalid)?;
            let (ct, shared) = pk.encapsulate_with_rng(&mut rng);
            pair(&Zeroizing::new(shared)[..], &ct)
        })
    }
    #[allow(deprecated)] // Handle imported keys without a seed.
    fn decapsulate(self, private: &Private, data: &[u8]) -> TaskResult {
        provider!(self, {
            let dk = match private {
                Private::MlKem(seed) => scheme::DecapsulationKey::from_seed((**seed).into()),
                Private::MlKemExpanded(bytes) => scheme::DecapsulationKey::from_expanded(
                    bytes.as_slice().try_into().map_err(invalid)?,
                )
                .map_err(invalid)?,
                _ => return Err(DECAP.into()),
            };
            let shared = Zeroizing::new(dk.decapsulate(data.try_into().map_err(|_| DECAP)?));
            body(shared.to_vec())
        })
    }
}
