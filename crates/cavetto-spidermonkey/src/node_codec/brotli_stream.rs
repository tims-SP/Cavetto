//! Keep the encoder/decoder alive across writes. In particular, dropping an
//! unfinished encoder must not implicitly compress the remaining input.
use super::{Budget, Flush, BLOCK, DECODE, ENCODE, INVALID, MAX_BINARY, TRUNCATED};
use brotli::enc::{
    encode::{
        BrotliEncoderDestroyInstance, BrotliEncoderOperation as Op,
        BrotliEncoderParameter as Param, BrotliEncoderStateStruct,
    },
    interface, StandardAlloc,
};
use brotli::{BrotliDecompressStream, BrotliResult, BrotliState};
use std::sync::Arc;

type Decoder = BrotliState<StandardAlloc, StandardAlloc, StandardAlloc>;

struct Encoder(BrotliEncoderStateStruct<StandardAlloc>);

impl Drop for Encoder {
    fn drop(&mut self) {
        BrotliEncoderDestroyInstance(&mut self.0);
    }
}

enum State {
    Pending {
        quality: Option<u32>,
        params: Vec<(Param, u32)>,
        dictionary: Arc<Vec<u8>>,
    },
    Encode(Box<Encoder>),
    Decode {
        decoder: Box<Decoder>,
        complete: bool,
    },
}

pub(crate) struct Brotli {
    state: State,
    total_out: usize,
}

impl Brotli {
    pub(crate) fn new(
        quality: Option<u32>,
        dictionary: Arc<Vec<u8>>,
        settings: &serde_json::Value,
    ) -> Result<Self, &'static str> {
        let mut params = Vec::new();
        if !settings.is_null() {
            for (key, value) in settings.as_object().ok_or(INVALID)? {
                if quality.is_none() {
                    return Err(INVALID);
                }
                let n = value
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or(INVALID)?;
                let param = match (key.as_str(), n) {
                    ("0", 0..=2) => Param::BROTLI_PARAM_MODE,
                    ("2", 10..=20) => Param::BROTLI_PARAM_LGWIN,
                    ("3", 0 | 16..=20) => Param::BROTLI_PARAM_LGBLOCK,
                    ("4", 0..=1) => Param::BROTLI_PARAM_DISABLE_LITERAL_CONTEXT_MODELING,
                    ("5", _) if n <= MAX_BINARY as u32 => Param::BROTLI_PARAM_SIZE_HINT,
                    _ => return Err(INVALID),
                };
                params.push((param, n));
            }
        }
        Ok(Self {
            state: State::Pending {
                quality,
                dictionary,
                params,
            },
            total_out: 0,
        })
    }

    pub(crate) fn write(
        &mut self,
        input: &[u8],
        flush: Flush,
        budget: &mut Budget,
        result: &mut Vec<u8>,
    ) -> Result<(), &'static str> {
        // Setting a dictionary builds a hash table. Defer it to the first
        // write so reserving a slot never initializes a codec.
        if let State::Pending {
            quality,
            dictionary,
            params,
        } = &mut self.state
        {
            self.state = if let Some(quality) = *quality {
                let mut encoder = Box::new(Encoder(BrotliEncoderStateStruct::new(
                    StandardAlloc::default(),
                )));
                if !encoder
                    .0
                    .set_parameter(Param::BROTLI_PARAM_QUALITY, quality)
                    || !encoder.0.set_parameter(Param::BROTLI_PARAM_LGWIN, 20)
                {
                    return Err(ENCODE);
                }
                for &(param, value) in params.iter() {
                    if !encoder.0.set_parameter(param, value) {
                        return Err("ERR_ZLIB_INITIALIZATION_FAILED: Brotli parameter");
                    }
                }
                if !dictionary.is_empty() {
                    encoder
                        .0
                        .set_custom_dictionary(dictionary.len(), dictionary);
                }
                State::Encode(encoder)
            } else {
                let mut decoder = Box::new(Decoder::new_with_custom_dictionary(
                    StandardAlloc::default(),
                    StandardAlloc::default(),
                    StandardAlloc::default(),
                    Arc::unwrap_or_clone(std::mem::take(dictionary)).into(),
                ));
                // Keep RFC 7932's 24-bit window ceiling (16 MiB history)
                // even for tiny inputs claiming a large-window extension.
                decoder.large_window = false;
                State::Decode {
                    decoder,
                    complete: false,
                }
            };
            budget.check()?;
        }
        match &mut self.state {
            State::Encode(encoder) => {
                if flush != Flush::Metadata {
                    for part in input.chunks(BLOCK) {
                        encoder.process(part, Op::BROTLI_OPERATION_PROCESS, budget, result)?;
                    }
                }
                let op = match flush {
                    Flush::Metadata => {
                        return encoder.process(
                            input,
                            Op::BROTLI_OPERATION_EMIT_METADATA,
                            budget,
                            result,
                        )
                    }
                    Flush::Process => return Ok(()),
                    Flush::Flush => Op::BROTLI_OPERATION_FLUSH,
                    Flush::Finish => Op::BROTLI_OPERATION_FINISH,
                };
                encoder.process(&[], op, budget, result)
            }
            State::Decode { decoder, complete } => {
                for part in input.chunks(BLOCK) {
                    if *complete {
                        budget.trailing()?;
                        break;
                    }
                    *complete = decode(decoder, part, &mut self.total_out, budget, result)?;
                }
                if flush == Flush::Finish && !*complete {
                    return Err(TRUNCATED);
                }
                Ok(())
            }
            State::Pending { .. } => Err(ENCODE),
        }
    }
}

impl Encoder {
    fn process(
        &mut self,
        input: &[u8],
        op: Op,
        budget: &mut Budget,
        result: &mut Vec<u8>,
    ) -> Result<(), &'static str> {
        let mut block = [0; BLOCK];
        let mut offset = 0;
        let mut available = input.len();
        loop {
            let before = offset;
            let mut written = 0;
            let mut space = block.len();
            if !self.0.compress_stream(
                op,
                &mut available,
                input,
                &mut offset,
                &mut space,
                &mut block,
                &mut written,
                &mut None,
                &mut |_: &mut interface::PredictionModeContextMap<interface::InputReferenceMut>,
                      _: &mut [interface::StaticCommand],
                      _: interface::InputPair,
                      _: &mut StandardAlloc| (),
            ) {
                return Err(ENCODE);
            }
            budget.consumed += offset - before;
            budget.append(result, &block[..written])?;
            let done = if op == Op::BROTLI_OPERATION_FINISH {
                self.0.is_finished()
            } else {
                available == 0 && !self.0.has_more_output()
            };
            if done {
                return Ok(());
            }
            if before == offset && written == 0 {
                return Err(ENCODE);
            }
        }
    }
}

fn decode(
    decoder: &mut Decoder,
    input: &[u8],
    total: &mut usize,
    budget: &mut Budget,
    result: &mut Vec<u8>,
) -> Result<bool, &'static str> {
    let mut block = [0; BLOCK];
    let mut offset = 0;
    let mut available = input.len();
    loop {
        let mut written = 0;
        let mut space = block.len();
        let before = offset;
        let status = BrotliDecompressStream(
            &mut available,
            &mut offset,
            input,
            &mut space,
            &mut written,
            &mut block,
            total,
            decoder,
        );
        budget.consumed += offset - before;
        budget.append(result, &block[..written])?;
        match status {
            BrotliResult::ResultSuccess => {
                if available != 0 {
                    budget.trailing()?;
                }
                return Ok(true);
            }
            BrotliResult::NeedsMoreInput if available == 0 => return Ok(false),
            BrotliResult::NeedsMoreOutput if written != 0 => continue,
            _ => return Err(DECODE),
        }
    }
}
