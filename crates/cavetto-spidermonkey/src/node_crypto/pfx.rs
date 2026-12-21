//! Node PKCS#12 import. Only certificate DER and the private key's opaque
//! descriptor cross the bridge. Spec: docs/specs/node-compat.md
use super::{empty, node_asymmetric, CryptoTable, TaskResult};
use base64::{engine::general_purpose::STANDARD, Engine};
use p12_keystore::{error::Error, Pkcs12Archive};
use pkcs12::{
    cms::{
        cert::x509::{spki::AlgorithmIdentifierOwned, Certificate},
        der::{
            asn1::{ContextSpecific, ObjectIdentifier, OctetString},
            oid::db::rfc5911,
            AnyRef, Decode, Encode,
        },
        encrypted_data::EncryptedData,
    },
    pbe_params::{EncryptedPrivateKeyInfo, Pbes2Params},
    safe_bag::SafeContents,
    AuthenticatedSafe, CertBag, Pfx, PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC,
    PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC,
};
use pkcs5_08::pbes2;
use ring::{hmac, pbkdf2};
use serde_json::{json, Value};
use zeroize::Zeroizing;

const INVALID: &str = "ERR_CRYPTO_OPERATION_FAILED: Input is not a valid PKCS#12 structure";
const UNSUPPORTED: &str = "ERR_CRYPTO_UNSUPPORTED_OPERATION: PKCS#12 bundle uses an unsupported algorithm; it may require the OpenSSL legacy provider";
const BAD_PASSWORD: &str =
    "ERR_OSSL_PKCS12_MAC_VERIFY_FAILURE: error:11800071:PKCS12 routines::mac verify failure";

// Preserve bag order. All private bytes stay on the Rust side.
#[derive(Default)]
struct Contents {
    key: Option<Zeroizing<Vec<u8>>>,
    certs: Vec<Vec<u8>>,
}

fn is_legacy(algorithm: &AlgorithmIdentifierOwned) -> bool {
    match algorithm.oid {
        PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC | PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC => true,
        pbes2::PBES2_OID => algorithm
            .parameters
            .as_ref()
            .and_then(|p| p.decode_as::<Pbes2Params>().ok())
            .is_some_and(|p| p.encryption.oid == rfc5911::RC_2_CBC),
        _ => false,
    }
}

fn decrypt(
    algorithm: &AlgorithmIdentifierOwned,
    data: &[u8],
    password: &[u8],
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    if algorithm.oid != pbes2::PBES2_OID {
        return Err(UNSUPPORTED);
    }
    let params = algorithm
        .parameters
        .as_ref()
        .ok_or(INVALID)?
        .decode_as::<pbes2::Parameters>()
        .map_err(|_| UNSUPPORTED)?;
    params
        .decrypt(password, data)
        .map(Zeroizing::new)
        .map_err(|_| INVALID)
}

// RFC 9579 PBMAC1 is not supported by p12-keystore. Authenticate the exact
// AuthenticatedSafe octets before reading any bags or importing a key.
fn pbmac1(pfx: &Pfx, password: &[u8]) -> Result<Contents, &'static str> {
    let mac = &pfx.mac_data.as_ref().ok_or(INVALID)?.mac;
    let params = mac
        .algorithm
        .parameters
        .as_ref()
        .ok_or(INVALID)?
        .decode_as::<Vec<AlgorithmIdentifierOwned>>()
        .map_err(|_| INVALID)?;
    let [kdf, auth] = params.as_slice() else {
        return Err(INVALID);
    };
    if kdf.oid != pbes2::PBKDF2_OID || auth.oid != pbes2::HMAC_WITH_SHA256_OID {
        return Err(UNSUPPORTED);
    }
    let kdf = kdf
        .parameters
        .as_ref()
        .ok_or(INVALID)?
        .decode_as::<pbes2::Pbkdf2Params>()
        .map_err(|_| INVALID)?;
    if kdf.prf != pbes2::Pbkdf2Prf::HmacWithSha256 || kdf.key_length != Some(32) {
        return Err(UNSUPPORTED);
    }
    let mut key = Zeroizing::new([0u8; 32]);
    let iterations = kdf.iteration_count.try_into().map_err(|_| INVALID)?;
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iterations,
        kdf.salt.as_ref(),
        password,
        key.as_mut(),
    );
    let hmac_key = hmac::Key::new(hmac::HMAC_SHA256, key.as_ref());
    let data = pfx.auth_safe.content.value();
    hmac::verify(&hmac_key, data, mac.digest.as_bytes()).map_err(|_| BAD_PASSWORD)?;

    read_authenticated_bags(data, password)
}

fn read_authenticated_bags(data: &[u8], password: &[u8]) -> Result<Contents, &'static str> {
    let mut contents = Contents::default();
    for safe in AuthenticatedSafe::from_der(data).map_err(|_| INVALID)? {
        let plaintext = match safe.content_type {
            rfc5911::ID_DATA => {
                let octets = safe
                    .content
                    .decode_as::<OctetString>()
                    .map_err(|_| INVALID)?;
                Zeroizing::new(octets.into_bytes().into_vec())
            }
            rfc5911::ID_ENCRYPTED_DATA => {
                let encrypted = safe
                    .content
                    .decode_as::<EncryptedData>()
                    .map_err(|_| INVALID)?;
                let info = encrypted.enc_content_info;
                if info.content_type != rfc5911::ID_DATA {
                    return Err(UNSUPPORTED);
                }
                decrypt(
                    &info.content_enc_alg,
                    info.encrypted_content.ok_or(INVALID)?.as_bytes(),
                    password,
                )?
            }
            _ => return Err(UNSUPPORTED),
        };
        for bag in SafeContents::from_der(&plaintext).map_err(|_| INVALID)? {
            match bag.bag_id {
                pkcs12::PKCS_12_CERT_BAG_OID => {
                    let cert = ContextSpecific::<CertBag>::from_der(&bag.bag_value)
                        .map_err(|_| INVALID)?
                        .value;
                    if cert.cert_id != pkcs12::PKCS_12_X509_CERT_OID {
                        return Err(UNSUPPORTED);
                    }
                    contents.certs.push(cert.cert_value.into_bytes().into_vec());
                }
                pkcs12::PKCS_12_PKCS8_KEY_BAG_OID if contents.key.is_none() => {
                    let wrapped =
                        ContextSpecific::<EncryptedPrivateKeyInfo>::from_der(&bag.bag_value)
                            .map_err(|_| INVALID)?
                            .value;
                    contents.key = Some(decrypt(
                        &wrapped.encryption_algorithm,
                        wrapped.encrypted_data.as_bytes(),
                        password,
                    )?);
                }
                pkcs12::PKCS_12_KEY_BAG_OID if contents.key.is_none() => {
                    let key = ContextSpecific::<AnyRef<'_>>::from_der(&bag.bag_value)
                        .map_err(|_| INVALID)?
                        .value;
                    contents.key = Some(Zeroizing::new(key.to_der().map_err(|_| INVALID)?));
                }
                _ => {}
            }
        }
    }
    Ok(contents)
}

fn decode(input: &[u8], password: &[u8]) -> Result<Contents, &'static str> {
    let pfx = Pfx::from_der(input).map_err(|_| INVALID)?;
    if pfx.auth_safe.content_type != rfc5911::ID_DATA {
        return Err(UNSUPPORTED);
    }
    pfx.auth_safe
        .content
        .decode_as::<OctetString>()
        .map_err(|_| INVALID)?;
    let pbmac1_oid = ObjectIdentifier::new("1.2.840.113549.1.5.14").map_err(|_| INVALID)?;
    if pfx
        .mac_data
        .as_ref()
        .is_some_and(|mac| mac.mac.algorithm.oid == pbmac1_oid)
    {
        return pbmac1(&pfx, password);
    }

    let password = std::str::from_utf8(password).map_err(|_| BAD_PASSWORD)?;
    let archive = Pkcs12Archive::from_pkcs12(input, password);
    if matches!(archive, Err(Error::MacError(_))) {
        return Err(BAD_PASSWORD);
    }
    // Preserve Node's unsupported-algorithm error for RC2 even when the
    // container library reports an unrecognized PBES2 parameter structure.
    for safe in AuthenticatedSafe::from_der(pfx.auth_safe.content.value()).map_err(|_| INVALID)? {
        if safe.content_type == rfc5911::ID_ENCRYPTED_DATA {
            let encrypted: EncryptedData = safe.content.decode_as().map_err(|_| INVALID)?;
            if is_legacy(&encrypted.enc_content_info.content_enc_alg) {
                return Err(UNSUPPORTED);
            }
        }
    }
    let archive = archive.map_err(failure)?;
    Ok(Contents {
        key: archive
            .keys
            .first()
            .map(|bag| Zeroizing::new(bag.key.as_der().to_vec())),
        certs: archive
            .certs
            .iter()
            .map(|bag| bag.cert.as_der().to_vec())
            .collect(),
    })
}

fn failure(error: Error) -> &'static str {
    match error {
        Error::MacError(_) => BAD_PASSWORD,
        Error::UnsupportedEncryptionScheme
        | Error::UnsupportedMacAlgorithm
        | Error::UnsupportedCertificateType
        | Error::UnsupportedContentType => UNSUPPORTED,
        _ => INVALID,
    }
}

impl CryptoTable {
    pub(super) fn parse_pkcs12(&mut self, input: &[u8], password: &[u8]) -> TaskResult {
        if password.contains(&0) {
            return Err(
                "ERR_INVALID_ARG_VALUE: options.passphrase must not contain null bytes".into(),
            );
        }
        let archive = decode(input, password)?;
        let spec = json!({"algorithm":"NODE","type":"private","format":"pkcs8","extractable":true,"usages":[]});
        let key = archive
            .key
            .as_ref()
            .map(|der| node_asymmetric::import(&spec, der))
            .transpose()?;
        let public = key.as_ref().map(|k| k.public_only());
        let public_spec = json!({"algorithm":"NODE","type":"public","format":"spki","extractable":true,"usages":[]});
        let mut certificate = None;
        let mut others = Vec::new();
        for der in &archive.certs {
            let encoded = STANDARD.encode(der);
            // Names and bag attributes alone cannot establish correspondence.
            if let (Some(expected), None) = (&public, &certificate) {
                let cert = Certificate::from_der(der).map_err(|_| INVALID)?;
                let spki = cert
                    .tbs_certificate()
                    .subject_public_key_info()
                    .to_der()
                    .map_err(|_| INVALID)?;
                if node_asymmetric::import(&public_spec, &spki).is_ok_and(|k| expected.equals(&k)) {
                    certificate = Some(encoded);
                    continue;
                }
            }
            others.push(encoded);
        }
        let descriptor = match key {
            Some(key) => self.insert_asym(key, &spec)?.value,
            None => Value::Null,
        };
        empty(json!({"key":descriptor,"certificate":certificate,"others":others}))
    }
}
