//! Shared bounded codec state. The caller owns stream lifetimes and scheduling.
mod brotli_stream;
#[cfg(target_os = "wasi")]
mod web;
mod zstd_stream;
#[cfg(target_os = "wasi")]
pub(crate) use web::WebCodecs;

use crate::node_binary::MAX_BINARY;
use brotli_stream::Brotli;
use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use zstd_stream::Zstd;

pub(crate) const BLOCK: usize = 16 * 1024;
pub(crate) const CANCELLED: &str = "ECANCELED: closed codec stream";
pub(crate) const INVALID: &str = "EINVAL: invalid codec stream";
pub(crate) const DECODE: &str = "Z_DATA_ERROR: invalid or incomplete compressed data";
pub(crate) const TRUNCATED: &str = "Z_BUF_ERROR: unexpected end of file";
pub(crate) const TRAILING: &str = "ERR_TRAILING_JUNK_AFTER_STREAM_END: trailing compressed data";
pub(crate) const ENCODE: &str = "ERR_COMPRESSION_FAILED: compression stream";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Flush {
    Process,
    Flush,
    Finish,
    Metadata,
}

impl TryFrom<&Value> for Flush {
    type Error = &'static str;

    fn try_from(value: &Value) -> Result<Self, Self::Error> {
        match value.as_u64() {
            Some(0) => Ok(Self::Process),
            Some(1) => Ok(Self::Flush),
            Some(2) => Ok(Self::Finish),
            Some(3) => Ok(Self::Metadata),
            _ => Err(INVALID),
        }
    }
}

pub(crate) struct Budget {
    // Charge all submitted input to the limit. The engine's input position
    // is separate because accepted trailing junk is not consumed.
    input: usize,
    pub(crate) consumed: usize,
    pub(crate) output: usize,
    reject_trailing: bool,
    pub(crate) cancelled: Arc<AtomicBool>,
}

impl Budget {
    pub(crate) fn new(
        dictionary_len: usize,
        output: usize,
        reject_trailing: bool,
    ) -> Result<Self, &'static str> {
        let mut budget = Self {
            consumed: 0,
            input: MAX_BINARY,
            output,
            reject_trailing,
            cancelled: Arc::default(),
        };
        budget.charge(dictionary_len)?;
        Ok(budget)
    }

    pub(crate) fn charge(&mut self, count: usize) -> Result<(), &'static str> {
        self.input = self
            .input
            .checked_sub(count)
            .ok_or("EFBIG: codec input budget")?;
        Ok(())
    }

    pub(crate) fn trailing(&self) -> Result<(), &'static str> {
        if self.reject_trailing {
            Err(TRAILING)
        } else {
            Ok(())
        }
    }

    pub(crate) fn check(&self) -> Result<(), &'static str> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(CANCELLED)
        } else {
            Ok(())
        }
    }

    pub(crate) fn append(
        &mut self,
        result: &mut Vec<u8>,
        bytes: &[u8],
    ) -> Result<(), &'static str> {
        self.check()?;
        self.output = self
            .output
            .checked_sub(bytes.len())
            .ok_or("ERR_BUFFER_TOO_LARGE: bounded codec output")?;
        result.extend_from_slice(bytes);
        Ok(())
    }
}

/// Both hosts expose these exact frame formats. The Worker may impose
/// tighter tuning limits before opening a slot, including on reset.
pub(crate) enum FrameCodec {
    Brotli(Brotli),
    Zstd(Zstd),
}

impl FrameCodec {
    pub(crate) fn new(
        method: &str,
        level: i64,
        dictionary: Arc<Vec<u8>>,
        pledge: &Value,
        settings: &Value,
    ) -> Result<Self, &'static str> {
        let codec = match method {
            "brotliCompress" if (-1..=11).contains(&level) => {
                let quality = if level == -1 { 4 } else { level as u32 };
                Self::Brotli(Brotli::new(Some(quality), dictionary, settings)?)
            }
            "brotliDecompress" if level == -1 => {
                Self::Brotli(Brotli::new(None, dictionary, settings)?)
            }
            "zstdCompress" if (-1..=22).contains(&level) => {
                Self::Zstd(Zstd::new(Some(level as i32), dictionary, pledge, settings)?)
            }
            "zstdDecompress" if level == -1 => {
                Self::Zstd(Zstd::new(None, dictionary, pledge, settings)?)
            }
            _ => return Err(INVALID),
        };
        Ok(codec)
    }

    pub(crate) fn write(
        &mut self,
        input: &[u8],
        flush: Flush,
        budget: &mut Budget,
        result: &mut Vec<u8>,
    ) -> Result<(), &'static str> {
        match self {
            Self::Brotli(codec) => codec.write(input, flush, budget, result),
            Self::Zstd(codec) => codec.write(input, flush, budget, result),
        }
    }
}
