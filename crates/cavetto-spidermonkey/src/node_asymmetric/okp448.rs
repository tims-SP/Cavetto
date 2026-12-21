//! RFC 8410 key material, Ed448 signatures and X448 agreement. Private
//! objects stay in the owner's Rust key table.
//! Spec: docs/specs/node-compat.md
use super::{body, empty, invalid, wrap_private, Kind, TaskResult, R};
use ed448_goldilocks_plus::{x448, Signature, SigningKey, VerifyingKey};
use pkcs8::der::{asn1::OctetStringRef, Encode};
use zeroize::Zeroizing;

pub(super) enum Key {
    Ed(SigningKey),
    X(x448::StaticSecret),
}

pub(super) fn generate(curve: &str) -> R<Zeroizing<Vec<u8>>> {
    let (kind, n) = match curve {
        "Ed448" => (Kind::Ed448, 57),
        "X448" => (Kind::X448, 56),
        _ => return Err(invalid(())),
    };
    let mut seed = Zeroizing::new(vec![0; n]);
    getrandom::fill(&mut seed).map_err(invalid)?;
    let inner = Zeroizing::new(
        OctetStringRef::new(&seed)
            .map_err(invalid)?
            .to_der()
            .map_err(invalid)?,
    );
    wrap_private(kind, &inner)
}

pub(super) fn private(kind: Kind, seed: &[u8]) -> R<(Key, Vec<u8>)> {
    match kind {
        Kind::Ed448 => {
            let key = SigningKey::try_from(seed).map_err(invalid)?;
            let public = key.verifying_key().as_bytes().to_vec();
            Ok((Key::Ed(key), public))
        }
        Kind::X448 => {
            let bytes: [u8; 56] = seed.try_into().map_err(invalid)?;
            let key = x448::StaticSecret::from(bytes);
            let public = x448::PublicKey::from(&key).as_bytes().to_vec();
            Ok((Key::X(key), public))
        }
        _ => Err(invalid(())),
    }
}

fn verifying(raw: &[u8]) -> R<VerifyingKey> {
    VerifyingKey::from_bytes(raw.try_into().map_err(invalid)?).map_err(invalid)
}

pub(super) fn public(kind: Kind, raw: &[u8]) -> R<()> {
    match kind {
        // RFC 8410 imports the fixed-width encoding. Only a validated
        // VerifyingKey can participate in signature verification below.
        Kind::Ed448 if raw.len() == 57 => Ok(()),
        Kind::X448 if raw.len() == 56 => Ok(()),
        _ => Err(invalid(())),
    }
}

pub(super) fn sign(key: &Key, data: &[u8]) -> TaskResult {
    let Key::Ed(key) = key else {
        return Err(invalid(()));
    };
    body(key.sign_raw(data).to_bytes().to_vec())
}

pub(super) fn verify(raw: &[u8], data: &[u8], signature: &[u8]) -> TaskResult {
    let Ok(key) = verifying(raw) else {
        return empty(serde_json::json!(false));
    };
    empty(serde_json::json!(
        Signature::try_from(signature).is_ok_and(|s| key.verify_raw(&s, data).is_ok())
    ))
}

pub(super) fn derive(key: &Key, peer: &[u8], len: u64) -> TaskResult {
    if !(1..=56).contains(&len) {
        return Err("EINVAL: derived key length".into());
    }
    let Key::X(key) = key else {
        return Err(invalid(()));
    };
    let raw: [u8; 56] = peer.try_into().map_err(invalid)?;
    let shared = key.diffie_hellman(&x448::PublicKey::from(raw));
    if !shared.was_contributory() {
        return Err(invalid(()));
    }
    body(shared.as_bytes()[..len as usize].to_vec())
}
