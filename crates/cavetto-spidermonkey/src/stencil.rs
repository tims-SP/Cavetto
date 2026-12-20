use mozjs::{
    context::JSContext,
    jsapi::{
        InstantiateOptions, ReadOnlyDecodeOptions, Stencil as RawStencil, TranscodeRange,
        TranscodeResult,
    },
    realm::AutoRealm,
    rooted,
    rust::{
        transform_str_to_source_text, wrappers2 as api, CompileOptionsWrapper, HandleObject,
        MutableHandleValue, Stencil,
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::{c_void, CString},
    fs,
    io::Write,
    path::{Path, PathBuf},
    ptr,
    time::Instant,
};

const MAGIC: &[u8; 8] = b"CVST0001";

/// Aggregate cache counters and timings for the most recent native application
/// activation. Durations use monotonic wall time, including scheduling delays.
/// No source, identifiers, paths or JS values are retained here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StencilCacheStats {
    pub compiles: u64,
    pub hits: u64,
    pub misses: u64,
    pub invalidations: u64,
    /// Runtime acquisition of the process-wide JS engine handle.
    pub engine_init_us: u64,
    pub last_source_bytes: usize,
    /// JSContext, self-hosted code, Realm, inspector and host bootstrap.
    pub last_bootstrap_us: u64,
    pub last_cache_read_us: u64,
    pub last_cache_write_us: u64,
    /// Includes encoding to Stencil bytes. Zero on a verified cache hit.
    pub last_compile_us: u64,
    /// Decoding and instantiation only. Excludes all script execution.
    pub last_decode_us: u64,
    pub last_eval_us: u64,
    /// Worker VM creation through initial jobs, checkpoint and Scene, or error.
    pub last_startup_us: u64,
    pub cache_bytes: usize,
}

/// Record one startup, including on early error. Each generation publishes at
/// most once, before returning the first Scene. A closed older worker must not
/// overwrite a replacement generation's statistics.
pub(super) struct Startup<'a> {
    sink: Option<&'a std::sync::Mutex<StencilCacheStats>>,
    pub sample: StencilCacheStats,
    start: Instant,
}

impl<'a> Startup<'a> {
    pub fn new(sink: Option<&'a std::sync::Mutex<StencilCacheStats>>, bytes: usize) -> Self {
        Self {
            sink,
            sample: StencilCacheStats {
                last_source_bytes: bytes,
                ..Default::default()
            },
            start: Instant::now(),
        }
    }

    pub fn bootstrap_complete(&mut self) {
        self.sample.last_bootstrap_us = self.start.elapsed().as_micros() as u64;
    }

    pub fn finish(&mut self) {
        let Some(sink) = self.sink.take() else {
            return;
        };
        self.sample.last_startup_us = self.start.elapsed().as_micros() as u64;
        if let Ok(mut total) = sink.lock() {
            let mut record = std::mem::take(&mut self.sample);
            record.engine_init_us = total.engine_init_us;
            record.hits += total.hits;
            record.compiles += total.compiles;
            record.misses += total.misses;
            record.invalidations += total.invalidations;
            *total = record;
        }
    }
}

impl Drop for Startup<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

#[repr(C)]
struct RawTranscodeBuffer {
    begin: *mut u8,
    length: usize,
    capacity: usize,
}

impl RawTranscodeBuffer {
    fn new() -> Self {
        // mozilla::Vector<uint8_t, 0, MallocAllocPolicy> initializes mBegin to
        // inlineStorage() == reinterpret_cast<uint8_t*>(sizeof(uint8_t)) == 1.
        Self {
            begin: ptr::without_provenance_mut(1),
            length: 0,
            capacity: 0,
        }
    }

    fn as_slice(&self) -> &[u8] {
        if self.length == 0 || self.capacity == 0 || (self.begin as usize) <= 1 {
            &[]
        } else {
            // SAFETY: `RawTranscodeBuffer` owns `capacity` initialized bytes at
            // `begin` (the sentinel values are filtered above) and is not mutated
            // through `&self`, so the slice stays within the allocation for `&self`.
            unsafe { std::slice::from_raw_parts(self.begin, self.length) }
        }
    }
}

impl Drop for RawTranscodeBuffer {
    fn drop(&mut self) {
        if self.capacity > 0 && (self.begin as usize) > 1 {
            // SAFETY: `RawTranscodeBuffer` mirrors mozilla::Vector, whose
            // non-empty capacity is allocated with the process C allocator this
            // buffer is paired with; `free` is called once from `Drop`.
            unsafe { free(self.begin.cast()) };
        }
    }
}

extern "C" {
    fn free(ptr: *mut c_void);

    #[cfg_attr(
        not(target_env = "msvc"),
        link_name = "_ZN2JS13EncodeStencilEP9JSContextPN2js8frontend32InitialStencilAndDelazificationsERN7mozilla6VectorIhLm0ENS6_17MallocAllocPolicyEEE"
    )]
    #[cfg_attr(
        target_env = "msvc",
        link_name = "?EncodeStencil@JS@@YA?AW4TranscodeResult@1@PEAUJSContext@@PEAUInitialStencilAndDelazifications@frontend@js@@AEAV?$Vector@E$0A@VMallocAllocPolicy@mozilla@@@mozilla@@@Z"
    )]
    fn EncodeStencil(
        cx: *mut mozjs::context::RawJSContext,
        stencil: *mut RawStencil,
        buffer: *mut RawTranscodeBuffer,
    ) -> TranscodeResult;

    #[cfg(target_env = "msvc")]
    #[link_name = "\u{1}?CompileGlobalScriptToStencil@JS@@YA?AU?$already_AddRefed@UInitialStencilAndDelazifications@frontend@js@@@@PEAUJSContext@@AEBVReadOnlyCompileOptions@1@AEAV?$SourceText@TUtf8Unit@mozilla@@@1@@Z"]
    fn CompileGlobalScriptToStencilMsvc(
        out_stencil: *mut mozjs::jsapi::already_AddRefed<RawStencil>,
        cx: *mut mozjs::context::RawJSContext,
        options: *const mozjs::jsapi::ReadOnlyCompileOptions,
        src_buf: *mut mozjs::jsapi::SourceText<mozjs::jsapi::mozilla::Utf8Unit>,
    ) -> *mut mozjs::jsapi::already_AddRefed<RawStencil>;
}

fn transcode_error(prefix: &str, code: TranscodeResult) -> String {
    let reason = match code {
        TranscodeResult::Failure_BadBuildId => "bad build id",
        TranscodeResult::Failure_AsmJSNotSupported => "asm.js not supported",
        TranscodeResult::Failure_BadDecode => "bad or truncated stencil bytes",
        TranscodeResult::Failure => "transcode failure",
        TranscodeResult::Throw => "JS exception during transcode",
        TranscodeResult::Ok => "ok",
    };
    format!("{prefix}: {reason}")
}

/// Parse and compile without creating a script object. Syntax checks can
/// discard the stencil without serializing it or touching the script cache.
pub(super) fn compile_stencil(
    cx: &mut JSContext,
    name: &str,
    source: &str,
    error_fn: fn(&mut JSContext) -> String,
) -> Result<Stencil, String> {
    let c_name = CString::new(name).map_err(|e| e.to_string())?;
    let opts = CompileOptionsWrapper::new(cx, c_name, 1);
    let mut src_text = transform_str_to_source_text(source);
    #[cfg(target_env = "msvc")]
    let raw_stencil = {
        let mut slot =
            std::mem::MaybeUninit::<mozjs::jsapi::already_AddRefed<RawStencil>>::uninit();
        // SAFETY: `slot` is a writable, properly aligned out-parameter; `cx`,
        // `opts.ptr` and `src_text` are live for the duration of the call, and
        // mozjs initializes the slot on every return path before `assume_init`.
        unsafe {
            CompileGlobalScriptToStencilMsvc(
                slot.as_mut_ptr(),
                cx.raw_cx(),
                opts.ptr,
                &raw mut src_text,
            );
            slot.assume_init()
        }
    };
    #[cfg(not(target_env = "msvc"))]
    // SAFETY: `cx`, `opts.ptr` and `src_text` are live references owned by this
    // frame, and the API returns a refcounted stencil pointer or null.
    let raw_stencil = unsafe { api::CompileGlobalScriptToStencil(cx, opts.ptr, &raw mut src_text) };
    // SAFETY: `raw_stencil` is an owning `already_AddRefed<Stencil>` returned by
    // the compile call or null; `Stencil::from_raw` takes ownership exactly once.
    let stencil = unsafe { Stencil::from_raw(raw_stencil) };
    if stencil.is_null() {
        return Err(error_fn(cx));
    }
    Ok(stencil)
}

/// Compiles `source` into a serialized SpiderMonkey Stencil buffer without
/// instantiating or executing any target script statements.
pub(super) fn compile_to_stencil_bytes(
    cx: &mut JSContext,
    name: &str,
    source: &str,
    error_fn: fn(&mut JSContext) -> String,
) -> Result<Vec<u8>, String> {
    let stencil = compile_stencil(cx, name, source, error_fn)?;
    let mut buffer = RawTranscodeBuffer::new();
    // SAFETY: `stencil` is non-null and live, `cx` is the context that compiled
    // it, and `buffer` has the `#[repr(C)]` layout expected by `EncodeStencil`
    // and remains owned by this frame until `Drop`.
    let status = unsafe { EncodeStencil(cx.raw_cx(), *stencil, &raw mut buffer) };
    if status != TranscodeResult::Ok {
        if status == TranscodeResult::Throw {
            return Err(error_fn(cx));
        }
        return Err(transcode_error("encode stencil failed", status));
    }
    let bytes = buffer.as_slice().to_vec();
    if bytes.is_empty() {
        return Err("encoded stencil is empty".into());
    }
    Ok(bytes)
}

/// Decodes a serialized Stencil buffer (4-byte aligned as required by JS::DecodeStencil),
/// instantiates a `JSScript` inside `global`'s Realm, and executes it cleanly.
fn instantiate_and_execute_stencil(
    cx: &mut JSContext,
    global: HandleObject,
    name: &str,
    bytes: &[u8],
    out: MutableHandleValue,
    error_fn: fn(&mut JSContext) -> String,
    before_execute: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("empty stencil payload".into());
    }
    // Guarantee JS::IsTranscodingBytecodeAligned (4-byte alignment) regardless of caller buffer.
    let word_count = bytes.len().div_ceil(4);
    let mut aligned = vec![0u32; word_count];
    // SAFETY: `aligned` has `word_count * 4 >= bytes.len()` initialized bytes,
    // is writable and does not overlap the immutable slice `bytes`.
    unsafe {
        ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            aligned.as_mut_ptr().cast::<u8>(),
            bytes.len(),
        );
    }
    let start_ptr = aligned.as_mut_ptr().cast::<u8>();
    // SAFETY: `bytes.len()` is at most `aligned.len() * 4`, so the resulting
    // pointer is within or one-past the `aligned` allocation.
    let end_ptr = unsafe { start_ptr.add(bytes.len()) };
    let range = TranscodeRange {
        mStart: mozjs::jsapi::mozilla::RangedPtr {
            _phantom_0: std::marker::PhantomData,
            mPtr: start_ptr,
        },
        mEnd: mozjs::jsapi::mozilla::RangedPtr {
            _phantom_0: std::marker::PhantomData,
            mPtr: end_ptr,
        },
        _phantom_0: std::marker::PhantomData,
    };
    // SAFETY: `ReadOnlyDecodeOptions` is a C POD options struct with no
    // references; the all-zero value is valid before the required fields below
    // are overwritten explicitly.
    let mut decode_opts: ReadOnlyDecodeOptions = unsafe { std::mem::zeroed() };
    decode_opts.borrowBuffer = false;
    decode_opts.usePinnedBytecode = false;

    let mut raw_stencil: *mut RawStencil = ptr::null_mut();
    // SAFETY: `cx` is live, `range` points into the 4-byte-aligned `aligned`
    // buffer kept alive for the whole call, and `raw_stencil` is a writable
    // out-pointer. `borrowBuffer = false` prevents retaining that buffer.
    let status = unsafe {
        api::DecodeStencil(
            cx,
            &raw const decode_opts,
            &raw const range,
            &raw mut raw_stencil,
        )
    };
    if status != TranscodeResult::Ok || raw_stencil.is_null() {
        if status == TranscodeResult::Throw {
            return Err(error_fn(cx));
        }
        return Err(transcode_error("decode stencil failed", status));
    }
    // SAFETY: DecodeStencil succeeded and returned a non-null owning stencil;
    // `Stencil::from_raw` assumes ownership of that single refcounted pointer.
    let stencil = unsafe {
        Stencil::from_raw(mozjs::jsapi::already_AddRefed {
            mRawPtr: raw_stencil,
            _phantom_0: std::marker::PhantomData,
        })
    };

    execute_stencil(cx, global, name, stencil, out, error_fn, before_execute)
}

/// Instantiate an inert script in its owning realm. Arm the turn deadline at
/// the last safe point shared by decoded application and fresh worker scripts.
pub(super) fn execute_stencil(
    cx: &mut JSContext,
    global: HandleObject,
    name: &str,
    stencil: Stencil,
    out: MutableHandleValue,
    error_fn: fn(&mut JSContext) -> String,
    before_execute: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let c_name = CString::new(name).map_err(|e| e.to_string())?;
    let opts = CompileOptionsWrapper::new(cx, c_name, 1);
    // SAFETY: `opts` is a live RAII wrapper owning `opts.ptr` for this scope;
    // the shared reference is only read during the calls below.
    let raw_opts = unsafe { &*opts.ptr };
    let inst_opts = InstantiateOptions {
        skipFilenameValidation: raw_opts._base.skipFilenameValidation_,
        hideScriptFromDebugger: false,
        deferDebugMetadata: false,
        eagerDelazificationStrategy_: raw_opts._base.eagerDelazificationStrategy_,
        eagerBaselineStrategy_: raw_opts._base.eagerBaselineStrategy_,
    };

    let mut realm = AutoRealm::new_from_handle(cx, global);
    let (_, realm_cx) = realm.global_and_reborrow();
    rooted!(&in(realm_cx) let script =
    // SAFETY: `realm_cx` is entered into `global`'s realm, `stencil` is a
    // live compiled stencil, and the API returns an owning script handle
    // that is immediately rooted by the surrounding macro.
    unsafe {
        api::InstantiateGlobalStencil(realm_cx, &raw const inst_opts, *stencil, ptr::null_mut())
    });
    if script.get().is_null() {
        return Err(error_fn(realm_cx));
    }
    before_execute()?;
    // SAFETY: `realm_cx` is live, `script` is a non-null rooted handle in that
    // realm, and `out` is a valid handle supplied by the caller for the result.
    let ok = unsafe {
        mozjs::jsapi::JS_ExecuteScript(realm_cx.raw_cx(), script.handle().into(), out.into())
    };
    if !ok {
        return Err(error_fn(realm_cx));
    }
    Ok(())
}

#[cfg(feature = "node-compat")]
pub(crate) const NODE_BOOTSTRAP: &str = "node-compat-bootstrap.js";

pub(crate) struct StencilCache {
    dir: PathBuf,
    engine_tag: [u8; 32],
}

impl StencilCache {
    pub(crate) fn open(cache_dir: PathBuf, engine_version: &str) -> Result<Self, String> {
        fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        Ok(Self::in_directory(cache_dir, engine_version))
    }

    pub(crate) fn in_directory(cache_dir: PathBuf, engine_version: &str) -> Self {
        let mut h = Sha256::new();
        h.update(b"cavetto-stencil-engine-v1\0");
        h.update(engine_version.as_bytes());
        h.update(b"\0");
        h.update(&(usize::BITS as u32).to_le_bytes());
        h.update(if cfg!(target_endian = "little") {
            b"le"
        } else {
            b"be"
        });
        let engine_tag: [u8; 32] = h.finalize().into();
        Self {
            dir: cache_dir,
            engine_tag,
        }
    }

    pub(crate) fn path_for(&self, name: &str) -> PathBuf {
        let mut h = Sha256::new();
        h.update(self.engine_tag);
        h.update(b"\0");
        h.update(name.as_bytes());
        let hex = format!("{:x}", h.finalize());
        self.dir.join(format!("{hex}.stencil"))
    }

    // A host script must never hit an application artifact, even if their names match.
    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    pub(crate) fn entry_bootstrap(&self) -> Self {
        Self {
            dir: self.dir.join("entry-bootstrap"),
            engine_tag: self.engine_tag,
        }
    }

    #[cfg(all(feature = "node-compat", target_os = "linux"))]
    pub(crate) fn stage_entry_bootstrap(&self, state: &Path) -> std::io::Result<()> {
        let child = Self {
            dir: dir_opt(state),
            engine_tag: self.engine_tag,
        }
        .entry_bootstrap();
        fs::create_dir_all(&child.dir)?;
        fs::hard_link(self.path_for(NODE_BOOTSTRAP), child.path_for(NODE_BOOTSTRAP))
    }

    fn source_hash(source: &str) -> [u8; 32] {
        Sha256::digest(source.as_bytes()).into()
    }

    /// Loads verified Stencil bytes for `(name, source)` if present and valid;
    /// removes and flags corrupt, tampered, or mismatched-source cache entries.
    pub(crate) fn read_verified(
        &self,
        name: &str,
        source: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let path = self.path_for(name);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        // Header: 8-byte MAGIC + 32-byte engine_tag + 32-byte source_sha256 + 32-byte payload_sha256 + 8-byte len = 112 bytes.
        if bytes.len() < 112 || &bytes[0..8] != MAGIC {
            let _ = fs::remove_file(&path);
            return Err("invalid stencil cache magic or header".into());
        }
        if bytes[8..40] != self.engine_tag {
            let _ = fs::remove_file(&path);
            return Err("stencil cache engine mismatch".into());
        }
        let expected_src = Self::source_hash(source);
        if bytes[40..72] != expected_src {
            let _ = fs::remove_file(&path);
            return Err("stencil cache source digest mismatch".into());
        }
        let payload_len = u64::from_le_bytes(bytes[104..112].try_into().unwrap());
        if payload_len == 0 || payload_len != (bytes.len() - 112) as u64 {
            let _ = fs::remove_file(&path);
            return Err("truncated or malformed stencil payload".into());
        }
        let payload = &bytes[112..];
        let actual_payload_sha: [u8; 32] = Sha256::digest(payload).into();
        if actual_payload_sha != bytes[72..104] {
            let _ = fs::remove_file(&path);
            return Err("stencil payload checksum mismatch".into());
        }
        Ok(Some(payload.to_vec()))
    }

    pub(crate) fn invalidate(&self, name: &str) {
        let _ = fs::remove_file(self.path_for(name));
    }

    pub(crate) fn write_atomic(
        &self,
        name: &str,
        source: &str,
        payload: &[u8],
    ) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let path = self.path_for(name);
        let pid = std::process::id();
        let seq = WRITE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_path = self.dir.join(format!(".stencil-{pid}-{seq}.tmp"));
        let mut tmp = fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
        let source_sha = Self::source_hash(source);
        let payload_sha: [u8; 32] = Sha256::digest(payload).into();
        let write_res = (|| -> std::io::Result<()> {
            tmp.write_all(MAGIC)?;
            tmp.write_all(&self.engine_tag)?;
            tmp.write_all(&source_sha)?;
            tmp.write_all(&payload_sha)?;
            tmp.write_all(&(payload.len() as u64).to_le_bytes())?;
            tmp.write_all(payload)?;
            tmp.flush()
        })();
        drop(tmp);
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.to_string());
        }
        if let Err(err) = fs::rename(&tmp_path, &path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.to_string());
        }
        Ok(())
    }
}

static WRITE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(super) fn load_or_compile_and_execute(
    cx: &mut JSContext,
    global: HandleObject,
    name: &str,
    source: &str,
    mut out: MutableHandleValue,
    cache: Option<&StencilCache>,
    sample: &mut StencilCacheStats,
    error_fn: fn(&mut JSContext) -> String,
    before_execute: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let mut ready = Some(before_execute);
    let mut try_execute = |cx: &mut JSContext, bytes: &[u8], sample: &mut StencilCacheStats| {
        let decode_start = Instant::now();
        let mut executing = None;
        let result = instantiate_and_execute_stencil(
            cx,
            global,
            name,
            bytes,
            out.reborrow(),
            error_fn,
            || {
                sample.last_decode_us += decode_start.elapsed().as_micros() as u64;
                let start = ready.take().ok_or("application already started")?;
                start()?;
                executing = Some(Instant::now());
                Ok(())
            },
        );
        if let Some(t) = executing {
            sample.last_eval_us = t.elapsed().as_micros() as u64;
        } else if ready.is_some() {
            sample.last_decode_us += decode_start.elapsed().as_micros() as u64;
        }
        (result, ready.is_none())
    };
    if let Some(cache) = cache {
        let t0 = Instant::now();
        let verified = cache.read_verified(name, source);
        sample.last_cache_read_us = t0.elapsed().as_micros() as u64;
        match verified {
            Ok(Some(cached)) => {
                let (result, started) = try_execute(cx, &cached, sample);
                if started {
                    // An error thrown by the application (even one containing
                    // "malformed" or "decode stencil") must never retry JS.
                    sample.hits = 1;
                    sample.cache_bytes = cached.len();
                    return result;
                }
                cache.invalidate(name);
                sample.invalidations = 1;
            }
            Ok(None) => {}
            Err(_) => sample.invalidations = 1,
        }
        sample.misses = 1;
    }
    let t0 = Instant::now();
    let compiled = compile_to_stencil_bytes(cx, name, source, error_fn);
    sample.last_compile_us = t0.elapsed().as_micros() as u64;
    let encoded = compiled?;
    sample.compiles = 1;
    sample.cache_bytes = encoded.len();
    if let Some(cache) = cache {
        let t1 = Instant::now();
        let _ = cache.write_atomic(name, source, &encoded);
        sample.last_cache_write_us = t1.elapsed().as_micros() as u64;
    }
    try_execute(cx, &encoded, sample).0
}

pub(crate) fn dir_opt(root: &Path) -> PathBuf {
    root.join("stencil-cache")
}
