//! One Zstd frame engine for native jobs and the WASI Worker.
//! Stream owners retain their own lifetime, scheduling and aggregate limits.
use super::{Budget, Flush, BLOCK, DECODE, ENCODE, INVALID, TRUNCATED};
use serde_json::Value;
use std::sync::Arc;
use zstd::stream::raw::{self, Operation};

const PLEDGE: &str = "ERR_ZSTD_SRC_SIZE: source size does not match pledgedSrcSize";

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

pub(crate) struct Zstd(State);

enum State {
    Pending {
        level: Option<i32>,
        dictionary: Arc<Vec<u8>>,
        pledged: Option<u64>,
        settings: ZstdSettings,
    },
    Encoder {
        encoder: raw::Encoder<'static>,
        remaining: Option<u64>,
    },
    Decoder {
        decoder: raw::Decoder<'static>,
        frames: Frames,
    },
}

impl Zstd {
    pub(crate) fn new(
        level: Option<i32>,
        dictionary: Arc<Vec<u8>>,
        pledge: &Value,
        settings: &Value,
    ) -> Result<Self, &'static str> {
        let pledged = if level.is_none() || pledge.is_null() {
            None
        } else {
            Some(pledge.as_u64().filter(|n| *n < (1 << 53)).ok_or(INVALID)?)
        };
        Ok(Self(State::Pending {
            level: level.map(|n| if n == -1 { 3 } else { n }),
            dictionary,
            pledged,
            settings: ZstdSettings::parse(settings, level.is_some())?,
        }))
    }

    pub(crate) fn write(
        &mut self,
        input: &[u8],
        flush: Flush,
        budget: &mut Budget,
        result: &mut Vec<u8>,
    ) -> Result<(), &'static str> {
        if flush == Flush::Metadata {
            return Err(INVALID);
        }
        if let State::Pending {
            level,
            dictionary,
            pledged,
            settings,
        } = &self.0
        {
            // Load the dictionary lazily, outside the native registry lock.
            self.0 = if let Some(level) = *level {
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
                State::Encoder {
                    encoder,
                    remaining: *pledged,
                }
            } else {
                let mut decoder = raw::Decoder::with_dictionary(dictionary).map_err(|_| DECODE)?;
                decoder
                    .set_parameter(raw::DParameter::WindowLogMax(settings.window))
                    .map_err(|_| DECODE)?;
                State::Decoder {
                    decoder,
                    frames: Frames::default(),
                }
            };
            budget.check()?;
        }
        match &mut self.0 {
            State::Pending { .. } => return Err(INVALID),
            State::Encoder { encoder, remaining } => {
                if let Some(left) = remaining {
                    *left = left.checked_sub(input.len() as u64).ok_or(PLEDGE)?;
                    if flush == Flush::Finish && *left != 0 {
                        return Err(PLEDGE);
                    }
                }
                zstd_encode(encoder, input, flush, budget, result)?
            }
            State::Decoder { decoder, frames } => {
                zstd_decode(decoder, frames, input, flush, budget, result)?
            }
        }
        Ok(())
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
