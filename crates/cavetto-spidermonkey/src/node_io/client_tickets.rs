//! Spec: docs/specs/node-compat.md
//! Preserve just the opaque ticket field of NewSessionTicket. Neither the
//! session secret nor a rustls session value is serialized for JavaScript.
//! A value is published only when rustls accepts the corresponding session.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{cell::RefCell, collections::VecDeque, future::Future};

#[derive(Default)]
struct Messages {
    header: [u8; 4],
    used: usize,
    remaining: usize,
    body: Option<Vec<u8>>,
    tickets: VecDeque<String>,
}

impl Messages {
    fn feed(&mut self, mut chunk: &[u8], tls13: bool) {
        while !chunk.is_empty() {
            if self.remaining == 0 {
                let n = (4 - self.used).min(chunk.len());
                self.header[self.used..self.used + n].copy_from_slice(&chunk[..n]);
                self.used += n;
                chunk = &chunk[n..];
                if self.used < 4 {
                    return;
                }
                self.used = 0;
                let [kind, a, b, c] = self.header;
                self.remaining = u32::from_be_bytes([0, a, b, c]) as usize;
                // 16-bit ticket plus the TLS 1.3 nonce, extensions and framing.
                self.body = (kind == 4 && self.remaining <= 132_000).then(Vec::new);
            }
            let n = self.remaining.min(chunk.len());
            if let Some(body) = &mut self.body {
                body.extend_from_slice(&chunk[..n]);
            }
            chunk = &chunk[n..];
            self.remaining -= n;
            if self.remaining == 0 {
                if let Some(body) = self.body.take() {
                    if let Some(ticket) = ticket_field(&body, tls13) {
                        if self.tickets.len() < 8 {
                            self.tickets.push_back(STANDARD.encode(ticket));
                        }
                    }
                }
            }
        }
    }
}

fn ticket_field(body: &[u8], tls13: bool) -> Option<&[u8]> {
    // RFC 5077 §3.3 and RFC 8446 §4.6.1.
    let offset = if tls13 {
        9 + usize::from(*body.get(8)?)
    } else {
        4
    };
    let len = u16::from_be_bytes(body.get(offset..offset + 2)?.try_into().ok()?) as usize;
    if len == 0 {
        return None;
    }
    body.get(offset + 2..offset + 2 + len)
}

#[derive(Default)]
struct Client {
    header: [u8; 5],
    used: usize,
    remaining: usize,
    done: bool,
    clear: Messages,
    protected: Messages,
}
impl Client {
    // Initial TLS 1.2 tickets precede ChangeCipherSpec. Stop at the first
    // non-handshake record. TLS 1.3 tickets arrive via rustls instead.
    fn records(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() && !self.done {
            if self.remaining == 0 {
                let n = (5 - self.used).min(bytes.len());
                self.header[self.used..self.used + n].copy_from_slice(&bytes[..n]);
                self.used += n;
                bytes = &bytes[n..];
                if self.used < 5 {
                    return;
                }
                self.used = 0;
                if self.header[0] != 22 {
                    self.done = true;
                    return;
                }
                self.remaining = u16::from_be_bytes([self.header[3], self.header[4]]) as usize;
            }
            let n = self.remaining.min(bytes.len());
            self.clear.feed(&bytes[..n], false);
            bytes = &bytes[n..];
            self.remaining -= n;
        }
    }
}

tokio::task_local! {static CLIENT:RefCell<Client>;}
pub(super) async fn scope<F: Future>(enabled: bool, f: F) -> F::Output {
    if enabled {
        CLIENT.scope(RefCell::new(Client::default()), f).await
    } else {
        f.await
    }
}
pub(super) fn records(bytes: &[u8]) {
    let _ = CLIENT.try_with(|c| c.borrow_mut().records(bytes));
}
pub(super) fn handshake(bytes: &[u8]) {
    let _ = CLIENT.try_with(|c| c.borrow_mut().protected.feed(bytes, true));
}
pub(super) fn accepted(tls13: bool) -> Option<String> {
    CLIENT
        .try_with(|c| {
            let mut state = c.borrow_mut();
            if tls13 {
                state.protected.tickets.pop_front()
            } else {
                state.clear.tickets.pop_front()
            }
        })
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_headers_and_cipher_change() {
        let mut c = Client::default();
        let bytes = [
            22, 3, 3, 0, 6, 4, 0, 0, 8, 0, 0, 22, 3, 3, 0, 6, 0, 0, 0, 2, 7, 8, 20, 3, 3, 0, 1, 1,
        ];
        for byte in bytes {
            c.records(&[byte]);
        }
        c.records(&bytes);
        assert_eq!(c.clear.tickets.len(), 1);
        assert_eq!(c.clear.tickets[0], STANDARD.encode([7, 8]));
    }
    #[test]
    fn nonce_and_extensions_are_not_ticket_bytes() {
        let body = [0, 0, 0, 1, 0, 0, 0, 2, 2, 8, 9, 0, 3, 10, 11, 12, 0, 0];
        assert_eq!(ticket_field(&body, true), Some(&[10, 11, 12][..]));
        for n in 0..16 {
            assert!(ticket_field(&body[..n], true).is_none());
        }
    }
}
