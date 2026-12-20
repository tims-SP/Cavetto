//! Per-runtime Node TLS defaults. Application choices may narrow the host's
//! trust store. A public certificate in the inventory is not a network grant.
use base64::{engine::general_purpose::STANDARD, Engine};
use rustls::{pki_types::CertificateDer, ClientConfig, RootCertStore};
use serde_json::Value;
use std::{collections::HashSet, sync::Arc};
use x509_parser::prelude::{FromDer, X509Certificate};

fn pem(cert: &CertificateDer<'_>) -> String {
    let encoded = STANDARD.encode(cert.as_ref());
    let mut result = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in encoded.as_bytes().chunks(64) {
        result.extend(line.iter().copied().map(char::from));
        result.push('\n');
    }
    result.push_str("-----END CERTIFICATE-----\n");
    result
}

pub(super) struct Trust {
    pub(super) bundle: Arc<str>,
    pub(super) config: Option<Arc<ClientConfig>>,
}

impl Trust {
    pub(super) fn new(bundle: &str) -> Result<Self, String> {
        let config = if bundle.is_empty() {
            None
        } else {
            let mut roots = RootCertStore::empty();
            for cert in rustls_pemfile::certs(&mut bundle.as_bytes()) {
                roots
                    .add(cert.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            }
            if roots.is_empty() {
                return Err("empty trust root".into());
            }
            Some(Arc::new(
                ClientConfig::builder_with_provider(Arc::new(crate::node_crypto::tls_provider()))
                    .with_safe_default_protocol_versions()
                    .map_err(|e| e.to_string())?
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            ))
        };
        Ok(Self {
            bundle: Arc::from(bundle),
            config,
        })
    }

    fn certificates(&self) -> Result<Vec<CertificateDer<'static>>, String> {
        rustls_pemfile::certs(&mut self.bundle.as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
}

const ASN1_ERROR: &str = "ERR_OSSL_PEM_ASN1_LIB: invalid certificate";
fn parse(entries: &[Value]) -> Result<Vec<CertificateDer<'static>>, String> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for value in entries {
        let text = value
            .as_str()
            .ok_or("ERR_INVALID_ARG_TYPE: expected PEM string")?;
        // Node reads one certificate per entry and ignores non-PEM text.
        let Some(start) = text
            .lines()
            .position(|line| line.trim_end() == "-----BEGIN CERTIFICATE-----")
        else {
            continue;
        };
        let mut lines = text.lines().skip(start + 1);
        let mut body = String::new();
        loop {
            let line = lines
                .next()
                .ok_or("ERR_OSSL_PEM_BAD_END_LINE: missing certificate footer")?;
            if line.trim_end() == "-----END CERTIFICATE-----" {
                break;
            }
            body.extend(line.chars().filter(|c| !c.is_ascii_whitespace()));
        }
        let bytes = STANDARD
            .decode(body)
            .map_err(|_| "ERR_OSSL_PEM_BAD_BASE64_DECODE: invalid base64")?;
        let (remaining, _) = X509Certificate::from_der(&bytes).map_err(|_| ASN1_ERROR)?;
        if !remaining.is_empty() {
            return Err(ASN1_ERROR.into());
        }
        if seen.insert(bytes.clone()) {
            result.push(CertificateDer::from(bytes));
        }
    }
    if result.is_empty() && !entries.is_empty() {
        return Err(
            "ERR_CRYPTO_OPERATION_FAILED: No valid certificates found in the provided array".into(),
        );
    }
    Ok(result)
}

impl super::NodeIo {
    pub(crate) fn ca_inventory(&self, kind: &str) -> Result<Vec<String>, String> {
        match kind {
            "bundled" => Ok(webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .map(pem)
                .collect()),
            "extra" => Ok(self.host_trust.certificates()?.iter().map(pem).collect()),
            // There is no ambient filesystem or operating system trust grant.
            "system" => Ok(Vec::new()),
            _ => Err("ERR_INVALID_ARG_VALUE: unknown CA source".into()),
        }
    }

    pub(crate) fn set_ca(&mut self, entries: &[Value]) -> Result<Vec<String>, String> {
        let requested = parse(entries)?;
        let allowed: HashSet<_> = self.host_trust.certificates()?.into_iter().collect();
        let selected: String = requested
            .iter()
            .filter(|cert| allowed.contains(*cert))
            .map(pem)
            .collect();
        // Do not publish any state until parsing and building rustls both succeeded.
        self.default_trust = Some(Trust::new(&selected)?);
        Ok(requested.iter().map(pem).collect())
    }
}
