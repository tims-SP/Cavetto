//! h2 serializes pseudoheaders in a fixed order and groups duplicate names.
//! Preserve application order when moving stateless representations. Never
//! change the order of dynamic-table insertions or references.
use super::{id, next_flag, END_HEADERS};
use simoom_hpack::{decode_integer, encode_string};
use std::{
    collections::{HashMap, VecDeque},
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{ready, Context, Poll},
};
use tokio::io::AsyncWrite;

#[derive(Clone, Default)]
pub(super) struct Plans(Arc<Mutex<VecDeque<Pending>>>);

struct Pending {
    stream: u32,
    informational: usize,
    final_plan: Option<Plan>,
}

struct Plan {
    // Each entry is the desired position and, for a repeated field, the
    // literal name to use instead of its now potentially stale dynamic index.
    positions: Vec<(usize, Option<String>)>,
}

impl Plans {
    pub(super) fn register(
        &self,
        id: u32,
        order: &[String],
        fields: &hyper::HeaderMap,
        request: bool,
    ) {
        if order.len() > 1024 {
            return;
        }
        let mut indexes = HashMap::<&str, VecDeque<usize>>::new();
        for (i, key) in order.iter().enumerate() {
            indexes.entry(key).or_default().push_back(i);
        }
        let mut positions = Vec::new();
        if request {
            // h2 emits an extended CONNECT protocol after the URI pseudoheaders.
            let pseudo: &[&str] = if indexes.contains_key(":protocol") {
                &[":method", ":scheme", ":authority", ":path", ":protocol"]
            } else {
                &[":method", ":scheme", ":authority", ":path"]
            };
            for &key in pseudo {
                let Some(i) = indexes.get_mut(key).and_then(VecDeque::pop_front) else {
                    return;
                };
                if i >= pseudo.len() {
                    return;
                }
                positions.push((i, None));
            }
        } else {
            positions.push((0, None));
        }
        for key in fields.keys() {
            let Some(indices) = indexes.get_mut(key.as_str()) else {
                return;
            };
            for (index, _) in fields.get_all(key).iter().enumerate() {
                let Some(i) = indices.pop_front() else { return };
                positions.push((
                    i + usize::from(!request),
                    (index != 0).then(|| key.to_string()),
                ));
            }
        }
        if positions.len() != order.len() + usize::from(!request)
            || positions.iter().enumerate().all(|(i, (pos, _))| i == *pos)
        {
            return;
        }
        self.enqueue(id, Some(Plan { positions }));
    }

    pub(super) fn interim(&self, id: u32) {
        self.enqueue(id, None);
    }

    // A final response can be queued before the transport writes its 1xx
    // predecessors. Account for the latter separately on each stream.
    fn enqueue(&self, stream: u32, plan: Option<Plan>) {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = queue.iter_mut().find(|p| p.stream == stream) {
            if let Some(plan) = plan {
                entry.final_plan = Some(plan);
            } else {
                entry.informational = entry.informational.saturating_add(1);
            }
        } else if queue.len() < 64 {
            queue.push_back(Pending {
                stream,
                informational: usize::from(plan.is_none()),
                final_plan: plan,
            });
        }
    }

    fn take(&self, stream: u32) -> Option<Plan> {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let index = queue.iter().position(|p| p.stream == stream)?;
        let entry = &mut queue[index];
        if entry.informational != 0 {
            entry.informational -= 1;
            if entry.informational == 0 && entry.final_plan.is_none() {
                queue.remove(index);
            }
            return None;
        }
        queue.remove(index)?.final_plan
    }
    fn reset(&self, stream: u32) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|p| p.stream != stream);
    }
}

impl Plan {
    fn apply(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let mut pos = 0;
        while bytes.get(pos)? & 0xe0 == 0x20 {
            decode_integer(bytes, &mut pos, 5).ok()?;
        }
        let mut out = bytes.get(..pos)?.to_vec();
        let mut ordered = vec![Vec::new(); self.positions.len()];
        let mut last_stateful = None;
        for (destination, repeated) in &self.positions {
            let start = pos;
            let never = next_flag(bytes, &mut pos)?;
            let field = bytes.get(start..pos)?;
            let first = field[0];
            let dest = ordered.get_mut(*destination)?;
            if let Some(name) = repeated {
                // h2 encodes each subsequent value as a literal without
                // indexing. Re-emit its name but leave the value intact.
                if first & 0xe0 != 0 {
                    return None;
                }
                let mut cursor = 0;
                let index = decode_integer(field, &mut cursor, 4).ok()?;
                if index == 0 {
                    dest.extend_from_slice(field);
                } else {
                    dest.push(if never { 0x10 } else { 0 });
                    encode_string(name.as_bytes(), false, dest);
                    dest.extend_from_slice(field.get(cursor..)?);
                }
            } else {
                // Static indices and literals using static names can move
                // freely. Anything else must keep its dynamic table context.
                let fixed = if first & 0x80 != 0 {
                    first & 0x7f <= 61
                } else if first & 0xe0 == 0 {
                    decode_integer(field, &mut 0, 4).ok()? <= 61
                } else {
                    false
                };
                if !fixed {
                    if last_stateful.is_some_and(|prev| prev >= *destination) {
                        return None;
                    }
                    last_stateful = Some(*destination);
                }
                dest.extend_from_slice(field);
            }
        }
        if pos != bytes.len() {
            return None;
        }
        for field in ordered {
            out.extend_from_slice(&field);
        }
        (out.len() <= 16384).then_some(out)
    }
}

// Keep h2's coalesced writes together. In particular, splitting a final
// DATA frame from GOAWAY can race a graceful close. Buffer one bounded
// write plus at most one previously fragmented header frame.
pub(super) struct Writer {
    plans: Plans,
    remaining: usize,
    header: Vec<u8>,
    plan: Option<Plan>,
    pending: Vec<u8>,
    offset: usize,
}

impl Writer {
    pub(super) fn new(plans: Plans, server: bool) -> Self {
        Self {
            plans,
            remaining: if server { 0 } else { 24 },
            header: vec![],
            plan: None,
            pending: vec![],
            offset: 0,
        }
    }
    pub(super) fn drain<I: AsyncWrite + Unpin>(
        &mut self,
        io: &mut I,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        while self.offset < self.pending.len() {
            let n = ready!(Pin::new(&mut *io).poll_write(cx, &self.pending[self.offset..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.offset += n;
        }
        self.pending.clear();
        self.offset = 0;
        Poll::Ready(Ok(()))
    }
    pub(super) fn write<I: AsyncWrite + Unpin>(
        &mut self,
        io: &mut I,
        cx: &mut Context<'_>,
        src: &[u8],
    ) -> Poll<io::Result<usize>> {
        ready!(self.drain(io, cx))?;
        let n = src.len().min(16384);
        let mut part = &src[..n];
        while !part.is_empty() {
            if self.remaining != 0 && self.plan.is_none() {
                let size = self.remaining.min(part.len());
                self.pending.extend_from_slice(&part[..size]);
                part = &part[size..];
                self.remaining -= size;
                continue;
            }
            if self.header.len() < 9 {
                let size = (9 - self.header.len()).min(part.len());
                self.header.extend_from_slice(&part[..size]);
                part = &part[size..];
                if self.header.len() < 9 {
                    break;
                }
                let h = &self.header;
                self.remaining = u32::from_be_bytes([0, h[0], h[1], h[2]]) as usize;
                // A fragmented block still consumes one HEADERS position.
                // CONTINUATION frames and oversized blocks pass through.
                if let Some(stream) = id(&h[5..]) {
                    if h[3] == 1 {
                        let plan = self.plans.take(stream);
                        if h[4] & !1 == END_HEADERS && self.remaining <= 16384 {
                            self.plan = plan;
                        }
                    } else if h[3] == 3 {
                        self.plans.reset(stream);
                    }
                }
            }
            if let Some(plan) = &self.plan {
                let size = self.remaining.min(part.len());
                self.header.extend_from_slice(&part[..size]);
                self.remaining -= size;
                part = &part[size..];
                if self.remaining != 0 {
                    break;
                }
                if let Some(new) = plan.apply(&self.header[9..]) {
                    self.header.truncate(9);
                    self.header[..3].copy_from_slice(&(new.len() as u32).to_be_bytes()[1..]);
                    self.header.extend_from_slice(&new);
                }
                self.plan = None;
            }
            self.pending.append(&mut self.header);
        }
        Poll::Ready(Ok(n))
    }
}
