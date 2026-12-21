//! Node 24 histogram interchange and statistics. See docs/specs/node-compat.md.
//! The JS bridge uses little-endian words so neither 64-bit counts nor doubles
//! are rounded by JSON. Only populated HDR buckets cross the boundary.
use super::node_binary::{body, empty, TaskResult, MAX_BINARY};
use minicbor::{data::Type, Decoder, Encoder};
use serde_json::{json, Value};
use statrs::distribution::{ContinuousCDF, Normal, StudentsT};

const HEADER: usize = 15;
const INVALID: &str = "ERR_INVALID_ARG_VALUE: invalid histogram";
const MAX: u64 = i64::MAX as u64;

fn number(d: &mut Decoder<'_>) -> Option<u64> {
    let value = match d.datatype().ok()? {
        Type::F64 => d.f64().ok()?,
        Type::F32 => f64::from(d.f32().ok()?),
        _ => d.u64().ok()? as f64,
    };
    value.is_finite().then_some(value.to_bits())
}

fn decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut d = Decoder::new(input);
    // Slots 0..9 match the Node CBOR keys. 10..14 are the nested EWMA
    // state. Sentinels distinguish omitted extrema from raw zero values.
    let mut words = vec![0_u64; HEADER];
    words[0] = 1;
    words[1] = 1;
    words[2] = MAX;
    words[3] = 3;
    words[5] = u64::MAX;
    words[6] = u64::MAX;
    words[8] = 1_f64.to_bits();
    let mut seen = [false; 12];
    let mut total = 0_u64;
    let mut index = 0_u32;
    for _ in 0..d.map().ok()?? {
        let key = usize::from(d.u8().ok()?);
        if std::mem::replace(seen.get_mut(key)?, true) {
            return None;
        }
        match key {
            8 => words[8] = number(&mut d)?,
            10 => {
                let n = usize::try_from(d.array().ok()??).ok()?;
                if n % 2 != 0 || n > input.len() - d.position() || n > MAX_BINARY / 8 - HEADER {
                    return None;
                }
                for pair in 0..n / 2 {
                    let delta = d.u32().ok()?;
                    if pair > 0 && delta == 0 {
                        return None;
                    }
                    index = index.checked_add(delta)?;
                    let count = d.u64().ok()?;
                    total = total.checked_add(count)?;
                    if total > MAX {
                        return None;
                    }
                    words.extend([u64::from(index), count]);
                }
            }
            11 => {
                let mut ewma = [false; 5];
                for _ in 0..d.map().ok()?? {
                    let field = usize::from(d.u8().ok()?);
                    if std::mem::replace(ewma.get_mut(field)?, true) {
                        return None;
                    }
                    words[10 + field] = if field == 4 {
                        d.u64().ok().filter(|v| *v <= MAX)?
                    } else {
                        number(&mut d)?
                    };
                }
            }
            _ => words[key] = d.u64().ok().filter(|v| *v <= MAX)?,
        }
    }
    let low = words[1];
    let high = words[2];
    let digits = u32::try_from(words[3]).ok()?;
    if words[0] != 1
        || low == 0
        || high < 2 * low
        || !(1..=5).contains(&digits)
        || (seen[4] && total != words[4])
        || d.position() != input.len()
    {
        return None;
    }
    // Validate the sparse indexes against the computed layout. Never
    // allocate an array based on the external counts length.
    let half = (2 * 10_u64.pow(digits)).next_power_of_two() / 2;
    let shifts = high.ilog2().saturating_sub(low.ilog2() + half.ilog2());
    let length = (u64::from(shifts) + 2) * half;
    if words[9] != length || words[7] >= length || u64::from(index) >= length {
        return None;
    }
    words[4] = total;
    Some(words.into_iter().flat_map(u64::to_le_bytes).collect())
}

fn encode(input: &[u8]) -> Option<Vec<u8>> {
    if input.len() < HEADER * 8 || (input.len() - HEADER * 8) % 16 != 0 {
        return None;
    }
    let word = |i: usize| -> Option<u64> {
        Some(u64::from_le_bytes(
            input.get(i * 8..i * 8 + 8)?.try_into().ok()?,
        ))
    };
    let mut out = Encoder::new(Vec::new());
    let ewma = f64::from_bits(word(10)?) > 0.0;
    out.map(if ewma { 12 } else { 11 }).ok()?;
    for key in 0..10 {
        out.u8(key as u8).ok()?;
        if key == 8 {
            out.f64(f64::from_bits(word(key)?)).ok()?;
        } else {
            out.u64(word(key)?).ok()?;
        }
    }
    let size = input.len() / 8;
    out.u8(10).ok()?.array((size - HEADER) as u64).ok()?;
    let mut prev = 0;
    for i in (HEADER..size).step_by(2) {
        let index = word(i)?;
        out.u64(index.checked_sub(prev)?)
            .ok()?
            .u64(word(i + 1)?)
            .ok()?;
        prev = index;
    }
    if ewma {
        out.u8(11).ok()?.map(5).ok()?;
        for k in 0..4 {
            out.u8(k as u8)
                .ok()?
                .f64(f64::from_bits(word(10 + k)?))
                .ok()?;
        }
        out.u8(4).ok()?.u64(word(14)?).ok()?;
    }
    Some(out.into_writer())
}

pub(super) fn run(op: &str, args: &Value, input: &[u8]) -> TaskResult {
    match op {
        "histogram.export" => body(encode(input).ok_or(INVALID)?),
        "histogram.import" => body(decode(input).ok_or(INVALID)?),
        "histogram.qrde" => super::node_quantiles::qrde(args, input),
        "histogram.ranks" => super::node_quantiles::ranks(args),
        "histogram.stats" => {
            // Preserve the tail at one ULP below 1 across the JSON bridge.
            let confidence = args[0]
                .as_str()
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|p| *p > 0.0 && *p < 1.0)
                .ok_or(INVALID)?;
            let tail = (1.0 - confidence) / 2.0;
            let x = args[1].as_f64().ok_or(INVALID)?.abs();
            let (critical, p) = if let Some(df) = args[2].as_f64() {
                let t = StudentsT::new(0.0, 1.0, df).map_err(|_| INVALID)?;
                let critical = if df == 1.0 {
                    if confidence < 0.5 {
                        (std::f64::consts::FRAC_PI_2 * confidence).tan()
                    } else {
                        1.0 / (std::f64::consts::PI * tail).tan()
                    }
                } else {
                    -t.inverse_cdf(tail)
                };
                (critical, 2.0 * t.sf(x))
            } else {
                let z = Normal::standard();
                (-z.inverse_cdf(tail), 2.0 * z.sf(x))
            };
            empty(json!([critical, p]))
        }
        _ => Err(INVALID.to_owned()),
    }
}
