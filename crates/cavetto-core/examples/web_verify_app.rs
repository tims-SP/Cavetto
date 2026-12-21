//! Static Web host adapter for CON-INSTALL-TRUST. Mode 0 returns only
//! review metadata. Mode 1 requires the approved whole-package digest and
//! returns a header followed by the verified app.js bytes, never a path.
use cavetto_core::app;
use std::io::{self, Read, Write};

fn verify(mut input: impl Read, mut output: impl Write) -> Option<()> {
    let mut mode = [0_u8];
    let mut public_key = [0_u8; 32];
    let mut digest = [0_u8; 64];
    input.read_exact(&mut mode).ok()?;
    input.read_exact(&mut public_key).ok()?;
    match mode[0] {
        0 => (),
        1 => input.read_exact(&mut digest).ok()?,
        _ => return None,
    }
    let mut bytes = Vec::new();
    input
        .take(app::MAX_PACKAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if mode[0] == 0 {
        let info = app::verify(&bytes, &public_key).ok()?;
        return serde_json::to_writer(output, &info).ok();
    }
    let entry = app::verify_entry(&bytes, &public_key, std::str::from_utf8(&digest).ok()?).ok()?;
    let header = serde_json::json!({
        "info": entry.info,
        "entry": entry.entry,
        "source_digest": entry.source_digest,
        "code_revision": entry.code_revision,
    });
    writeln!(output, "{header}").ok()?;
    output.write_all(entry.source.as_bytes()).ok()
}

fn main() {
    if verify(io::stdin().lock(), io::stdout().lock()).is_none() {
        // Never print parser errors or file contents on rejection.
        println!("null");
    }
}
