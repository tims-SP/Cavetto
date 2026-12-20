//! Netscape signed public key and challenge. Keep legacy signature verification
//! local to Certificate: it never enables signing, TLS or X.509 trust decisions.
use super::*;
use pkcs8::der::asn1::Ia5StringRef;

struct Request<'a> {
    signed: AnyRef<'a>,
    key: SubjectPublicKeyInfoRef<'a>,
    challenge: Ia5StringRef<'a>,
    algorithm: AlgorithmIdentifierRef<'a>,
    signature: BitStringRef<'a>,
}

fn parse(bytes: &[u8]) -> pkcs8::der::Result<Request<'_>> {
    AnyRef::from_der(bytes)?.sequence(|reader| {
        let signed = AnyRef::decode(reader)?;
        let (key, challenge) = signed.sequence(|inner| {
            Ok((
                SubjectPublicKeyInfoRef::decode(inner)?,
                Ia5StringRef::decode(inner)?,
            ))
        })?;
        Ok(Request {
            signed,
            key,
            challenge,
            algorithm: AlgorithmIdentifierRef::decode(reader)?,
            signature: BitStringRef::decode(reader)?,
        })
    })
}

impl Request<'_> {
    fn public(&self) -> Option<AsymKey> {
        let kind = Kind::from_algorithm(self.key.algorithm).ok()?;
        AsymKey::from_public(kind, self.key.subject_public_key.as_bytes()?).ok()
    }

    fn verify(&self) -> Option<bool> {
        let key = self.public()?;
        let data = self.signed.to_der().ok()?;
        let sig = self.signature.as_bytes()?;
        let oid = self.algorithm.oid.to_string();
        if key.kind == Kind::Rsa {
            if !matches!(self.algorithm.parameters, None | Some(AnyRef::NULL)) {
                return None;
            }
            let rsa = key.operational_rsa_public().ok()?;
            if sig.len() != rsa.size() {
                return None;
            }
            use rsa::pkcs1v15::{Signature, VerifyingKey};
            let signature = Signature::try_from(sig).ok()?;
            return match oid.as_str() {
                "1.2.840.113549.1.1.4" => Some(
                    VerifyingKey::<md5_11::Md5>::new(rsa.clone())
                        .verify(&data, &signature)
                        .is_ok(),
                ),
                "1.2.840.113549.1.1.5" => Some(
                    VerifyingKey::<sha1_11::Sha1>::new(rsa.clone())
                        .verify(&data, &signature)
                        .is_ok(),
                ),
                "1.2.840.113549.1.1.11" => rsa_pkcs1_verify(rsa, "sha256", &data, sig).ok(),
                "1.2.840.113549.1.1.12" => rsa_pkcs1_verify(rsa, "sha384", &data, sig).ok(),
                "1.2.840.113549.1.1.13" => rsa_pkcs1_verify(rsa, "sha512", &data, sig).ok(),
                _ => None,
            };
        }
        if self.algorithm.parameters.is_some() {
            return None;
        }
        let verifier: &dyn signature::VerificationAlgorithm = match (key.kind, oid.as_str()) {
            (Kind::Ed25519, "1.3.101.112") => &signature::ED25519,
            (Kind::P256, "1.2.840.10045.4.3.2") => &signature::ECDSA_P256_SHA256_ASN1,
            (Kind::P384, "1.2.840.10045.4.3.3") => &signature::ECDSA_P384_SHA384_ASN1,
            _ => return None,
        };
        Some(
            signature::UnparsedPublicKey::new(verifier, &key.public)
                .verify(&data, sig)
                .is_ok(),
        )
    }
}

pub(in super::super) fn run(op: &str, input: &[u8]) -> TaskResult {
    let raw = STANDARD.decode(input.trim_ascii()).ok();
    let req = raw.as_deref().and_then(|bytes| parse(bytes).ok());
    if op == "spkac.verify" {
        return empty(json!(req.and_then(|r| r.verify()).unwrap_or(false)));
    }
    let Some(req) = req else {
        return empty(json!(""));
    };
    if op == "spkac.challenge" {
        return body(req.challenge.as_bytes().to_vec());
    }
    if req.public().is_none() {
        return empty(json!(""));
    }
    use pkcs8::der::{pem::LineEnding, EncodePem};
    body(
        req.key
            .to_pem(LineEnding::LF)
            .map_err(invalid)?
            .into_bytes(),
    )
}
