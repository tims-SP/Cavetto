//! Rustls with an explicit host root store. Use the legacy Common Name
//! only for DNS names and only when the certificate has no SAN extension.
//! Spec: docs/specs/node-compat.md
use super::{Incoming, Stream};
use rustls::{
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_cert_signed_by_trust_anchor, WebPkiServerVerifier,
    },
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::ParsedCertificate,
    DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
};
use std::{sync::Arc, time::Duration};
use x509_parser::prelude::*;

#[derive(Clone, Debug)]
pub(super) struct Alias {
    identity: CertificateDer<'static>,
    reference: ServerName<'static>,
}

pub(super) fn aliases(
    pem: Option<&str>,
    names: std::collections::BTreeMap<String, String>,
) -> anyhow::Result<std::collections::BTreeMap<String, Alias>> {
    let mut result = std::collections::BTreeMap::new();
    for (sni, reference) in names {
        let identity = rustls_pemfile::certs(&mut pem.unwrap_or_default().as_bytes())
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing local TLS certificate"))??;
        let reference = ServerName::try_from(reference)?;
        result.insert(
            sni.to_ascii_lowercase(),
            Alias {
                identity,
                reference,
            },
        );
    }
    Ok(result)
}

#[derive(Debug)]
struct HostVerifier {
    alias: Option<Alias>,
    direct: Option<CertificateDer<'static>>,
    roots: Arc<RootCertStore>,
    provider: Arc<rustls::crypto::CryptoProvider>,
    verifier: Arc<WebPkiServerVerifier>,
}

fn leaf(der: &[u8]) -> Option<X509Certificate<'_>> {
    let (remaining, cert) = X509Certificate::from_der(der).ok()?;
    remaining.is_empty().then_some(cert)
}

pub(super) fn self_signed_leaf(conn: &rustls::ClientConnection) -> bool {
    conn.peer_certificates()
        .and_then(|certs| certs.first())
        .and_then(|der| leaf(der))
        .is_some_and(|cert| cert.issuer() == cert.subject() && cert.verify_signature(None).is_ok())
}

fn legacy_name_matches(end: &CertificateDer<'_>, name: &ServerName<'_>) -> bool {
    let ServerName::DnsName(host) = name else {
        return false;
    };
    let Some(cert) = leaf(end) else { return false };
    if !matches!(cert.subject_alternative_name(), Ok(None)) {
        return false;
    }
    let mut names = cert.subject().iter_common_name();
    matches!((names.next(),names.next()),(Some(cn),None) if cn.as_str().is_ok_and(|value|value.eq_ignore_ascii_case(host.as_ref())))
}

// Direct trust is limited to a host-provisioned self-signed identity on
// this generation's own listener. It is an exact certificate pin, never a
// fallback on a chain validation error. Rustls still verifies possession
// of the corresponding private key during the handshake.
fn direct_identity_valid(cert: &CertificateDer<'_>, name: &ServerName<'_>, now: UnixTime) -> bool {
    let Some(x) = leaf(cert) else { return false };
    let Ok(time) = ASN1Time::from_timestamp(now.as_secs() as i64) else {
        return false;
    };
    if x.subject() != x.issuer()
        || !x.validity().is_valid_at(time)
        || x.signature_algorithm != x.tbs_certificate.signature
        || x.extensions_map().is_err()
        || x.verify_signature(None).is_err()
    {
        return false;
    }
    for ext in x.extensions() {
        match ext.parsed_extension() {
            ParsedExtension::KeyUsage(u) if u.digital_signature() => (),
            ParsedExtension::ExtendedKeyUsage(u) if u.server_auth => (),
            ParsedExtension::SubjectKeyIdentifier(_)
            | ParsedExtension::AuthorityKeyIdentifier(_)
            | ParsedExtension::BasicConstraints(_)
            | ParsedExtension::SubjectAlternativeName(_) => (),
            _ => return false,
        }
    }
    legacy_name_matches(cert, name)
        || ParsedCertificate::try_from(cert)
            .is_ok_and(|parsed| rustls::client::verify_server_name(&parsed, name).is_ok())
}

impl ServerCertVerifier for HostVerifier {
    fn verify_server_cert(
        &self,
        end: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if let Some(pinned) = &self.direct {
            if !chain.is_empty() || end != pinned || !direct_identity_valid(end, name, now) {
                return Err(Error::InvalidCertificate(
                    rustls::CertificateError::ApplicationVerificationFailure,
                ));
            }
            return Ok(ServerCertVerified::assertion());
        }
        // The host, never application DNS, can name its own pinned service.
        // Require the exact host certificate AND the full CA and name checks.
        let name = match &self.alias {
            Some(alias) if &alias.identity == end => &alias.reference,
            Some(_) => {
                return Err(Error::InvalidCertificate(
                    rustls::CertificateError::ApplicationVerificationFailure,
                ))
            }
            None => name,
        };
        if legacy_name_matches(end, name) {
            // Identical webpki server chain, time, purpose and signature
            // validation to the SAN path, using only the supplied host roots.
            let parsed = ParsedCertificate::try_from(end)?;
            verify_server_cert_signed_by_trust_anchor(
                &parsed,
                &self.roots,
                chain,
                now,
                self.provider.signature_verification_algorithms.all,
            )?;
            return Ok(ServerCertVerified::assertion());
        }
        self.verifier
            .verify_server_cert(end, chain, name, ocsp, now)
    }
    fn verify_tls12_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.verifier.verify_tls12_signature(msg, cert, sig)
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.verifier.verify_tls13_signature(msg, cert, sig)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.verifier.supported_verify_schemes()
    }
}

pub(super) fn connector(
    pem: &str,
    direct: bool,
    alias: Option<Alias>,
    protocols: Vec<Vec<u8>>,
    version: Option<&str>,
) -> Result<tokio_rustls::TlsConnector, String> {
    let mut roots = RootCertStore::empty();
    let mut pinned = None;
    for cert in rustls_pemfile::certs(&mut pem.as_bytes()) {
        let cert = cert.map_err(|e| e.to_string())?;
        if direct && pinned.replace(cert.clone()).is_some() {
            return Err("direct TLS identity requires exactly one certificate".into());
        }
        roots.add(cert).map_err(|e| e.to_string())?;
    }
    let roots = Arc::new(roots);
    let provider = Arc::new(super::super::node_crypto::tls_provider());
    let verifier = WebPkiServerVerifier::builder_with_provider(roots.clone(), provider.clone())
        .build()
        .map_err(|e| e.to_string())?;
    let mut cfg = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(super::tls_versions(version))
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(HostVerifier {
            alias,
            direct: pinned,
            roots,
            provider,
            verifier,
        }))
        .with_no_client_auth();
    cfg.alpn_protocols = protocols;
    Ok(tokio_rustls::TlsConnector::from(Arc::new(cfg)))
}

pub(super) async fn connect(
    tcp: impl Incoming + 'static,
    name: &str,
    pem: &str,
    direct: bool,
    alias: Option<Alias>,
    protocols: Vec<Vec<u8>>,
) -> Result<Stream, String> {
    let aliased = alias.is_some();
    let server = ServerName::try_from(name.to_owned()).map_err(|e| e.to_string())?;
    let tcp: Box<dyn Incoming> = Box::new(tcp);
    let stream = tokio::time::timeout(
        Duration::from_secs(5),
        connector(pem, direct, alias, protocols, None)?.connect(server, tcp),
    )
    .await
    .map_err(|_| "TLS timeout")?
    .map_err(|e| e.to_string())?;
    Ok(Stream::ExplicitCa(Box::new(stream), aliased))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_local_identity_requires_valid_signature_time_and_name() {
        let pair = rcgen::generate_simple_self_signed(vec!["service.test".into()]).unwrap();
        let cert = pair.cert.der();
        let name = ServerName::try_from("service.test").unwrap();
        let wrong = ServerName::try_from("other.test").unwrap();
        assert!(direct_identity_valid(cert, &name, UnixTime::now()));
        assert!(!direct_identity_valid(cert, &wrong, UnixTime::now()));
        assert!(!direct_identity_valid(
            cert,
            &name,
            UnixTime::since_unix_epoch(Duration::ZERO)
        ));
        let mut bytes = cert.to_vec();
        *bytes.last_mut().unwrap() ^= 1;
        assert!(!direct_identity_valid(
            &bytes.into(),
            &name,
            UnixTime::now()
        ));
        assert!(connector(&pair.cert.pem().repeat(2), true, None, Vec::new(), None).is_err());
    }

    #[test]
    fn explicit_ca_verifies_hostname() {
        let pem = include_str!("../../tests/fixtures/node-tls/server.pem");
        let cert = rustls_pemfile::certs(&mut pem.as_bytes())
            .next()
            .unwrap()
            .unwrap();
        let host = ServerName::try_from("wrong.example").unwrap();
        assert!(!legacy_name_matches(&cert, &host));
        assert!(connector("", false, None, Vec::new(), None).is_err());
    }
}
