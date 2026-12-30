//! Synchronous, per-Worker Brotli and Zstd for Web streams and Node transforms.
//! Dictionaries are owned by the stream. No native task handles are exposed.
use super::{Budget, Flush, FrameCodec, CANCELLED, INVALID, TRAILING};
use crate::node_binary::{body, empty, TaskResult, MAX_BINARY};
use serde_json::{json, Value};
use std::sync::Arc;

const FULL: &str = "ENOBUFS: codec stream limit";

#[derive(Default)]
pub(crate) struct WebCodecs {
    next: u32,
    slots: [Option<Slot>; 2],
}

struct Slot {
    id: u32,
    // A finished member retains only its reset configuration and counters.
    codec: Option<FrameCodec>,
    method: String,
    level: i64,
    pledge: Value,
    settings: Value,
    dictionary: Arc<Vec<u8>>,
    budget: Budget,
}

impl Slot {
    fn open(id: u32, args: &[Value], dictionary: &[u8]) -> Result<Self, &'static str> {
        let [_, method, level, max, reject, settings, pledge] = args else {
            return Err(INVALID);
        };
        let method = method.as_str().ok_or(INVALID)?;
        let level = level
            .as_i64()
            .filter(|n| (-1..=4).contains(n))
            .ok_or(INVALID)?;
        // Avoid the high-memory search strategies in the synchronous Worker.
        if method == "zstdCompress" {
            if settings["107"].as_u64().is_some_and(|v| v > 4) {
                return Err(INVALID);
            }
        } else if !pledge.is_null() {
            return Err(INVALID);
        }
        let max = max
            .as_u64()
            .filter(|n| (1..=MAX_BINARY as u64).contains(n))
            .ok_or(INVALID)?;
        let budget = Budget::new(
            dictionary.len(),
            max as usize,
            reject.as_bool().ok_or(INVALID)?,
        )?;
        // Retain only a known method and validated scalar settings for reset.
        let dictionary = Arc::new(dictionary.to_vec());
        let codec = FrameCodec::new(method, level, dictionary.clone(), pledge, settings)?;
        Ok(Self {
            id,
            codec: Some(codec),
            method: method.to_owned(),
            level,
            pledge: pledge.clone(),
            settings: settings.clone(),
            dictionary,
            budget,
        })
    }
}

fn stream_id(args: &[Value]) -> Result<u32, &'static str> {
    args.get(1)
        .and_then(Value::as_u64)
        .and_then(|id| u32::try_from(id).ok())
        .filter(|&id| id != 0)
        .ok_or(INVALID)
}

impl WebCodecs {
    fn slot(&mut self, id: u32) -> Option<&mut Option<Slot>> {
        self.slots
            .iter_mut()
            .find(|entry| entry.as_ref().is_some_and(|stream| stream.id == id))
    }

    pub(crate) fn close(&mut self, id: u32) {
        if let Some(slot) = self.slot(id) {
            *slot = None;
        }
    }

    pub(crate) fn call(&mut self, request: &Value, input: &[u8]) -> TaskResult {
        let args = request.as_array().ok_or(INVALID)?;
        match args.first().and_then(Value::as_str) {
            Some("open") => {
                let slot = self.slots.iter_mut().find(|s| s.is_none()).ok_or(FULL)?;
                // Never recycle an ID. A late close cannot cancel another stream.
                let id = self.next.checked_add(1).ok_or(FULL)?;
                *slot = Some(Slot::open(id, args, input)?);
                self.next = id;
                empty(Value::from(id))
            }
            Some("close") if args.len() == 2 && input.is_empty() => {
                self.close(stream_id(args)?);
                empty(Value::Null)
            }
            Some("consumed") if args.len() == 2 && input.is_empty() => {
                let stream = self
                    .slot(stream_id(args)?)
                    .and_then(|slot| slot.as_ref())
                    .ok_or(CANCELLED)?;
                // The JS bridge reserves bare numeric replies for newly opened IDs.
                empty(json!({"consumed": stream.budget.consumed}))
            }
            Some("write") => {
                let slot = self.slot(stream_id(args)?).ok_or(CANCELLED)?;
                // On any failure drop the slot and all partial output.
                let mut stream = slot.take().ok_or(CANCELLED)?;
                let [_, _, flag, restart, keep] = args.as_slice() else {
                    return Err(INVALID.into());
                };
                let flush = Flush::try_from(flag)?;
                let keep = keep.as_bool().ok_or(INVALID)?;
                if restart.as_bool().ok_or(INVALID)? {
                    // Reset the member, never its lifetime input/output or
                    // consumed byte counts.
                    stream.codec = Some(FrameCodec::new(
                        &stream.method,
                        stream.level,
                        stream.dictionary.clone(),
                        &stream.pledge,
                        &stream.settings,
                    )?);
                }
                let codec = stream.codec.as_mut().ok_or(INVALID)?;
                stream.budget.charge(input.len())?;
                let mut output = Vec::new();
                match codec.write(input, flush, &mut stream.budget, &mut output) {
                    Err(TRAILING) => {
                        return empty(json!({
                            "error": TRAILING,
                            "consumed": stream.budget.consumed,
                        }))
                    }
                    Err(error) => return Err(error.into()),
                    Ok(()) => {}
                }
                let response = body(output)?;
                if flush == Flush::Finish {
                    stream.codec = None;
                }
                if stream.codec.is_some() || keep {
                    *slot = Some(stream);
                }
                Ok(response)
            }
            _ => Err(INVALID.into()),
        }
    }
}
