//! Static Web host adapter for CON-INSTALL-TRUST. Mode 0 returns only
//! review metadata. Mode 1 requires the approved whole-package digest and
//! returns a header followed by the verified app.js bytes, never a path.
//! Mode 2 parses a raw discovery catalog without a key or execution rights.
use cavetto_core::app;
use std::io::{self, Read, Write};

fn verify(mut input: impl Read, mut output: impl Write) -> Option<()> {
    let mut mode = [0_u8];
    let mut public_key = [0_u8; 32];
    let mut digest = [0_u8; 64];
    input.read_exact(&mut mode).ok()?;
    if mode[0] == 2 {
        let mut bytes = Vec::new();
        // One extra byte distinguishes a valid prefix from an oversized response.
        input
            .take(app::registry::CATALOG_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        let catalog = app::registry::parse(&bytes).ok()?;
        return serde_json::to_writer(output, &catalog).ok();
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn read(mode: u8, bytes: &[u8]) -> Option<Value> {
        let input = io::Cursor::new([mode]).chain(bytes);
        let mut output = Vec::new();
        if verify(input, &mut output).is_none() {
            assert!(output.is_empty());
            return None;
        }
        Some(serde_json::from_slice(&output).unwrap())
    }

    #[test]
    fn discovery_needs_no_key_and_cannot_approve_a_package() {
        let listing = json!({
            "id":"org.example.journal", "name":"日记", "version":1,
            "publisher":"1".repeat(64), "digest":"a".repeat(64),
            "capabilities":["file.picker","storage.app"]
        });
        let data = json!({"applications":[listing]});
        let bytes = serde_json::to_vec(&data).unwrap();
        assert_eq!(read(2, &bytes), Some(data));
        for mode in [0, 1, 3] {
            assert_eq!(read(mode, &bytes), None);
        }
        let duplicate = json!({"applications":[listing, listing]});
        assert_eq!(read(2, &serde_json::to_vec(&duplicate).unwrap()), None);
        assert_eq!(read(2, br#"{"applications":[],"applications":[]}"#), None);
        assert_eq!(read(2, b"[[]]"), None);
        let positional = json!({"applications":[[
            "org.example.journal", 1, "日记", "1".repeat(64),
            ["file.picker","storage.app"], "a".repeat(64)
        ]]});
        assert_eq!(read(2, &serde_json::to_vec(&positional).unwrap()), None);
    }

    #[test]
    fn discovery_checks_the_whole_body_including_trailing_whitespace() {
        let mut bytes = br#"{"applications":[]}"#.to_vec();
        bytes.resize(512 * 1024, b' ');
        assert_eq!(read(2, &bytes), Some(json!({"applications":[]})));
        bytes.push(b' ');
        assert_eq!(read(2, &bytes), None);
    }
}
