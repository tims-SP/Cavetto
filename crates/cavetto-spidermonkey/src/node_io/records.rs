// Spec: docs/specs/node-compat.md
//! One record decoder per direction. No payload bytes survive a call.

#[derive(Default)]
pub(crate) struct Records {
    header: [u8; 5],
    header_len: usize,
    remaining: usize,
    saw_ccs: bool,
    saw_cleartext_handshake: bool,
}

impl Records {
    pub(crate) fn feed(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(u8, u16, u16, Option<&'static str>),
    ) {
        let mut i = 0;
        while i < bytes.len() {
            if self.remaining > 0 {
                let take = self.remaining.min(bytes.len() - i);
                self.remaining -= take;
                i += take;
                continue;
            }
            while self.header_len < 5 && i < bytes.len() {
                self.header[self.header_len] = bytes[i];
                i += 1;
                self.header_len += 1;
            }
            if self.header_len < 5 {
                return;
            }

            let record_type = self.header[0];
            let version = u16::from_be_bytes([self.header[1], self.header[2]]);
            let length = u16::from_be_bytes([self.header[3], self.header[4]]);
            let payload = length as usize;
            // Encrypted records can exceed the 16 KiB plaintext limit.
            // Skip exactly the wire length, even when fragmented over reads.
            if payload != 0 && i == bytes.len() {
                return;
            }
            self.header_len = 0;
            let avail = bytes.len() - i;
            let name = if record_type == 22
                && !self.saw_ccs
                && !self.saw_cleartext_handshake
                && payload > 0
                && avail > 0
            {
                match bytes[i] {
                    1 => Some("ClientHello"),
                    2 => Some("ServerHello"),
                    _ => None,
                }
            } else {
                None
            };
            if record_type == 20 {
                self.saw_ccs = true;
            }
            if record_type == 22 && payload != 0 {
                self.saw_cleartext_handshake = true;
            }
            emit(record_type, version, length, name);
            let take = payload.min(avail);
            self.remaining = payload - take;
            i += take;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(t: u8, v: u16, p: &[u8]) -> Vec<u8> {
        let mut out = vec![
            t,
            (v >> 8) as u8,
            v as u8,
            (p.len() >> 8) as u8,
            p.len() as u8,
        ];
        out.extend_from_slice(p);
        out
    }

    fn collect(bytes: &[u8]) -> Vec<(u8, u16, u16, Option<&'static str>)> {
        let mut r = Records::default();
        let mut seen = Vec::new();
        r.feed(bytes, |t, v, l, n| seen.push((t, v, l, n)));
        seen
    }

    #[test]
    fn empty() {
        assert!(collect(&[]).is_empty());
    }

    #[test]
    fn split_and_coalesced() {
        let a = frame(22, 0x0301, &[1, 0, 0, 0]);
        let b = frame(20, 0x0303, &[]);
        let mut all = a.clone();
        all.extend_from_slice(&b);
        let mut r = Records::default();
        let mut seen = Vec::new();
        for byte in all.chunks(1) {
            r.feed(byte, |t, v, l, n| seen.push((t, v, l, n)));
        }
        assert_eq!(
            seen,
            vec![(22, 0x0301, 4, Some("ClientHello")), (20, 0x0303, 0, None)]
        );
    }

    #[test]
    fn only_first_cleartext_handshake_named() {
        let first = frame(22, 0x0301, &[2, 0, 0]);
        let later = frame(22, 0x0303, &[1, 0, 0]);
        let mut all = first;
        all.extend_from_slice(&later);
        let seen = collect(&all);
        assert_eq!(seen[0], (22, 0x0301, 3, Some("ServerHello")));
        assert_eq!(seen[1], (22, 0x0303, 3, None));
    }

    #[test]
    fn encrypted_handshake_after_ccs_not_parsed() {
        let mut all = frame(20, 0x0303, &[]);
        all.extend_from_slice(&frame(22, 0x0303, &[1, 0, 0]));
        let seen = collect(&all);
        assert_eq!(seen[0], (20, 0x0303, 0, None));
        assert_eq!(seen[1], (22, 0x0303, 3, None));
    }

    #[test]
    fn non_handshake_never_named() {
        let seen = collect(&frame(23, 0x0303, &[1]));
        assert_eq!(seen, vec![(23, 0x0303, 1, None)]);
    }
}
