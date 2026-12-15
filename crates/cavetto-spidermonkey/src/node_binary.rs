//! Shared engine-independent binary ownership and provider result contract.
use serde_json::Value;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
pub const MAX_BINARY: usize = 8 * 1024 * 1024;
const MAX_EXTERNAL: usize = 32 * 1024 * 1024;
pub(super) struct ResultData {
    pub(super) value: Value,
    pub(super) bytes: Option<Vec<u8>>,
    pub(super) generated: Option<(Value, zeroize::Zeroizing<Vec<u8>>)>,
}
pub(super) type TaskResult = Result<ResultData, String>;

pub(super) fn empty(value: Value) -> TaskResult {
    Ok(ResultData {
        value,
        bytes: None,
        generated: None,
    })
}
pub(super) fn body(bytes: Vec<u8>) -> TaskResult {
    Ok(ResultData {
        value: Value::Null,
        bytes: Some(bytes),
        generated: None,
    })
}
#[derive(Default)]
pub struct BinaryMetrics {
    pub crypto_input_borrowed: AtomicU64,
    pub crypto_input_copied: AtomicU64,
    pub crypto_key_imported: AtomicU64,
    pub crypto_cipher_direct: AtomicU64,
    pub crypto_inplace_bytes: AtomicU64,
    pub crypto_cipher_buffered: AtomicUsize,
    pub crypto_cipher_buffered_peak: AtomicUsize,
    pub active_crypto_states: AtomicUsize,
    pub active_crypto_keys: AtomicUsize,
    pub peak_crypto_keys: AtomicUsize,
    pub crypto_pressure_gc: AtomicU64,
    pub external_capacity: AtomicUsize,
    pub external_peak: AtomicUsize,
    pub external_bytes: AtomicU64,
    pub external_freed: AtomicU64,
    pub copied_reads: AtomicU64,
}
impl BinaryMetrics {
    pub fn reserve_external(&self, n: usize, len: usize) -> bool {
        let mut x = self.external_capacity.load(Ordering::Relaxed);
        loop {
            if x.saturating_add(n) > MAX_EXTERNAL {
                self.copied_reads.fetch_add(len as u64, Ordering::Relaxed);
                return false;
            }
            match self.external_capacity.compare_exchange_weak(
                x,
                x + n,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    self.external_peak.fetch_max(x + n, Ordering::Relaxed);
                    self.external_bytes.fetch_add(len as u64, Ordering::Relaxed);
                    return true;
                }
                Err(v) => x = v,
            }
        }
    }
}
