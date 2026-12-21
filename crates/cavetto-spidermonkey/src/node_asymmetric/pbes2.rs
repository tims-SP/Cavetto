//! PKCS#8 interoperability for Node's explicit AES-128-ECB export option.
//! The pkcs5 crate has the KDF but no identifier for this legacy encoding.
//! Never select it by default or as a fallback for a different algorithm.
//! Spec: docs/specs/node-compat.md
use aes::Aes128;
use anyhow::{ensure, Context};
use cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyInit};
use der::{
    asn1::{AnyRef, OctetStringRef},
    Decode, Encode, Sequence,
};
use pkcs8::pkcs5::pbes2::{Kdf, Pbkdf2Params, Pbkdf2Prf, PBES2_OID};
use spki::{AlgorithmIdentifierRef, ObjectIdentifier};
use zeroize::Zeroizing;

const AES128_ECB: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.1.1");

#[derive(Sequence)]
struct Envelope<'a> {
    algorithm: AlgorithmIdentifierRef<'a>,
    encrypted: OctetStringRef<'a>,
}

#[derive(Sequence)]
struct Parameters<'a> {
    kdf: Kdf<'a>,
    cipher: AlgorithmIdentifierRef<'a>,
}

fn cipher(password: &[u8], params: &Pbkdf2Params<'_>) -> anyhow::Result<Aes128> {
    ensure!(params.prf == Pbkdf2Prf::HmacWithSha256);
    ensure!(matches!(params.key_length, None | Some(16)));
    ensure!((8..=64).contains(&params.salt.len()));
    ensure!((1..=1_000_000).contains(&params.iteration_count));
    let mut key = Zeroizing::new([0u8; 16]);
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        params.iteration_count.try_into()?,
        params.salt,
        password,
        key.as_mut(),
    );
    Ok(Aes128::new((&*key).into()))
}

pub(super) fn encode(plain: &[u8], password: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|_| anyhow::anyhow!("PKCS#8 salt generation failed"))?;
    let kdf = Pbkdf2Params::hmac_with_sha256(600_000, &salt)
        .map_err(|_| anyhow::anyhow!("invalid PBKDF2 parameters"))?;
    let mut scratch = Zeroizing::new(vec![0u8; plain.len() + 16]);
    scratch[..plain.len()].copy_from_slice(plain);
    let encrypted = cipher(password, &kdf)?
        .encrypt_padded_mut::<Pkcs7>(&mut scratch, plain.len())
        .map_err(|_| anyhow::anyhow!("PKCS#8 padding failed"))?;
    let params = Parameters {
        kdf: Kdf::Pbkdf2(kdf),
        cipher: AlgorithmIdentifierRef {
            oid: AES128_ECB,
            parameters: Some(AnyRef::NULL),
        },
    }
    .to_der()?;
    Ok(Envelope {
        algorithm: AlgorithmIdentifierRef {
            oid: PBES2_OID,
            parameters: Some(AnyRef::from_der(&params)?),
        },
        encrypted: OctetStringRef::new(encrypted)?,
    }
    .to_der()?)
}

pub(super) fn decode(bytes: &[u8], password: &[u8]) -> anyhow::Result<Zeroizing<Vec<u8>>> {
    let envelope = Envelope::from_der(bytes)?;
    ensure!(envelope.algorithm.oid == PBES2_OID);
    let params = envelope
        .algorithm
        .parameters
        .context("missing PBES2 parameters")?
        .decode_as::<Parameters<'_>>()?;
    ensure!(params.cipher.oid == AES128_ECB);
    ensure!(params.cipher.parameters.is_none_or(|p| p.is_null()));
    let kdf = params.kdf.pbkdf2().context("expected PBKDF2")?;
    let mut plain = Zeroizing::new(envelope.encrypted.as_bytes().to_vec());
    let len = cipher(password, kdf)?
        .decrypt_padded_mut::<Pkcs7>(&mut plain)
        .map_err(|_| anyhow::anyhow!("invalid PKCS#8"))?
        .len();
    plain.truncate(len);
    pkcs8::PrivateKeyInfo::from_der(&plain)?;
    Ok(plain)
}
