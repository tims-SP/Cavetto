//! Keep the encoder/decoder alive across writes. In particular, dropping an
//! unfinished encoder must not implicitly compress the remaining input.
use super::{Budget, Flush, BLOCK, DECODE, ENCODE, TRUNCATED};
use brotli::enc::{
    encode::{
        BrotliEncoderDestroyInstance, BrotliEncoderOperation as Op,
        BrotliEncoderParameter as Param, BrotliEncoderStateStruct,
    },
    interface, StandardAlloc,
};
use brotli::{BrotliDecompressStream, BrotliResult, BrotliState};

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
        dictionary: Vec<u8>,
    },
    Encode(Box<Encoder>),
    Decode {
        decoder: Box<Decoder>,
        complete: bool,
    },
}

pub(super) struct Brotli {
    state: State,
    total_out: usize,
}

impl Brotli {
    pub(super) fn new(quality: Option<u32>, dictionary: Vec<u8>) -> Self {
        Self {
            state: State::Pending {
                quality,
                dictionary,
            },
            total_out: 0,
        }
    }

    pub(super) fn write(
        &mut self,
        input: &[u8],
        flush: Flush,
        budget: &mut Budget,
        result: &mut Vec<u8>,
    ) -> Result<(), &'static str> {
        // Setting a dictionary builds a hash table. Do this in the first
        // background write, never in the synchronous slot reservation.
        if let State::Pending {
            quality,
            dictionary,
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
                    std::mem::take(dictionary).into(),
                ));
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
