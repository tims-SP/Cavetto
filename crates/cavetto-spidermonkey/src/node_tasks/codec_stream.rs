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
const TRUNCATED: &str = "Z_BUF_ERROR: unexpected end of file";
const TRAILING: &str = "ERR_TRAILING_JUNK_AFTER_STREAM_END: trailing compressed data";
const PLEDGE: &str = "ERR_ZSTD_SRC_SIZE: source size does not match pledgedSrcSize";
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
        let flush = Flush::parse(&args[1])?;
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

#[derive(Clone, Copy, PartialEq)]
enum Flush {
    Process,
    Flush,
    Finish,
    Metadata,
}

impl Flush {
    fn parse(value: &Value) -> Result<Self, &'static str> {
        match value.as_u64() {
            Some(0) => Ok(Self::Process),
            Some(1) => Ok(Self::Flush),
            Some(2) => Ok(Self::Finish),
            Some(3) => Ok(Self::Metadata),
            _ => Err(INVALID),
        }
    }
}

struct Stream {
    codec: Codec,
    budget: Budget,
}

struct Budget {
    // Charge all submitted input to the limit. The engine's input position
    // is separate because accepted trailing junk is not consumed.
    input: usize,
    consumed: usize,
    output: usize,
    reject_trailing: bool,
    cancelled: Arc<AtomicBool>,
}

impl Budget {
    fn trailing(&self) -> Result<(), &'static str> {
        if self.reject_trailing {
            Err(TRAILING)
        } else {
            Ok(())
        }
    }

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

/// Single-shot jobs use the same bounded framing and dictionary handling
/// without registering a long-lived slot.
pub(super) fn one_shot(method: &str, args: &Value, input: &[u8]) -> TaskResult {
    let length = args[2]
        .as_u64()
        .filter(|n| *n <= input.len() as u64)
        .ok_or(INVALID)?;
    let finish = Flush::parse(&args[5])?;
    let (dictionary, data) = input.split_at(length as usize);
    let mut options = json!([method, args[0], args[1], args[3], args[4], args[6]]);
    if method == "zstdCompress" && options[3].is_null() {
        options[3] = json!(data.len());
    }
    let mut stream = Stream::new(&options, Arc::new(dictionary.to_vec()))?;
    // The synchronous convenience call processes its input with finishFlush.
    // The callback form has a writable phase before the final empty write.
    if let Some(value) = args.get(7) {
        let flush = Flush::parse(value)?;
        let mut output = stream.write(data, flush)?;
        if flush != Flush::Finish {
            output.extend(stream.write(&[], finish)?);
        }
        return body(output);
    }
    body(stream.write(data, finish)?)
}

struct ZstdSettings {
    window: u32,
    params: Vec<raw::CParameter>,
}

impl ZstdSettings {
    fn parse(value: &Value, encode: bool) -> Result<Self, &'static str> {
        use raw::CParameter as Param;
        use zstd::zstd_safe::Strategy::*;
        let mut settings = Self {
            window: 23,
            params: Vec::new(),
        };
        if value.is_null() {
            return Ok(settings);
        }
        for (key, number) in value.as_object().ok_or(INVALID)? {
            let n = number
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or(INVALID)?;
            let param = match (encode, key.as_str(), n) {
                (true, "101", 0) | (false, "100", 0) => continue,
                (true, "101", 10..=23) | (false, "100", 10..=23) => {
                    settings.window = n;
                    continue;
                }
                (true, "105" | "107", 0) => continue,
                (true, "105", 3..=7) => Param::MinMatch(n),
                (true, "106", 0..=131072) => Param::TargetLength(n),
                (true, "107", 1..=9) => {
                    let strategies = [
                        ZSTD_fast,
                        ZSTD_dfast,
                        ZSTD_greedy,
                        ZSTD_lazy,
                        ZSTD_lazy2,
                        ZSTD_btlazy2,
                        ZSTD_btopt,
                        ZSTD_btultra,
                        ZSTD_btultra2,
                    ];
                    Param::Strategy(strategies[n as usize - 1])
                }
                (true, "200", 0..=1) => Param::ContentSizeFlag(n != 0),
                (true, "201", 0..=1) => Param::ChecksumFlag(n != 0),
                (true, "202", 0..=1) => Param::DictIdFlag(n != 0),
                _ => return Err(INVALID),
            };
            settings.params.push(param);
        }
        Ok(settings)
    }
}

enum Codec {
    Web(Box<super::web_codec::Codec>),
    Brotli(Brotli),
    ZstdPending {
        level: Option<i32>,
        dictionary: Arc<Vec<u8>>,
        pledged: Option<u64>,
        settings: ZstdSettings,
    },
    ZstdEncoder {
        encoder: raw::Encoder<'static>,
        remaining: Option<u64>,
    },
    ZstdDecoder {
        decoder: raw::Decoder<'static>,
        frames: Frames,
    },
}

impl Stream {
    fn new(args: &Value, dictionary: Arc<Vec<u8>>) -> Result<Self, &'static str> {
        let level = args[1].as_i64().ok_or(INVALID)?;
        let max = args[2]
            .as_u64()
            .filter(|n| (1..=MAX_BINARY as u64).contains(n))
            .ok_or(INVALID)?;
        let budget = Budget {
            consumed: 0,
            input: MAX_BINARY
                .checked_sub(dictionary.len())
                .ok_or("EFBIG: codec input budget")?,
            output: max as usize,
            reject_trailing: args[4].as_bool().unwrap_or(false),
            cancelled: Arc::default(),
        };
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
            Some("zstdCompress") if (-1..=22).contains(&level) => {
                let pledged = if args[3].is_null() {
                    None
                } else {
                    Some(args[3].as_u64().filter(|n| *n < (1 << 53)).ok_or(INVALID)?)
                };
                Codec::ZstdPending {
                    level: Some(if level == -1 { 3 } else { level as i32 }),
                    dictionary,
                    pledged,
                    settings: ZstdSettings::parse(&args[5], true)?,
                }
            }
            Some("zstdDecompress") if level == -1 => Codec::ZstdPending {
                level: None,
                dictionary,
                pledged: None,
                settings: ZstdSettings::parse(&args[5], false)?,
            },
            _ => return Err(INVALID),
        };
        Ok(Self { codec, budget })
    }

    fn write(&mut self, input: &[u8], flush: Flush) -> Result<Vec<u8>, &'static str> {
        self.budget.check()?;
        if flush == Flush::Metadata && !matches!(self.codec, Codec::Brotli(_)) {
            return Err(INVALID);
        }
        self.budget.input = self
            .budget
            .input
            .checked_sub(input.len())
            .ok_or("EFBIG: codec input budget")?;
        if let Codec::ZstdPending {
            level,
            dictionary,
            pledged,
            settings,
        } = &self.codec
        {
            // Loading and validating large dictionaries must happen in the
            // write worker, outside the registry lock.
            self.codec = if let Some(level) = *level {
                let mut encoder =
                    raw::Encoder::with_dictionary(level, dictionary).map_err(|_| ENCODE)?;
                encoder
                    .set_parameter(raw::CParameter::WindowLog(settings.window))
                    .map_err(|_| ENCODE)?;
                for &param in &settings.params {
                    encoder
                        .set_parameter(param)
                        .map_err(|_| "ERR_ZLIB_INITIALIZATION_FAILED: zstd parameter")?;
                }
                encoder.set_pledged_src_size(*pledged).map_err(|_| ENCODE)?;
                Codec::ZstdEncoder {
                    encoder,
                    remaining: *pledged,
                }
            } else {
                let mut decoder = raw::Decoder::with_dictionary(dictionary).map_err(|_| DECODE)?;
                decoder
                    .set_parameter(raw::DParameter::WindowLogMax(settings.window))
                    .map_err(|_| DECODE)?;
                Codec::ZstdDecoder {
                    decoder,
                    frames: Frames::default(),
                }
            };
            self.budget.check()?;
        }
        let mut result = Vec::new();
        match &mut self.codec {
            Codec::Web(codec) => return codec.write(input, flush == Flush::Finish),
            Codec::Brotli(codec) => codec.write(input, flush, &mut self.budget, &mut result)?,
            Codec::ZstdPending { .. } => return Err(INVALID),
            Codec::ZstdEncoder { encoder, remaining } => {
                if let Some(left) = remaining {
                    *left = left.checked_sub(input.len() as u64).ok_or(PLEDGE)?;
                    if flush == Flush::Finish && *left != 0 {
                        return Err(PLEDGE);
                    }
                }
                zstd_encode(encoder, input, flush, &mut self.budget, &mut result)?
            }
            Codec::ZstdDecoder { decoder, frames } => {
                zstd_decode(decoder, frames, input, flush, &mut self.budget, &mut result)?
            }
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
            budget.consumed += status.bytes_read;
            budget.append(result, &block[..status.bytes_written])?;
            part = &part[status.bytes_read..];
        }
    }
    loop {
        let mut output = raw::OutBuffer::around(&mut block[..]);
        let left = match flush {
            Flush::Process => return Ok(()),
            Flush::Metadata => return Err(INVALID),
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

// Only the bytes following a complete frame may be ignored. A recognized
// ordinary or skippable frame must decode fully, even across write boundaries.
#[derive(Default)]
struct Frames {
    complete: bool,
    ignored: bool,
    prefix: [u8; 4],
    used: usize,
}

impl Frames {
    fn accept(&mut self, part: &mut &[u8], budget: &Budget) -> Result<bool, &'static str> {
        while self.used < 4 && !part.is_empty() {
            let byte = part[0];
            let valid = match self.used {
                0 => matches!(byte, 0x28 | 0x50..=0x5f),
                n if self.prefix[0] == 0x28 => byte == [0x28, 0xb5, 0x2f, 0xfd][n],
                n => byte == [0x50, 0x2a, 0x4d, 0x18][n],
            };
            if !valid {
                budget.trailing()?;
                self.ignored = true;
                return Ok(false);
            }
            self.prefix[self.used] = byte;
            *part = &part[1..];
            self.used += 1;
        }
        if self.used < 4 {
            return Ok(false);
        }
        self.used = 0;
        self.complete = false;
        Ok(true)
    }
}

fn zstd_decode(
    decoder: &mut raw::Decoder<'_>,
    frames: &mut Frames,
    input: &[u8],
    flush: Flush,
    budget: &mut Budget,
    result: &mut Vec<u8>,
) -> Result<(), &'static str> {
    let mut block = [0; BLOCK];
    for mut part in input.chunks(BLOCK) {
        if frames.ignored {
            return Ok(());
        }
        loop {
            if frames.complete {
                if !frames.accept(&mut part, budget)? {
                    break;
                }
                decoder.reinit().map_err(|_| DECODE)?;
                let header = decoder
                    .run_on_buffers(&frames.prefix, &mut block)
                    .map_err(|_| DECODE)?;
                if header.bytes_read != 4 || header.bytes_written != 0 {
                    return Err(DECODE);
                }
                // A prefix may span writes. Count it only once the decoder
                // accepts it as a new frame, never while sniffing junk.
                budget.consumed += header.bytes_read;
                if part.is_empty() {
                    break;
                }
            }
            let status = decoder
                .run_on_buffers(part, &mut block)
                .map_err(|_| DECODE)?;
            budget.consumed += status.bytes_read;
            budget.append(result, &block[..status.bytes_written])?;
            frames.complete = status.remaining == 0;
            part = &part[status.bytes_read..];
            // A full output block can leave buffered bytes even after the last
            // input byte was consumed. Drain them before reporting a flush.
            if part.is_empty() && (frames.complete || status.bytes_written < BLOCK) {
                break;
            }
            if status.bytes_read == 0 && status.bytes_written == 0 {
                return Err(DECODE);
            }
        }
    }
    if flush == Flush::Finish {
        if !frames.complete {
            return Err(TRUNCATED);
        }
        if frames.used != 0 {
            budget.trailing()?;
        }
    }
    Ok(())
}
