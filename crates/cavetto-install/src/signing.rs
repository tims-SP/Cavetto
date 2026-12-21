//! Ed25519 signing for local packaging tools. Neither package format accepts
//! a trust anchor from the signed payload.
use crate::{InstallError, Result};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fmt;

/// Byte length of an Ed25519 signature appended to a signed package.
pub const SIGNATURE_LEN: usize = 64;

/// Private publisher key loaded exclusively by the signing tool.
pub struct SigningKey(Ed25519KeyPair);

impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningKey([redacted])")
    }
}

impl SigningKey {
    /// Parse an Ed25519 PKCS#8 key, including its public-key consistency check.
    ///
    /// # Errors
    /// Returns `InvalidSigningKey` for malformed or unsupported documents.
    pub fn from_pkcs8(document: &[u8]) -> Result<Self> {
        Ed25519KeyPair::from_pkcs8(document)
            .map(Self)
            .map_err(|_| InstallError::InvalidSigningKey)
    }

    /// Raw public key. Pin it independently of any downloaded package.
    pub fn public_key(&self) -> &[u8] {
        self.0.public_key().as_ref()
    }

    /// Sign the complete package envelope without exposing key material.
    pub fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.0.sign(message).as_ref().to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sha256, Source};
    use ring::rand::SystemRandom;

    #[test]
    fn only_the_public_key_and_signature_leave_the_signer() {
        let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = SigningKey::from_pkcs8(bytes.as_ref()).unwrap();
        assert_eq!(format!("{key:?}"), "SigningKey([redacted])");
        let message = b"signed payload";
        let signature = key.sign(message);
        let publisher = sha256(key.public_key());
        assert_eq!(signature.len(), SIGNATURE_LEN);
        let source = || Source::Ed25519 {
            publisher: &publisher,
            public_key: key.public_key(),
            signature: &signature,
        };
        assert_eq!(source().verify(message).unwrap(), Some(publisher.as_str()));
        assert!(source().verify(b"modified").is_err());
        assert!(SigningKey::from_pkcs8(key.public_key()).is_err());
    }
}
