//! Synchronous, per-Worker ownership. No native task handles, dictionaries,
//! reset operations or caller-selected encoder settings cross this boundary.
use super::{Brotli, Budget, Flush, CANCELLED, INVALID};
use crate::node_binary::{body, empty, TaskResult, MAX_BINARY};
use serde_json::Value;
use std::sync::Arc;

const FULL: &str = "ENOBUFS: codec stream limit";

#[derive(Default)]
pub(crate) struct WebBrotli {
    next: u32,
    slots: [Option<Slot>; 2],
}

struct Slot {
    id: u32,
    codec: Brotli,
    budget: Budget,
}

fn stream_id(args: &[Value]) -> Result<u32, &'static str> {
    args.get(1)
        .and_then(Value::as_u64)
        .and_then(|id| u32::try_from(id).ok())
        .filter(|&id| id != 0)
        .ok_or(INVALID)
}

impl WebBrotli {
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
            Some("open") if args.len() == 2 && input.is_empty() => {
                let decode = args[1].as_bool().ok_or(INVALID)?;
                let slot = self.slots.iter_mut().find(|s| s.is_none()).ok_or(FULL)?;
                // Never recycle an ID. A late close cannot cancel another stream.
                let id = self.next.checked_add(1).ok_or(FULL)?;
                *slot = Some(Slot {
                    id,
                    codec: Brotli::new((!decode).then_some(4), Arc::default(), &Value::Null)?,
                    budget: Budget::new(0, MAX_BINARY, true)?,
                });
                self.next = id;
                empty(Value::from(id))
            }
            Some("close") if args.len() == 2 && input.is_empty() => {
                self.close(stream_id(args)?);
                empty(Value::Null)
            }
            Some("write") => {
                let slot = self.slot(stream_id(args)?).ok_or(CANCELLED)?;
                // Take ownership before validation. An invalid write, codec
                // error or FINISH drops the state and any partial output.
                let mut stream = slot.take().ok_or(CANCELLED)?;
                let [_, _, finish] = args.as_slice() else {
                    return Err(INVALID.into());
                };
                let finish = finish.as_bool().ok_or(INVALID)?;
                let flush = if finish {
                    Flush::Finish
                } else {
                    Flush::Process
                };
                stream.budget.charge(input.len())?;
                let mut output = Vec::new();
                stream
                    .codec
                    .write(input, flush, &mut stream.budget, &mut output)?;
                let response = body(output)?;
                if !finish {
                    *slot = Some(stream);
                }
                Ok(response)
            }
            _ => Err(INVALID.into()),
        }
    }
}
