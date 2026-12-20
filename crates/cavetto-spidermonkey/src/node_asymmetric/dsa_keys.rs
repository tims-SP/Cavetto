//! Linux Node DSA interoperability. RustCrypto owns key parsing and signatures.
//! Spec: docs/specs/node-compat.md
use super::*;
use der::Sequence;
use dsa::{
    pkcs8::{DecodePrivateKey as _, DecodePublicKey as _, EncodePublicKey as _},
    signature::{SignatureEncoding, Signer as _},
    Signature, SigningKey, VerifyingKey,
};

pub(super) const OID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10040.4.1");

#[derive(Sequence)]
struct Parameters<'a> {
    p: UintRef<'a>,
    q: UintRef<'a>,
    g: UintRef<'a>,
}

#[derive(Sequence)]
struct Traditional<'a> {
    version: u8,
    p: UintRef<'a>,
    q: UintRef<'a>,
    g: UintRef<'a>,
    y: UintRef<'a>,
    x: UintRef<'a>,
}

#[derive(Sequence)]
struct Scalars<'a> {
    r: UintRef<'a>,
    s: UintRef<'a>,
}

fn bits(value: UintRef<'_>) -> usize {
    let raw = value.as_bytes();
    raw.len() * 8 - raw.first().map_or(0, |b| b.leading_zeros() as usize)
}
fn sizes(algorithm: AlgorithmIdentifierRef<'_>) -> R<(usize, usize)> {
    let params = algorithm
        .parameters
        .ok_or_else(|| invalid(()))?
        .decode_as::<Parameters<'_>>()
        .map_err(invalid)?;
    let sizes = (bits(params.p), bits(params.q));
    if !(1024..=3072).contains(&sizes.0)
        || !(160..=256).contains(&sizes.1)
        || bits(params.g) < 2
        || bits(params.g) > sizes.0
    {
        return Err(invalid(()));
    }
    Ok(sizes)
}
fn supported(sizes: (usize, usize)) -> bool {
    matches!(sizes, (2048, 224 | 256) | (3072, 256))
}

pub(super) fn details(spki: &[u8]) -> R<Value> {
    let (p, q) = sizes(
        SubjectPublicKeyInfoRef::from_der(spki)
            .map_err(invalid)?
            .algorithm,
    )?;
    Ok(json!({"modulusLength":p,"divisorLength":q}))
}

pub(super) fn public(spki: &[u8]) -> R<AsymKey> {
    let info = SubjectPublicKeyInfoRef::from_der(spki).map_err(invalid)?;
    let size = sizes(info.algorithm)?;
    let y = UintRef::from_der(
        info.subject_public_key
            .as_bytes()
            .ok_or_else(|| invalid(()))?,
    )
    .map_err(invalid)?;
    if !(2..=size.0).contains(&bits(y)) {
        return Err(invalid(()));
    }
    // Older, non-standard sizes are readable as public metadata only.
    if supported(size) {
        let _ = VerifyingKey::from_public_key_der(spki).map_err(invalid)?;
    }
    Ok(AsymKey {
        kind: Kind::Dsa,
        public: spki.to_vec(),
        private: None,
        export_der: None,
        pss_spki: None,
        rsa_public: None,
        rsa_private: None,
        agreement: None,
    })
}

pub(super) fn traditional(bytes: &[u8], extractable: bool) -> R<AsymKey> {
    let old = Traditional::from_der(bytes).map_err(invalid)?;
    if old.version != 0 {
        return Err(invalid(()));
    }
    let params = Parameters {
        p: old.p,
        q: old.q,
        g: old.g,
    }
    .to_der()
    .map_err(invalid)?;
    let alg = AlgorithmIdentifierRef {
        oid: OID,
        parameters: Some(AnyRef::from_der(&params).map_err(invalid)?),
    };
    let x = Zeroizing::new(old.x.to_der().map_err(invalid)?);
    let der = Zeroizing::new(PrivateKeyInfo::new(alg, &x).to_der().map_err(invalid)?);
    let key = private(&der, extractable)?;
    let info = SubjectPublicKeyInfoRef::from_der(&key.public).map_err(invalid)?;
    if info.subject_public_key.as_bytes() != Some(old.y.to_der().map_err(invalid)?.as_slice()) {
        return Err(invalid(()));
    }
    Ok(key)
}

pub(super) fn private(der: &[u8], extractable: bool) -> R<AsymKey> {
    let info = PrivateKeyInfo::from_der(der).map_err(invalid)?;
    let size = sizes(info.algorithm)?;
    if !supported(size) || info.public_key.is_some() || info.private_key.len() > size.1 / 8 + 3 {
        return Err(invalid(()));
    }
    let signing = SigningKey::from_pkcs8_der(der).map_err(invalid)?;
    let spki = signing
        .verifying_key()
        .to_public_key_der()
        .map_err(invalid)?;
    let mut key = public(spki.as_bytes())?;
    key.private = Some(Private::Dsa(Box::new(signing)));
    key.export_der = extractable.then(|| Zeroizing::new(der.to_vec()));
    Ok(key)
}

pub(super) fn operation(
    key: &AsymKey,
    op: &str,
    args: &Value,
    data: &[u8],
    sig: &[u8],
) -> TaskResult {
    let info = SubjectPublicKeyInfoRef::from_der(&key.public).map_err(invalid)?;
    let size = sizes(info.algorithm)?;
    if !supported(size) || args["hash"] != "sha256" || !matches!(op, "asym.sign" | "asym.verify") {
        return Err("ENOTSUP: DSA key size or operation".into());
    }
    let n = size.1 / 8;
    let raw = match args["encoding"].as_str() {
        Some("p1363") => true,
        Some("der") | None => false,
        _ => return Err(invalid(())),
    };
    if op == "asym.sign" {
        let Some(Private::Dsa(signing)) = &key.private else {
            return Err(invalid(()));
        };
        let signature: Signature = signing.try_sign(data).map_err(invalid)?;
        let der = signature.to_vec();
        if !raw {
            return body(der);
        }
        let parts = Scalars::from_der(&der).map_err(invalid)?;
        let mut out = vec![0; 2 * n];
        for (field, chunk) in [parts.r, parts.s].into_iter().zip(out.chunks_mut(n)) {
            let bytes = field.as_bytes();
            let start = n.checked_sub(bytes.len()).ok_or_else(|| invalid(()))?;
            chunk[start..].copy_from_slice(bytes);
        }
        return body(out);
    }
    let verifier = VerifyingKey::from_public_key_der(&key.public).map_err(invalid)?;
    let der;
    let input = if raw {
        if sig.len() != 2 * n {
            return empty(json!(false));
        }
        der = Scalars {
            r: UintRef::new(&sig[..n]).map_err(invalid)?,
            s: UintRef::new(&sig[n..]).map_err(invalid)?,
        }
        .to_der()
        .map_err(invalid)?;
        der.as_slice()
    } else {
        sig
    };
    if input.len() > 2 * n + 8 {
        return empty(json!(false));
    }
    empty(json!(
        Signature::try_from(input).is_ok_and(|s| verifier.verify(data, &s).is_ok())
    ))
}
