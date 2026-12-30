//! Stateful codecs belong to one Node task authority. Only the current write
//! owns the codec itself. Closing a busy slot cancels its remaining work without
//! waiting on CPU-bound compression from the JS thread.
mod brotli_stream;
use self::brotli_stream::Brotli;
use super::{body, empty, TaskResult, MAX_BINARY, MAX_TASKS};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use zstd::stream::raw::{self, Operation};

const BLOCK: usize = 16 * 1024;
const CANCELLED: &str = "ECANCELED: closed codec stream";
const INVALID: &str = "EINVAL: invalid codec stream";
const DECODE: &str = "Z_DATA_ERROR: invalid or incomplete compressed data";
const ENCODE: &str = "ERR_COMPRESSION_FAILED: compression stream";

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
            let stream = Stream::new(args, input)?;
            let slot = Slot {
                cancelled: stream.budget.cancelled.clone(),
                stream: Some(stream),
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
        let flush = match args[1].as_u64() {
            Some(0) => Flush::Process,
            Some(1) => Flush::Flush,
            Some(2) => Flush::Finish,
            _ => return Err(INVALID.into()),
        };
        let mut stream = table
            .slots
            .get_mut(&id)
            .ok_or(CANCELLED)?
            .stream
            .take()
            .ok_or("EBUSY: pending codec write")?;
        drop(table);
        let result = stream.write(&input, flush);
        let mut table = self.0.lock().map_err(|_| CANCELLED)?;
        let slot = table.slots.get_mut(&id).ok_or(CANCELLED)?;
        if result.is_ok() && flush != Flush::Finish {
            slot.stream = Some(stream);
        } else {
            table.slots.remove(&id);
        }
        body(result?)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Flush {
    Process,
    Flush,
    Finish,
}

struct Stream {
    codec: Codec,
    budget: Budget,
}

struct Budget {
    input: usize,
    output: usize,
    cancelled: Arc<AtomicBool>,
}

impl Budget {
    fn check(&self) -> Result<(), &'static str> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(CANCELLED)
        } else {
            Ok(())
        }
    }

    fn append(&mut self, result: &mut Vec<u8>, bytes: &[u8]) -> Result<(), &'static str> {
        self.check()?;
        self.output = self
            .output
            .checked_sub(bytes.len())
            .ok_or("ERR_BUFFER_TOO_LARGE: bounded codec output")?;
        result.extend_from_slice(bytes);
        Ok(())
    }
}

enum Codec {
    Brotli(Brotli),
    ZstdEncoder(raw::Encoder<'static>),
    ZstdDecoder {
        decoder: raw::Decoder<'static>,
        complete: bool,
    },
}

impl Stream {
    fn new(args: &Value, dictionary: Vec<u8>) -> Result<Self, &'static str> {
        let level = args[1].as_i64().ok_or(INVALID)?;
        let max = args[2]
            .as_u64()
            .filter(|n| (1..=MAX_BINARY as u64).contains(n))
            .ok_or(INVALID)?;
        let budget = Budget {
            input: MAX_BINARY
                .checked_sub(dictionary.len())
                .ok_or("EFBIG: codec input budget")?,
            output: max as usize,
            cancelled: Arc::default(),
        };
        let codec = match args[0].as_str() {
            Some("brotliCompress") if (-1..=11).contains(&level) => {
                let quality = if level == -1 { 4 } else { level as u32 };
                Codec::Brotli(Brotli::new(Some(quality), dictionary))
            }
            Some("brotliDecompress") if level == -1 => Codec::Brotli(Brotli::new(None, dictionary)),
            Some("zstdCompress") if dictionary.is_empty() && (-1..=22).contains(&level) => {
                let mut encoder = raw::Encoder::new(if level == -1 { 3 } else { level as i32 })
                    .map_err(|_| ENCODE)?;
                encoder
                    .set_parameter(raw::CParameter::WindowLog(23))
                    .map_err(|_| ENCODE)?;
                Codec::ZstdEncoder(encoder)
            }
            Some("zstdDecompress") if dictionary.is_empty() && level == -1 => {
                let mut decoder = raw::Decoder::new().map_err(|_| DECODE)?;
                decoder
                    .set_parameter(raw::DParameter::WindowLogMax(23))
                    .map_err(|_| DECODE)?;
                Codec::ZstdDecoder {
                    decoder,
                    complete: false,
                }
            }
            _ => return Err(INVALID),
        };
        Ok(Self { codec, budget })
    }

    fn write(&mut self, input: &[u8], flush: Flush) -> Result<Vec<u8>, &'static str> {
        self.budget.check()?;
        self.budget.input = self
            .budget
            .input
            .checked_sub(input.len())
            .ok_or("EFBIG: codec input budget")?;
        let mut result = Vec::new();
        match &mut self.codec {
            Codec::Brotli(codec) => codec.write(input, flush, &mut self.budget, &mut result)?,
            Codec::ZstdEncoder(encoder) => {
                zstd_encode(encoder, input, flush, &mut self.budget, &mut result)?
            }
            Codec::ZstdDecoder { decoder, complete } => zstd_decode(
                decoder,
                complete,
                input,
                flush,
                &mut self.budget,
                &mut result,
            )?,
        }
        Ok(result)
    }
}

fn zstd_encode(
    encoder: &mut raw::Encoder<'_>,
    input: &[u8],
    flush: Flush,
    budget: &mut Budget,
    result: &mut Vec<u8>,
) -> Result<(), &'static str> {
    let mut block = [0; BLOCK];
    for mut part in input.chunks(BLOCK) {
        while !part.is_empty() {
            let status = encoder
                .run_on_buffers(part, &mut block)
                .map_err(|_| ENCODE)?;
            if status.bytes_read == 0 && status.bytes_written == 0 {
                return Err(ENCODE);
            }
            budget.append(result, &block[..status.bytes_written])?;
            part = &part[status.bytes_read..];
        }
    }
    loop {
        let mut output = raw::OutBuffer::around(&mut block[..]);
        let left = match flush {
            Flush::Process => return Ok(()),
            Flush::Flush => encoder.flush(&mut output),
            Flush::Finish => encoder.finish(&mut output, false),
        }
        .map_err(|_| ENCODE)?;
        let written = output.pos();
        budget.append(result, &block[..written])?;
        if left == 0 {
            return Ok(());
        }
        if written == 0 {
            return Err(ENCODE);
        }
    }
}

fn zstd_decode(
    decoder: &mut raw::Decoder<'_>,
    complete: &mut bool,
    input: &[u8],
    flush: Flush,
    budget: &mut Budget,
    result: &mut Vec<u8>,
) -> Result<(), &'static str> {
    let mut block = [0; BLOCK];
    for mut part in input.chunks(BLOCK) {
        loop {
            if *complete {
                decoder.reinit().map_err(|_| DECODE)?;
            }
            let status = decoder
                .run_on_buffers(part, &mut block)
                .map_err(|_| DECODE)?;
            budget.append(result, &block[..status.bytes_written])?;
            *complete = status.remaining == 0;
            part = &part[status.bytes_read..];
            // A full output block can leave buffered bytes even after the last
            // input byte was consumed. Drain them before reporting a flush.
            if part.is_empty() && (*complete || status.bytes_written < BLOCK) {
                break;
            }
            if status.bytes_read == 0 && status.bytes_written == 0 {
                return Err(DECODE);
            }
        }
    }
    if flush == Flush::Finish && !*complete {
        return Err(DECODE);
    }
    Ok(())
}
