//! Stateful codecs belong to one Node task authority. Only the current write
//! owns the codec itself. Closing a busy slot cancels its remaining work without
//! waiting on CPU-bound compression from the JS thread.
use super::{body, empty, TaskResult, MAX_BINARY, MAX_TASKS};
use crate::node_codec::{Brotli, Budget, Flush, Zstd, CANCELLED, INVALID, TRAILING};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

#[derive(Default)]
pub(super) struct Streams(Mutex<Table>);

#[derive(Default)]
struct Table {
    closed: bool,
    next: u64,
    slots: HashMap<u64, Slot>,
}

struct Slot {
    cancelled: Arc<AtomicBool>,
    stream: Option<Stream>,
    // Only Node Transform streams support resetting a member. The original
    // dictionary stays private to this slot and its pending encoder.
    original: Option<(Value, Arc<Vec<u8>>)>,
    finished: bool,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Streams {
    pub(super) fn shutdown(&self) {
        if let Ok(mut table) = self.0.lock() {
            table.closed = true;
            table.slots.clear();
        }
    }

    pub(super) fn run(&self, op: &str, args: &Value, input: Vec<u8>) -> TaskResult {
        let mut table = self.0.lock().map_err(|_| CANCELLED)?;
        if table.closed {
            return Err(CANCELLED.into());
        }
        if op == "open" {
            if table.slots.len() >= MAX_TASKS || table.next >= (1 << 53) - 1 {
                return Err("ENOBUFS: codec stream limit".into());
            }
            let dictionary = Arc::new(input);
            let stream = Stream::new(args, dictionary.clone())?;
            let original = (args[6] == true && !matches!(stream.codec, Codec::Web(_)))
                .then(|| (args.clone(), dictionary));
            let slot = Slot {
                cancelled: stream.budget.cancelled.clone(),
                stream: Some(stream),
                original,
                finished: false,
            };
            table.next += 1;
            let id = table.next;
            table.slots.insert(id, slot);
            return empty(json!(id));
        }
        let id = args[0].as_u64().ok_or(INVALID)?;
        if op == "close" {
            table.slots.remove(&id);
            return empty(Value::Null);
        }
        if op != "write" {
            return Err(INVALID.into());
        }
        let flush = Flush::try_from(&args[1])?;
        let slot = table.slots.get_mut(&id).ok_or(CANCELLED)?;
        let restart = if args[2] == true {
            Some(slot.original.clone().ok_or(INVALID)?)
        } else if slot.finished {
            return Err(INVALID.into());
        } else {
            None
        };
        let keep_member = args[3] == true && slot.original.is_some();
        let mut stream = slot.stream.take().ok_or("EBUSY: pending codec write")?;
        drop(table);
        let result = (|| {
            if let Some((options, dictionary)) = restart {
                // Drop/rebuild CPU state on the write worker, never under the
                // table mutex. The stream's budget and cancellation are shared
                // by all members, even after an explicit FINISH followed by reset.
                stream.budget.check()?;
                stream.codec = Stream::new(&options, dictionary)?.codec;
            }
            stream.write(&input, flush)
        })();
        let mut table = self.0.lock().map_err(|_| CANCELLED)?;
        let slot = table.slots.get_mut(&id).ok_or(CANCELLED)?;
        let consumed = slot.original.as_ref().map(|_| stream.budget.consumed);
        if result.is_ok() && (flush != Flush::Finish || keep_member) {
            slot.finished = flush == Flush::Finish;
            slot.stream = Some(stream);
        } else {
            table.slots.remove(&id);
        }
        // A decoder can finish a valid frame before rejecting the remainder.
        // Only Node's resettable streams expose that position on an error.
        // The slot is already gone and no partial output is returned.
        if let Some(consumed) = consumed.filter(|_| matches!(result, Err(TRAILING))) {
            return empty(json!({"error": TRAILING, "consumed": consumed}));
        }
        let mut response = body(result?)?;
        if let Some(consumed) = consumed {
            response.value = json!(consumed);
        }
        Ok(response)
    }
}

struct Stream {
    codec: Codec,
    budget: Budget,
}

/// Single-shot jobs use the same bounded framing and dictionary handling
/// without registering a long-lived slot.
pub(super) fn one_shot(method: &str, args: &Value, input: &[u8]) -> TaskResult {
    let length = args[2]
        .as_u64()
        .filter(|n| *n <= input.len() as u64)
        .ok_or(INVALID)?;
    let finish = Flush::try_from(&args[5])?;
    let (dictionary, data) = input.split_at(length as usize);
    let mut options = json!([method, args[0], args[1], args[3], args[4], args[6]]);
    if method == "zstdCompress" && options[3].is_null() {
        options[3] = json!(data.len());
    }
    let mut stream = Stream::new(&options, Arc::new(dictionary.to_vec()))?;
    // The synchronous convenience call processes its input with finishFlush.
    // The callback form has a writable phase before the final empty write.
    if let Some(value) = args.get(7) {
        let flush = Flush::try_from(value)?;
        let mut output = stream.write(data, flush)?;
        if flush != Flush::Finish {
            output.extend(stream.write(&[], finish)?);
        }
        return body(output);
    }
    body(stream.write(data, finish)?)
}

enum Codec {
    Web(Box<super::web_codec::Codec>),
    Brotli(Brotli),
    Zstd(Zstd),
}

impl Stream {
    fn new(args: &Value, dictionary: Arc<Vec<u8>>) -> Result<Self, &'static str> {
        let level = args[1].as_i64().ok_or(INVALID)?;
        let max = args[2]
            .as_u64()
            .filter(|n| (1..=MAX_BINARY as u64).contains(n))
            .ok_or(INVALID)?;
        let budget = Budget::new(
            dictionary.len(),
            max as usize,
            args[4].as_bool().unwrap_or(false),
        )?;
        let codec = match args[0].as_str() {
            Some(method) if method.starts_with("web.") && level == -1 && dictionary.is_empty() => {
                let encoder = super::web_codec::Codec::new(
                    &method[4..],
                    budget.output,
                    budget.cancelled.clone(),
                )?;
                Codec::Web(Box::new(encoder))
            }
            Some("brotliCompress") if (-1..=11).contains(&level) => {
                let quality = if level == -1 { 4 } else { level as u32 };
                Codec::Brotli(Brotli::new(Some(quality), dictionary, &args[5])?)
            }
            Some("brotliDecompress") if level == -1 => {
                Codec::Brotli(Brotli::new(None, dictionary, &args[5])?)
            }
            Some("zstdCompress") if (-1..=22).contains(&level) => Codec::Zstd(Zstd::new(
                Some(level as i32),
                dictionary,
                &args[3],
                &args[5],
            )?),
            Some("zstdDecompress") if level == -1 => {
                Codec::Zstd(Zstd::new(None, dictionary, &args[3], &args[5])?)
            }
            _ => return Err(INVALID),
        };
        Ok(Self { codec, budget })
    }

    fn write(&mut self, input: &[u8], flush: Flush) -> Result<Vec<u8>, &'static str> {
        self.budget.check()?;
        if flush == Flush::Metadata && !matches!(self.codec, Codec::Brotli(_)) {
            return Err(INVALID);
        }
        self.budget.charge(input.len())?;
        let mut result = Vec::new();
        match &mut self.codec {
            Codec::Web(codec) => return codec.write(input, flush == Flush::Finish),
            Codec::Brotli(codec) => codec.write(input, flush, &mut self.budget, &mut result)?,
            Codec::Zstd(codec) => codec.write(input, flush, &mut self.budget, &mut result)?,
        }
        Ok(result)
    }
}
