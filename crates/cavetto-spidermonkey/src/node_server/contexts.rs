// Spec: docs/specs/node-compat.md
//! Dynamic SNI certificate selection for raw TCP TLS listeners.
//!
//! Only the host installs keys. Applications name an installed identity by
//! digest and bind it to an SNI pattern on one listener; the resolver here
//! performs the actual rustls selection. Each listener owns its own resolver,
//! so a context installed on one listener never affects another, the default
//! identity, HTTP/2, Web or Unix listeners.
use rustls::{
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
    SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    sync::{Arc, RwLock},
};
use subtle::ConstantTimeEq;

tokio::task_local! {
    /// Public leaf certificate selected by the resolver for the current
    /// handshake. Scoped to the accepting task; never shared across tasks.
    static SELECTED_LEAF: RefCell<Option<rustls::pki_types::CertificateDer<'static>>>;
    /// Public shared signature scheme names for the current handshake,
    /// captured from the ClientHello before identity selection.
    static SELECTED_SIGALGS: RefCell<Option<Vec<String>>>;
}

/// Run `f` with fresh per-task slots that collect the public leaf
/// certificate and shared signature schemes from `Resolver::resolve`,
/// returning the future's output together with the selected certificate (if
/// any) and the shared algorithm names (empty when the resolver did not run).
pub(super) async fn with_leaf<F: std::future::Future>(
    f: F,
) -> (
    F::Output,
    Option<rustls::pki_types::CertificateDer<'static>>,
    Vec<String>,
) {
    SELECTED_LEAF
        .scope(RefCell::new(None), async move {
            SELECTED_SIGALGS
                .scope(RefCell::new(None), async move {
                    let output = f.await;
                    let leaf = SELECTED_LEAF
                        .try_with(|slot| slot.borrow_mut().take())
                        .ok()
                        .flatten();
                    let algorithms = SELECTED_SIGALGS
                        .try_with(|slot| slot.borrow_mut().take())
                        .ok()
                        .flatten()
                        .unwrap_or_default();
                    (output, leaf, algorithms)
                })
                .await
        })
        .await
}

/// Maximum number of SNI contexts one listener may hold.
const MAX_CONTEXTS: usize = 64;
/// Maximum SNI pattern length, in bytes.
const MAX_PATTERN: usize = 253;

/// Map a rustls signature scheme to its public Node.js name, or `None` for
/// schemes without a public name.
fn public_name(scheme: SignatureScheme) -> Option<&'static str> {
    match scheme {
        SignatureScheme::RSA_PSS_SHA256 => Some("RSA-PSS+SHA256"),
        SignatureScheme::RSA_PSS_SHA384 => Some("RSA-PSS+SHA384"),
        SignatureScheme::RSA_PSS_SHA512 => Some("RSA-PSS+SHA512"),
        SignatureScheme::RSA_PKCS1_SHA256 => Some("RSA+SHA256"),
        SignatureScheme::RSA_PKCS1_SHA384 => Some("RSA+SHA384"),
        SignatureScheme::RSA_PKCS1_SHA512 => Some("RSA+SHA512"),
        SignatureScheme::ECDSA_NISTP256_SHA256 => Some("ECDSA+SHA256"),
        SignatureScheme::ECDSA_NISTP384_SHA384 => Some("ECDSA+SHA384"),
        SignatureScheme::ECDSA_NISTP521_SHA512 => Some("ECDSA+SHA512"),
        SignatureScheme::ED25519 => Some("Ed25519+UNDEF"),
        SignatureScheme::ED448 => Some("Ed448+UNDEF"),
        _ => None,
    }
}

/// Server preference order for shared signature schemes, matching the order
/// Node.js reports for both TLS 1.2 and TLS 1.3.
const SERVER_SIGALG_PREFERENCE: [SignatureScheme; 11] = [
    SignatureScheme::ECDSA_NISTP256_SHA256,
    SignatureScheme::ECDSA_NISTP384_SHA384,
    SignatureScheme::ECDSA_NISTP521_SHA512,
    SignatureScheme::ED25519,
    SignatureScheme::ED448,
    SignatureScheme::RSA_PSS_SHA256,
    SignatureScheme::RSA_PSS_SHA384,
    SignatureScheme::RSA_PSS_SHA512,
    SignatureScheme::RSA_PKCS1_SHA256,
    SignatureScheme::RSA_PKCS1_SHA384,
    SignatureScheme::RSA_PKCS1_SHA512,
];

/// Public shared signature schemes between the client's offered schemes and
/// the provider's supported schemes, listed in fixed server preference order.
/// Only the public API is consulted.
fn shared_sigalgs(offered: &[SignatureScheme]) -> Vec<String> {
    let supported =
        super::super::node_crypto::tls_provider().signature_verification_algorithms.supported_schemes();
    SERVER_SIGALG_PREFERENCE
        .iter()
        .filter(|scheme| offered.contains(scheme) && supported.contains(scheme))
        .filter_map(|scheme| public_name(*scheme))
        .map(str::to_owned)
        .collect()
}

/// Resolve an application-supplied digest against the identities the host
/// installed. Returns the parsed key on an exact constant-time match, so a
/// forged digest cannot introduce key material the operator did not supply.
pub(crate) fn resolve_identity(
    default: &Option<(String, String)>,
    contexts: &[(String, String)],
    digest: &str,
) -> Result<Arc<CertifiedKey>, String> {
    let mut found: Option<&(String, String)> = None;
    for entry in default.iter().chain(contexts.iter()) {
        let expected = format!(
            "{:x}:{:x}",
            Sha256::digest(entry.0.as_bytes()),
            Sha256::digest(entry.1.as_bytes())
        );
        if bool::from(expected.as_bytes().ct_eq(digest.as_bytes())) {
            found = Some(entry);
        }
    }
    let (cert, key) = found.ok_or("EACCES: TLS identity not installed")?;
    let cert = rustls_pemfile::certs(&mut std::io::BufReader::new(cert.as_bytes()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "EINVAL: certificate")?;
    let key = rustls_pemfile::private_key(&mut std::io::BufReader::new(key.as_bytes()))
        .map_err(|_| "EINVAL: key")?
        .ok_or("EINVAL: private key")?;
    let provider = super::super::node_crypto::tls_provider();
    // `from_der` validates that the private key matches the leaf certificate.
    let certified =
        CertifiedKey::from_der(cert, key, &provider).map_err(|_| "EINVAL: TLS identity")?;
    Ok(Arc::new(certified))
}

/// Normalize an SNI pattern to lowercase ASCII. Exact names and a single
/// leading `*.` wildcard are accepted; anything else is rejected.
fn normalize(pattern: &str) -> Result<String, String> {
    if pattern.is_empty() || pattern.len() > MAX_PATTERN || !pattern.is_ascii() {
        return Err("EINVAL: SNI pattern".into());
    }
    let lowered = pattern.to_ascii_lowercase();
    if let Some(rest) = lowered.strip_prefix("*.") {
        if rest.is_empty() || rest.contains('*') || rest.starts_with('.') || rest.ends_with('.') {
            return Err("EINVAL: SNI pattern".into());
        }
        return Ok(lowered);
    }
    if lowered.contains('*') || lowered.starts_with('.') || lowered.ends_with('.') {
        return Err("EINVAL: SNI pattern".into());
    }
    Ok(lowered)
}

/// Match a normalized pattern against a lowercase SNI name. A wildcard
/// covers exactly one additional label, never the bare domain.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_prefix("*.") {
        Some(suffix) => name
            .split_once('.')
            .is_some_and(|(label, rest)| !label.is_empty() && rest == suffix),
        None => pattern == name,
    }
}

struct Entry {
    pattern: String,
    identity: Arc<CertifiedKey>,
}

/// Per-listener SNI resolver. The fallback is the listener's original
/// single-identity resolver, so an empty context table is a no-op.
pub(super) struct Resolver {
    fallback: Arc<dyn ResolvesServerCert>,
    entries: RwLock<Vec<Entry>>,
}

impl std::fmt::Debug for Resolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.entries.read().unwrap_or_else(|e| e.into_inner()).len();
        f.debug_struct("Resolver")
            .field("entries", &count)
            .finish_non_exhaustive()
    }
}

impl Resolver {
    pub(super) fn new(fallback: Arc<dyn ResolvesServerCert>) -> Self {
        Self {
            fallback,
            entries: RwLock::new(Vec::new()),
        }
    }

    /// Install a context, or clear the default when `pattern` is `None`.
    /// A `None` pattern replaces only the default identity; it never removes
    /// named contexts.
    pub(super) fn set(
        &self,
        pattern: Option<&str>,
        identity: Arc<CertifiedKey>,
    ) -> Result<(), String> {
        let mut entries = self.entries.write().unwrap_or_else(|e| e.into_inner());
        match pattern {
            None => {
                entries.retain(|entry| entry.pattern != "");
                entries.push(Entry {
                    pattern: String::new(),
                    identity,
                });
            }
            Some(pattern) => {
                let pattern = normalize(pattern)?;
                // Only named entries count toward the budget; the default
                // identity is not a named context.
                if !entries.iter().any(|entry| entry.pattern == pattern)
                    && entries
                        .iter()
                        .filter(|entry| !entry.pattern.is_empty())
                        .count()
                        >= MAX_CONTEXTS
                {
                    return Err("ENOSPC: SNI context budget".into());
                }
                entries.retain(|entry| entry.pattern != pattern);
                entries.push(Entry { pattern, identity });
            }
        }
        Ok(())
    }
}

impl Resolver {
    /// Select the identity for `hello`. Entries are appended on install and
    /// retained on replacement, so the last matching entry is the newest.
    fn select(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let name = hello.server_name().map(str::to_ascii_lowercase);
        let entries = self.entries.read().unwrap_or_else(|e| e.into_inner());
        if let Some(name) = name.as_deref() {
            if let Some(entry) = entries
                .iter()
                .rev()
                .find(|entry| !entry.pattern.is_empty() && matches(&entry.pattern, name))
            {
                return Some(entry.identity.clone());
            }
        }
        // A `None` pattern replaces the default identity for this listener.
        if let Some(entry) = entries.iter().rev().find(|entry| entry.pattern.is_empty()) {
            return Some(entry.identity.clone());
        }
        self.fallback.resolve(hello)
    }
}

impl ResolvesServerCert for Resolver {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        // Capture offered schemes before `select` consumes the hello.
        let offered = hello.signature_schemes().to_vec();
        let selected = self.select(hello)?;
        // Record the public leaf certificate and shared schemes for this live
        // handshake only.
        let leaf = selected.cert.first().cloned();
        let _ = SELECTED_LEAF.try_with(|slot| {
            *slot.borrow_mut() = leaf;
        });
        let algorithms = shared_sigalgs(&offered);
        let _ = SELECTED_SIGALGS.try_with(|slot| {
            *slot.borrow_mut() = Some(algorithms);
        });
        Some(selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_covers_one_label_only() {
        assert!(matches("*.example.test", "a.example.test"));
        assert!(!matches("*.example.test", "example.test"));
        assert!(!matches("*.example.test", "otherexample.test"));
        assert!(!matches("*.example.test", ".example.test"));
        assert!(!matches("*.example.test", "a.b.example.test"));
        assert!(matches("example.test", "example.test"));
        assert!(!matches("example.test", "a.example.test"));
    }

    #[test]
    fn shared_sigalgs_follow_server_order() {
        let offered = [
            SignatureScheme::ED25519,
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::ECDSA_SHA1_Legacy,
        ];
        assert_eq!(
            shared_sigalgs(&offered),
            vec![
                "ECDSA+SHA256",
                "Ed25519+UNDEF",
                "RSA-PSS+SHA256",
                "RSA+SHA256",
            ]
        );
        let mut reversed = offered;
        reversed.reverse();
        assert_eq!(shared_sigalgs(&reversed), shared_sigalgs(&offered));
        assert!(shared_sigalgs(&[]).is_empty());
        assert!(shared_sigalgs(&[SignatureScheme::ECDSA_SHA1_Legacy]).is_empty());
    }

    #[test]
    fn patterns_are_normalized_and_bounded() {
        assert_eq!(normalize("Example.Test").unwrap(), "example.test");
        assert_eq!(normalize("*.Example.Test").unwrap(), "*.example.test");
        assert!(normalize("").is_err());
        assert!(normalize("*.*.test").is_err());
        assert!(normalize("a.*.test").is_err());
        assert!(normalize(".test").is_err());
        assert!(normalize("test.").is_err());
        assert!(normalize(&"a".repeat(MAX_PATTERN + 1)).is_err());
    }
}
