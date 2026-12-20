// Spec: docs/specs/node-compat.md
use serde_json::Value;

// RFC 7301 ProtocolNameList has a two-byte length inside the TLS extension.
// Treat the JavaScript RPC as untrusted, even after convertALPNProtocols.
pub(super) fn decode(value: &Value) -> Result<Vec<Vec<u8>>, String> {
    const INVALID: &str = "EINVAL: malformed TLS ALPN offer";
    if value.is_null() {
        return Ok(Vec::new());
    }
    let bytes = value.as_array().ok_or(INVALID)?;
    if bytes.len() > usize::from(u16::MAX) - 2 {
        return Err(INVALID.into());
    }
    let mut rest = bytes.as_slice();
    let mut names = Vec::new();
    while let Some((length, data)) = rest.split_first() {
        let len = length
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or(INVALID)?;
        if len == 0 || usize::from(len) > data.len() {
            return Err(INVALID.into());
        }
        let (name, tail) = data.split_at(usize::from(len));
        names.push(
            name.iter()
                .map(|b| b.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or(INVALID))
                .collect::<Result<Vec<_>, _>>()?,
        );
        rest = tail;
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::decode;
    use serde_json::json;

    #[test]
    fn preserves_order_and_opaque_bytes() {
        assert!(decode(&json!(null)).unwrap().is_empty());
        assert_eq!(
            decode(&json!([2, 104, 50, 1, 255])).unwrap(),
            vec![b"h2".to_vec(), vec![255]]
        );
    }

    #[test]
    fn rejects_invalid_lengths_types_and_bytes() {
        for invalid in [
            json!(true),
            json!([0]),
            json!([2, 104]),
            json!([1, -1]),
            json!([1, 256]),
            json!([1, 1.2]),
            json!([1, 1, 0]),
            json!(vec![1; 65534]),
        ] {
            assert!(decode(&invalid).is_err());
        }
    }
}
