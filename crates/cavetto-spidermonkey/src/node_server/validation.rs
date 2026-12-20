//! Node 24 permits additional Latin-1 control bytes in ordinary header
//! values when explicitly requested. Hyper must still parse and validate
//! every request line, field name, framing field and message boundary.
use hyper::header::*;

pub(super) const RELAXED: u64 = 1 << 10;
pub(super) const LENIENT_TRANSFER: u64 = 1 << 3;

pub(super) fn extra(byte: u8) -> bool {
    matches!(byte, 1..=8 | 11..=12 | 14..=31 | 127)
}
pub(super) fn ordinary(name: &HeaderName) -> bool {
    !matches!(
        *name,
        HOST | CONTENT_LENGTH | TRANSFER_ENCODING | CONNECTION | TE | TRAILER | UPGRADE | EXPECT
    )
}

// The mask is length preserving. Only the verified fields exposed to JS
// recover their original bytes. Never change message delimiters or body.
pub(super) fn mask(head: &[u8]) -> Option<Vec<u8>> {
    let mut result = None;
    let mut start = head.iter().position(|&b| b == b'\n')? + 1;
    for line in head[start..].split_inclusive(|&b| b == b'\n') {
        if line == b"\r\n" || line == b"\n" {
            break;
        }
        if let Some(colon) = line.iter().position(|&b| b == b':') {
            let value = &line[colon + 1..];
            if value.iter().copied().any(extra)
                && HeaderName::from_bytes(&line[..colon]).is_ok_and(|name| ordinary(&name))
            {
                let bytes = result.get_or_insert_with(|| head.to_vec());
                for b in &mut bytes[start + colon + 1..start + line.len()] {
                    if extra(*b) {
                        *b = b'?';
                    }
                }
            }
        }
        start += line.len();
    }
    result
}
