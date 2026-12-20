use mozjs::{
    context::JSContext,
    jsapi::{
        InstantiateOptions, ReadOnlyDecodeOptions, Stencil as RawStencil,
        TranscodeRange, TranscodeResult,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StencilCacheStats {
    pub compiles: u64,
    pub hits: u64,
    pub misses: u64,
    pub invalidations: u64,
    pub last_compile_us: u64,
    pub last_decode_us: u64,
    pub cache_bytes: usize,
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
    let raw_stencil =
        unsafe { api::CompileGlobalScriptToStencil(cx, opts.ptr, &raw mut src_text) };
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
pub(super) fn instantiate_and_execute_stencil(
    cx: &mut JSContext,
    global: HandleObject,
    name: &str,
    bytes: &[u8],
    out: MutableHandleValue,
    error_fn: fn(&mut JSContext) -> String,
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
        ptr::copy_nonoverlapping(bytes.as_ptr(), aligned.as_mut_ptr().cast::<u8>(), bytes.len());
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
    let status = unsafe { api::DecodeStencil(cx, &raw const decode_opts, &raw const range, &raw mut raw_stencil) };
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
        // live decoded stencil, and the API returns an owning script handle
        // that is immediately rooted by the surrounding macro.
        unsafe {
            api::InstantiateGlobalStencil(realm_cx, &raw const inst_opts, *stencil, ptr::null_mut())
        });
    if script.get().is_null() {
        return Err(error_fn(realm_cx));
    }
    // SAFETY: `realm_cx` is live, `script` is a non-null rooted handle in that
    // realm, and `out` is a valid handle supplied by the caller for the result.
    let ok = unsafe { mozjs::jsapi::JS_ExecuteScript(realm_cx.raw_cx(), script.handle().into(), out.into()) };
    if !ok {
        return Err(error_fn(realm_cx));
    }
    Ok(())
}

pub(crate) struct StencilCache {
    dir: PathBuf,
    engine_tag: [u8; 32],
}

impl StencilCache {
    pub(crate) fn open(cache_dir: PathBuf, engine_version: &str) -> Result<Self, String> {
        fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        let mut h = Sha256::new();
        h.update(b"cavetto-stencil-engine-v1\0");
        h.update(engine_version.as_bytes());
        h.update(b"\0");
        h.update(&(usize::BITS as u32).to_le_bytes());
        h.update(if cfg!(target_endian = "little") { b"le" } else { b"be" });
        let engine_tag: [u8; 32] = h.finalize().into();
        Ok(Self {
            dir: cache_dir,
            engine_tag,
        })
    }

    pub(crate) fn path_for(&self, name: &str) -> PathBuf {
        let mut h = Sha256::new();
        h.update(self.engine_tag);
        h.update(b"\0");
        h.update(name.as_bytes());
        let hex = format!("{:x}", h.finalize());
        self.dir.join(format!("{hex}.stencil"))
    }

    /// Derive a scoped subdirectory for one application's Node compile cache.
    /// The virtual directory is hashed into a single safe path component; no
    /// guest-supplied string ever reaches the filesystem as a path.
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    pub(crate) fn node_namespace(&self, artifact_id: &str, virtual_dir: &str) -> Result<Self, String> {
        if artifact_id.is_empty() || artifact_id.len() > 512 {
            return Err("EINVAL: compile cache artifact identity".into());
        }
        if virtual_dir.is_empty() || virtual_dir.len() > 4096 {
            return Err("EINVAL: compile cache directory".into());
        }
        let mut h = Sha256::new();
        h.update(b"cavetto-node-compile-cache-v1\0");
        h.update(artifact_id.as_bytes());
        h.update(b"\0");
        h.update(virtual_dir.as_bytes());
        let hex = format!("{:x}", h.finalize());
        let dir = self.dir.join(format!("node-{hex}"));
        fs::create_dir_all(&dir).map_err(|_| "EIO: cannot create compile cache directory".to_string())?;
        Ok(Self {
            dir,
            engine_tag: self.engine_tag,
        })
    }

    /// Copy an already host-trusted entry from another cache into this
    /// namespace without touching the source cache. The source bytes are
    /// read only from the host-owned primary path for `name`; a missing or
    /// invalid source is left untouched (never invalidated here) and yields
    /// `Ok(false)`. The copy is written through a unique temp file and an
    /// atomic rename so no partial entry is ever visible.
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    pub(crate) fn mirror_from(&self, source: &StencilCache, name: &str) -> Result<bool, String> {
        let source_path = source.path_for(name);
        let bytes = match fs::read(&source_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.to_string()),
        };
        if !Self::valid_header(&bytes, &self.engine_tag) {
            return Ok(false);
        }
        self.write_bytes_atomic(name, &bytes)?;
        Ok(true)
    }

    /// Flush every cached entry in the active namespace to stable storage by
    /// syncing each entry file descriptor, then the directory metadata. A
    /// missing directory is treated as already flushed.
    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    pub(crate) fn flush(&self) -> Result<(), String> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err("EIO: cannot read compile cache directory".to_string()),
        };
        for entry in entries {
            let entry = entry.map_err(|_| "EIO: cannot read compile cache directory".to_string())?;
            let path = entry.path();
            let is_file = path
                .extension()
                .is_some_and(|ext| ext == "stencil");
            if !is_file {
                continue;
            }
            let file = fs::File::open(&path)
                .map_err(|_| "EIO: cannot open compile cache entry".to_string())?;
            file.sync_data()
                .map_err(|_| "EIO: cannot flush compile cache entry".to_string())?;
        }
        let dir = fs::File::open(&self.dir)
            .map_err(|_| "EIO: cannot open compile cache directory".to_string())?;
        dir.sync_data()
            .map_err(|_| "EIO: cannot flush compile cache directory".to_string())?;
        Ok(())
    }

    #[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
    fn valid_header(bytes: &[u8], engine_tag: &[u8; 32]) -> bool {
        if bytes.len() < 112 || &bytes[0..8] != MAGIC || &bytes[8..40] != engine_tag {
            return false;
        }
        let payload_len = u64::from_le_bytes(bytes[104..112].try_into().unwrap());
        if payload_len == 0 || (bytes.len() - 112) as u64 != payload_len {
            return false;
        }
        let payload = &bytes[112..];
        let actual_payload_sha: [u8; 32] = Sha256::digest(payload).into();
        actual_payload_sha == bytes[72..104]
    }

    fn source_hash(source: &str) -> [u8; 32] {
        Sha256::digest(source.as_bytes()).into()
    }

    /// Loads verified Stencil bytes for `(name, source)` if present and valid;
    /// removes and flags corrupt, tampered, or mismatched-source cache entries.
    pub(crate) fn read_verified(&self, name: &str, source: &str) -> Result<Option<Vec<u8>>, String> {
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
        if payload_len == 0 || (bytes.len() - 112) as u64 != payload_len {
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

    pub(crate) fn write_atomic(&self, name: &str, source: &str, payload: &[u8]) -> Result<(), String> {
        let mut framed = Vec::with_capacity(112 + payload.len());
        let source_sha = Self::source_hash(source);
        let payload_sha: [u8; 32] = Sha256::digest(payload).into();
        framed.extend_from_slice(MAGIC);
        framed.extend_from_slice(&self.engine_tag);
        framed.extend_from_slice(&source_sha);
        framed.extend_from_slice(&payload_sha);
        framed.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        framed.extend_from_slice(payload);
        self.write_bytes_atomic(name, &framed)
    }

    fn write_bytes_atomic(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let path = self.path_for(name);
        let pid = std::process::id();
        let seq = WRITE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_path = self.dir.join(format!(".stencil-{pid}-{seq}.tmp"));
        let mut tmp = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| e.to_string())?;
        let write_res = (|| -> std::io::Result<()> {
            tmp.write_all(bytes)?;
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
    stats: Option<&std::sync::Mutex<StencilCacheStats>>,
    error_fn: fn(&mut JSContext) -> String,
) -> Result<(), String> {
    let mut invalidated = false;
    if let Some(cache) = cache {
        match cache.read_verified(name, source) {
            Ok(Some(cached)) => {
                let t0 = Instant::now();
                rooted!(&in(cx) let mut cached_rval = mozjs::jsval::UndefinedValue());
                match instantiate_and_execute_stencil(
                    cx,
                    global,
                    name,
                    &cached,
                    cached_rval.handle_mut(),
                    error_fn,
                ) {
                    Ok(()) => {
                        out.set(cached_rval.get());
                        if let Some(stats) = stats {
                            if let Ok(mut g) = stats.lock() {
                                g.hits += 1;
                                g.last_decode_us = t0.elapsed().as_micros() as u64;
                                g.cache_bytes = cached.len();
                            }
                        }
                        return Ok(());
                    }
                    Err(err) => {
                        // Corrupt cache payload or decode rejection; drop and fall back cleanly.
                        if err.contains("decode stencil") || err.contains("malformed") {
                            cache.invalidate(name);
                            invalidated = true;
                        } else {
                            return Err(err);
                        }
                    }
                }
            }
            Ok(None) => {}
            Err(_) => {
                invalidated = true;
            }
        }
    }

    let t0 = Instant::now();
    let encoded = compile_to_stencil_bytes(cx, name, source, error_fn)?;
    let compile_us = t0.elapsed().as_micros() as u64;
    if let Some(cache) = cache {
        let _ = cache.write_atomic(name, source, &encoded);
    }
    let t1 = Instant::now();
    let res = instantiate_and_execute_stencil(cx, global, name, &encoded, out, error_fn);
    let decode_us = t1.elapsed().as_micros() as u64;
    if let Some(stats) = stats {
        if let Ok(mut g) = stats.lock() {
            g.compiles += 1;
            if cache.is_some() {
                g.misses += 1;
            }
            if invalidated {
                g.invalidations += 1;
            }
            g.last_compile_us = compile_us;
            g.last_decode_us = decode_us;
            g.cache_bytes = encoded.len();
        }
    }
    res
}

pub(crate) fn dir_opt(root: &Path) -> PathBuf {
    root.join("stencil-cache")
}
