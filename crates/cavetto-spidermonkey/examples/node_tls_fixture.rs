//! Ephemeral test identity for tools/node-compat/run-{linux,p0}-ci.sh.
//! Spec: docs/specs/node-compat.md
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose,
};
use std::{env, fs, path::PathBuf};
use time::{Duration, OffsetDateTime};

fn params(name: &str, hosts: Vec<String>) -> Result<CertificateParams, rcgen::Error> {
    let mut params = CertificateParams::new(hosts)?;
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::minutes(5);
    params.not_after = now + Duration::days(2);
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, name);
    Ok(params)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(env::args_os().nth(1).ok_or("missing fixture directory")?);
    let mut ca = params("Cavetto fixture CA", vec![])?;
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let issuer = KeyPair::generate()?;
    let root = ca.self_signed(&issuer)?;
    let mut leaf = params("localhost", vec!["localhost".into(), "127.0.0.1".into()])?;
    leaf.is_ca = IsCa::ExplicitNoCa;
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    let mode = env::args().nth(2);
    let key = match mode.as_deref() {
        #[cfg(feature = "node-compat")]
        Some("rsa") => {
            use rsa::pkcs8::EncodePrivateKey as _;
            let key = rsa::PrivateKey::new(&mut getrandom::SysRng, 2048)?;
            KeyPair::try_from(key.to_pkcs8_der()?.as_bytes())?
        }
        Some("ecdsa") | None => KeyPair::generate()?,
        _ => return Err("unsupported TLS key type".into()),
    };
    // The R5 client trusts the individual server certificate. The database
    // and HTTP fixtures instead distribute a separate ephemeral trust root.
    let cert = if mode.is_some() {
        leaf.self_signed(&key)?
    } else {
        leaf.signed_by(&key, &root, &issuer)?
    };
    if mode.is_none() {
        fs::write(dir.join("ca.pem"), root.pem())?;
    }
    fs::write(dir.join("server.pem"), cert.pem())?;
    fs::write(dir.join("server.key"), key.serialize_pem())?;
    Ok(())
}
