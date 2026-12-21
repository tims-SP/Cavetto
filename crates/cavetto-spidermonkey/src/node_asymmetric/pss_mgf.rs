//! RFC 4055 permits an independent MGF1 digest. Use the provider's PSS
//! API on already validated RustCrypto keys, retaining both constraints.
//! Spec: docs/specs/node-compat.md
use super::{body, empty, invalid, AsymKey, TaskResult, R};
use superboring::{
    hash::MessageDigest,
    pkey::{PKey, Private, Public},
    rsa::{Padding, Rsa, RsaKey},
    sign::{RsaPssSaltlen, Signer, Verifier},
};

fn digest(name: &str) -> R<MessageDigest> {
    match name {
        "sha256" => Ok(MessageDigest::sha256()),
        "sha384" => Ok(MessageDigest::sha384()),
        "sha512" => Ok(MessageDigest::sha512()),
        _ => Err("ENOTSUP: RSA-PSS digest".into()),
    }
}

pub(super) fn operation(
    key: &AsymKey,
    hash: &str,
    mgf: &str,
    lengths: &[usize],
    data: &[u8],
    signature: Option<&[u8]>,
) -> TaskResult {
    let salt = |len: usize| {
        i32::try_from(len)
            .map(RsaPssSaltlen::custom)
            .map_err(invalid)
    };
    if let Some(sig) = signature {
        let public = key.operational_rsa_public()?;
        let pkey = PKey::from_rsa(Rsa::<Public> {
            rsa_key: RsaKey::Public(public.clone()),
            _marker: Default::default(),
        })
        .map_err(invalid)?;
        for &len in lengths {
            let mut verifier = Verifier::new(digest(hash)?, &pkey).map_err(invalid)?;
            verifier
                .set_rsa_padding(Padding::PKCS1_PSS)
                .map_err(invalid)?;
            verifier.set_rsa_mgf1_md(digest(mgf)?).map_err(invalid)?;
            verifier.set_rsa_pss_saltlen(salt(len)?).map_err(invalid)?;
            if verifier.verify_oneshot(sig, data).map_err(invalid)? {
                return empty(true.into());
            }
        }
        return empty(false.into());
    }
    let private = key.rsa_private.as_ref().ok_or_else(|| invalid(()))?;
    let pkey = PKey::from_rsa(Rsa::<Private> {
        rsa_key: RsaKey::Private(private.clone()),
        _marker: Default::default(),
    })
    .map_err(invalid)?;
    let mut signer = Signer::new(digest(hash)?, &pkey).map_err(invalid)?;
    signer
        .set_rsa_padding(Padding::PKCS1_PSS)
        .map_err(invalid)?;
    signer.set_rsa_mgf1_md(digest(mgf)?).map_err(invalid)?;
    let len = *lengths.first().ok_or_else(|| invalid(()))?;
    signer.set_rsa_pss_saltlen(salt(len)?).map_err(invalid)?;
    body(signer.sign_oneshot_to_vec(data).map_err(invalid)?)
}
