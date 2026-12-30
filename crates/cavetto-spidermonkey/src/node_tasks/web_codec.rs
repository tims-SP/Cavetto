//! Spec: docs/specs/node-compat.md. Unlike node:zlib, Web streams accept
//! exactly one complete member, with no unused input.
use super::{body, TaskResult};
use flate2::{
    write::{DeflateEncoder, GzDecoder, GzEncoder, ZlibEncoder},
    Compression, Decompress, FlushDecompress, Status,
};
use std::{
    io::{self, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

const INVALID: &str = "Z_DATA_ERROR: invalid compressed data";
const TRAILING: &str = "Z_DATA_ERROR: trailing bytes after compressed data";
const TOO_LARGE: &str = "ERR_BUFFER_TOO_LARGE: bounded codec output";
const CANCELLED: &str = "ECANCELED: closed codec stream";
const BLOCK: usize = 16 * 1024;

// The output vector belongs to one write. The allowance and cancellation flag
// are shared by all writes of this member, including the final checksum.
struct Limited {
    bytes: Vec<u8>,
    remaining: usize,
    cancelled: Arc<AtomicBool>,
    failure: Option<&'static str>,
}

impl Limited {
    fn check(&self) -> Result<(), &'static str> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(CANCELLED)
        } else {
            self.failure.map_or(Ok(()), Err)
        }
    }
    fn append(&mut self, input: &[u8]) -> Result<(), &'static str> {
        self.check()?;
        self.remaining = self.remaining.checked_sub(input.len()).ok_or(TOO_LARGE)?;
        self.bytes.extend_from_slice(input);
        Ok(())
    }
}

impl Write for Limited {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if let Err(error) = self.append(input) {
            self.failure = Some(error);
            return Err(io::Error::other(error));
        }
        Ok(input.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) struct Codec(State);
enum State {
    Pending(Format, Limited),
    Gzip(GzEncoder<Limited>),
    Gunzip(GzDecoder<Limited>),
    Deflate(ZlibEncoder<Limited>),
    Raw(DeflateEncoder<Limited>),
    Inflate {
        decoder: Decompress,
        complete: bool,
        output: Limited,
    },
    Closed,
}

enum Format {
    Gzip,
    Gunzip,
    Deflate,
    Raw,
    Inflate,
    InflateRaw,
}

impl Codec {
    pub(super) fn new(
        method: &str,
        limit: usize,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Self, &'static str> {
        let format = match method {
            "gzip" => Format::Gzip,
            "gunzip" => Format::Gunzip,
            "deflate" => Format::Deflate,
            "deflateRaw" => Format::Raw,
            "inflate" => Format::Inflate,
            "inflateRaw" => Format::InflateRaw,
            _ => return Err("ENOTSUP: stream format"),
        };
        let output = Limited {
            bytes: Vec::new(),
            remaining: limit,
            cancelled,
            failure: None,
        };
        Ok(Self(State::Pending(format, output)))
    }

    pub(super) fn write(&mut self, input: &[u8], finish: bool) -> Result<Vec<u8>, &'static str> {
        // Allocate native compression state on the write worker.
        if matches!(self.0, State::Pending(..)) {
            let State::Pending(format, output) = std::mem::replace(&mut self.0, State::Closed)
            else {
                return Err(CANCELLED);
            };
            let level = Compression::default();
            self.0 = match format {
                Format::Gzip => State::Gzip(GzEncoder::new(output, level)),
                Format::Gunzip => State::Gunzip(GzDecoder::new(output)),
                Format::Deflate => State::Deflate(ZlibEncoder::new(output, level)),
                Format::Raw => State::Raw(DeflateEncoder::new(output, level)),
                Format::Inflate | Format::InflateRaw => State::Inflate {
                    decoder: Decompress::new(matches!(format, Format::Inflate)),
                    complete: false,
                    output,
                },
            };
        }
        let output = match &mut self.0 {
            State::Gzip(w) => {
                write_filter(w, input, finish, GzEncoder::get_mut, GzEncoder::try_finish)?
            }
            State::Gunzip(w) => {
                write_filter(w, input, finish, GzDecoder::get_mut, GzDecoder::try_finish)?
            }
            State::Deflate(w) => write_filter(
                w,
                input,
                finish,
                ZlibEncoder::get_mut,
                ZlibEncoder::try_finish,
            )?,
            State::Raw(w) => write_filter(
                w,
                input,
                finish,
                DeflateEncoder::get_mut,
                DeflateEncoder::try_finish,
            )?,
            State::Inflate {
                decoder,
                complete,
                output,
            } => {
                inflate(decoder, complete, output, input)?;
                if finish && !*complete {
                    return Err(INVALID);
                }
                output
            }
            State::Pending(..) | State::Closed => return Err(CANCELLED),
        };
        output.check()?;
        Ok(std::mem::take(&mut output.bytes))
    }
}

fn write_filter<'a, W: Write>(
    writer: &'a mut W,
    input: &[u8],
    finish: bool,
    sink: fn(&mut W) -> &mut Limited,
    end: fn(&mut W) -> io::Result<()>,
) -> Result<&'a mut Limited, &'static str> {
    for mut part in input.chunks(BLOCK) {
        while !part.is_empty() {
            sink(writer).check()?;
            let used = writer
                .write(part)
                .map_err(|_| sink(writer).failure.unwrap_or(INVALID))?;
            // GzDecoder consumes only the first member, including its CRC and
            // size footer. It returns zero for a subsequent member or junk.
            if used == 0 {
                return Err(TRAILING);
            }
            part = &part[used..];
        }
    }
    if finish {
        end(writer).map_err(|_| sink(writer).failure.unwrap_or(INVALID))?;
    } else {
        // flate2's writer drains its output at the beginning of a write. An
        // empty write forwards produced bytes without adding a sync marker.
        let _ = writer
            .write(&[])
            .map_err(|_| sink(writer).failure.unwrap_or(INVALID))?;
    }
    Ok(sink(writer))
}

fn inflate(
    decoder: &mut Decompress,
    complete: &mut bool,
    output: &mut Limited,
    input: &[u8],
) -> Result<(), &'static str> {
    let mut block = [0; BLOCK];
    for mut part in input.chunks(BLOCK) {
        loop {
            if *complete {
                return Err(TRAILING);
            }
            let before = (decoder.total_in(), decoder.total_out());
            let status = decoder
                .decompress(part, &mut block, FlushDecompress::None)
                .map_err(|_| INVALID)?;
            let used = (decoder.total_in() - before.0) as usize;
            let written = (decoder.total_out() - before.1) as usize;
            output.append(&block[..written])?;
            part = &part[used..];
            if status == Status::StreamEnd {
                if !part.is_empty() {
                    return Err(TRAILING);
                }
                *complete = true;
                break;
            }
            if part.is_empty() && written < BLOCK {
                break;
            }
            if used == 0 && written == 0 {
                return Err(INVALID);
            }
        }
    }
    Ok(())
}

pub(super) fn decode(method: &str, data: &[u8], max: usize) -> TaskResult {
    if method == "brotliDecompress" {
        let args = serde_json::json!([-1, max, 0, null, true]);
        return super::codec_stream::one_shot(method, &args, data).map_err(|error| {
            if error.starts_with("ERR_BUFFER_TOO_LARGE:") {
                error
            } else {
                INVALID.into()
            }
        });
    }
    let mut codec = Codec::new(method, max, Arc::default())?;
    body(codec.write(data, true)?)
}
#[cfg(test)]
mod tests {
    use super::decode;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    #[test]
    fn bounded_web_deflate_requires_one_complete_member() -> Result<(), String> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        let text = vec![42; 100_000];
        encoder.write_all(&text).map_err(|e| e.to_string())?;
        let mut data = encoder.finish().map_err(|e| e.to_string())?;
        assert_eq!(decode("inflate", &data, text.len())?.bytes, Some(text));
        assert!(decode("inflate", &data, 1024).is_err());
        assert!(decode("inflate", &data[..data.len() - 1], 100_000).is_err());
        data.push(0);
        assert!(decode("inflate", &data, 100_000).is_err());
        Ok(())
    }
}
