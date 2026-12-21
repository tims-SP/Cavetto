// Hyper formats the HTTP/1 response into a contiguous head. It does not
// expose its private HeaderCaseMap to servers. Restore only the spelling
// of validated field names and explicitly relaxed non-framing values.
use super::chunked;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct Names {
    values: HashMap<String, VecDeque<(String, Option<Vec<u8>>)>>,
    pub(super) trailers: Option<chunked::Fields>,
}

impl Names {
    pub(super) fn push(&mut self, name: &str, raw: Option<Vec<u8>>) {
        self.values
            .entry(name.to_ascii_lowercase())
            .or_default()
            .push_back((name.to_owned(), raw));
    }

    fn restore(mut self, src: &[u8]) -> Option<Vec<u8>> {
        // The host permits 16 KiB of fields. Allow space for the status
        // line and fields added by Hyper. Never scan or copy a large body.
        let src = &src[..src.len().min(18 * 1024)];
        if !src.starts_with(b"HTTP/1.") {
            return None;
        }
        let end = src.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
        let mut output = None;
        let mut offset = 0;
        for line in src[..end].split_inclusive(|&b| b == b'\n') {
            if let Some(colon) = line.iter().position(|&b| b == b':') {
                let name = std::str::from_utf8(&line[..colon]).ok()?;
                if let Some((original, value)) = self
                    .values
                    .get_mut(&name.to_ascii_lowercase())
                    .and_then(VecDeque::pop_front)
                {
                    if let Some(raw) = value {
                        let start = colon + 2;
                        if line.len() == start + raw.len() + 2
                            && line[start..start + raw.len()]
                                .iter()
                                .zip(&raw)
                                .all(|(&a, &b)| {
                                    a == b || (a == b'?' && super::validation::extra(b))
                                })
                        {
                            output.get_or_insert_with(|| src.to_vec())
                                [offset + start..offset + start + raw.len()]
                                .copy_from_slice(&raw);
                        }
                    }
                    if name != original && name.eq_ignore_ascii_case(&original) {
                        let out = output.get_or_insert_with(|| src.to_vec());
                        out[offset..offset + colon].copy_from_slice(original.as_bytes());
                    }
                }
            }
            offset += line.len();
        }
        output
    }
}

#[derive(Clone, Default)]
pub(super) struct PendingNames(Arc<Mutex<Option<Names>>>);

impl PendingNames {
    pub(super) fn set(&self, names: Names) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(names);
    }
}

#[derive(Default)]
pub(super) struct Writer {
    pub(super) names: PendingNames,
    pending: Option<(Vec<u8>, Vec<u8>, usize)>,
}

impl Writer {
    pub(super) fn prepare<'a>(
        &'a mut self,
        src: &'a [u8],
        output: &mut chunked::Output,
    ) -> &'a [u8] {
        if self.pending.is_none() && !src.is_empty() {
            let names = self
                .names
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            self.pending = names
                .and_then(|mut n| {
                    output.begin(src, n.trailers.take());
                    n.restore(src)
                })
                .map(|data| (src[..data.len()].to_vec(), data, 0));
        }
        if let Some((original, data, offset)) = &self.pending {
            let n = src.len().min(data.len() - offset);
            let part = &data[*offset..*offset + n];
            if src[..n] == original[*offset..*offset + n] {
                return part;
            }
        }
        src
    }

    pub(super) fn advance(&mut self, written: usize) {
        if let Some((_, data, offset)) = &mut self.pending {
            *offset += written;
            if *offset >= data.len() {
                self.pending = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_survives_partial_acceptance_and_skips_the_body() {
        let mut names = Names::default();
        names.push("x-RePeat", None);
        names.push("x-repeat", None);
        let mut writer = Writer::default();
        writer.names.set(names);
        let mut output = chunked::Output::default();
        let raw = b"HTTP/1.1 200 OK\r\nX-Repeat: Value\r\nX-Repeat: 2\r\nDate: today\r\n\r\nX-Repeat: body";
        let mut sent = Vec::new();
        while sent.len() < raw.len() {
            let src = &raw[sent.len()..];
            let _ = writer.prepare(src, &mut output); // first poll pending
            let part = writer.prepare(src, &mut output);
            let n = part.len().min(3);
            sent.extend_from_slice(&part[..n]);
            writer.advance(n);
        }
        assert_eq!(sent, b"HTTP/1.1 200 OK\r\nx-RePeat: Value\r\nx-repeat: 2\r\nDate: today\r\n\r\nX-Repeat: body");
        assert_eq!(writer.prepare(raw, &mut output), raw);
    }
}
