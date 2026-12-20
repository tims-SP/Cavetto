//! Spec: docs/specs/node-compat.md. In-memory Node Buffer transcoding.
use super::{MAX_BINARY, TaskResult, body};
use serde_json::Value;

const INVALID: &str = "U_INVALID_CHAR_FOUND: ill-formed text";
const UNKNOWN: &str = "U_ILLEGAL_ARGUMENT_ERROR: unsupported encoding";

pub(super) fn convert(args: &Value, input: &[u8]) -> TaskResult {
    let from = args[0].as_str().ok_or(UNKNOWN)?;
    let to = args[1].as_str().ok_or(UNKNOWN)?;
    let mut bytes = Vec::with_capacity(input.len());
    let mut emit = |c: char| -> Result<(), &'static str> {
        match to {
            "utf8" => bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            "utf16le" => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    bytes.extend_from_slice(&unit.to_le_bytes());
                }
            }
            "latin1" | "ascii" => {
                let max = if to == "ascii" { 127 } else { 255 };
                bytes.push(if u32::from(c) <= max { c as u8 } else { b'?' });
            }
            _ => return Err(UNKNOWN),
        }
        if bytes.len() > MAX_BINARY {
            return Err("EFBIG: transcoded data exceeds task limit");
        }
        Ok(())
    };
    match from {
        "utf8" => {
            for chunk in input.utf8_chunks() {
                for c in chunk.valid().chars() {
                    emit(c)?;
                }
                if !chunk.invalid().is_empty() {
                    if to == "utf16le" {
                        return Err(INVALID.into());
                    }
                    emit(char::REPLACEMENT_CHARACTER)?;
                }
            }
        }
        "utf16le" => {
            let units = input
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
            for item in char::decode_utf16(units) {
                match item {
                    Ok(c) => emit(c)?,
                    Err(_) if to == "utf8" => return Err(INVALID.into()),
                    Err(_) => emit(char::REPLACEMENT_CHARACTER)?,
                }
            }
        }
        "ascii" | "latin1" => {
            for &byte in input {
                // The ASCII to UCS-2 conversion widens individual bytes.
                if from == "ascii" && to != "utf16le" && !byte.is_ascii() {
                    emit(char::REPLACEMENT_CHARACTER)?;
                } else {
                    emit(char::from(byte))?;
                }
            }
        }
        _ => return Err(UNKNOWN.into()),
    }
    body(bytes)
}
