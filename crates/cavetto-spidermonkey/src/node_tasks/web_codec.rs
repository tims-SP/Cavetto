//! Spec: docs/specs/node-compat.md. Web Streams reject unused input after
//! the compressed payload. Node zlib's one-shot methods have their own policy.
use super::{TaskResult, body};
use std::io::{Read, Write};

const INVALID: &str = "Z_DATA_ERROR: invalid compressed data";
const TRAILING: &str = "Z_DATA_ERROR: trailing bytes after compressed data";
const TOO_LARGE: &str = "ERR_BUFFER_TOO_LARGE: bounded codec output";

struct Limited {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for Limited {
    fn write(&mut self, input: &[u8]) -> std::io::Result<usize> {
        if input.len() > self.limit - self.bytes.len() {
            return Err(std::io::Error::other(TOO_LARGE));
        }
        self.bytes.extend_from_slice(input);
        Ok(input.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn decode(method: &str, mut data: &[u8], max: usize) -> TaskResult {
    let mut output = Limited {
        bytes: Vec::new(),
        limit: max,
    };
    if method == "brotliDecompress" {
        let mut decoder = brotli::DecompressorWriter::new(&mut output, 8192);
        let used = decoder.write(data).map_err(|_| INVALID)?;
        decoder.close().map_err(|_| INVALID)?;
        if used != data.len() {
            return Err(TRAILING.into());
        }
    } else if matches!(method, "inflate" | "inflateRaw") {
        // The Read adapter can return EOF for truncated data. Check the actual
        // stream end and consumed byte count on the low-level decoder instead.
        use flate2::{Decompress, FlushDecompress, Status};
        let mut decoder = Decompress::new(method == "inflate");
        let mut chunk = [0; 16384];
        loop {
            let input_before = decoder.total_in();
            let before = decoder.total_out();
            let status = decoder
                .decompress(data, &mut chunk, FlushDecompress::None)
                .map_err(|_| INVALID)?;
            let written = (decoder.total_out() - before) as usize;
            output.write_all(&chunk[..written]).map_err(|_| TOO_LARGE)?;
            let consumed = (decoder.total_in() - input_before) as usize;
            if status == Status::StreamEnd {
                if consumed != data.len() {
                    return Err(TRAILING.into());
                }
                break;
            }
            if written == 0 && consumed == 0 {
                return Err(INVALID.into());
            }
            data = &data[consumed..];
        }
    } else if method == "gunzip" {
        let source = flate2::bufread::GzDecoder::new(&mut data);
        source
            .take((max + 1) as u64)
            .read_to_end(&mut output.bytes)
            .map_err(|_| INVALID)?;
        if output.bytes.len() > max {
            return Err(TOO_LARGE.into());
        }
        if !data.is_empty() {
            return Err(TRAILING.into());
        }
    } else {
        return Err("ENOTSUP: stream format".into());
    }
    body(output.bytes)
}

#[cfg(test)]
mod tests {
    use super::decode;
    use flate2::{Compression, write::ZlibEncoder};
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
