// Restricted WASI Preview 1 imports. No ambient file, network or environment access.
// web_capability::exchange bounds one UTF-8 response including the newline.
export const capabilityReplyLimit = 128 << 10;

export async function runWasi(module, input, write, signal) {
  if (!hasWasiCommandExports(module)) throw Error("Expected a WASI command with _start and memory");
  // Both command protocols carry JSON. Never strip a record's leading BOM
  // or silently replace malformed bytes inside a value.
  const stdout = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true});
  const {instance, decoders} = await createWasi(module, input, write, {}, stdout);
  // The worker can reject startup while the engine is being instantiated.
  signal?.throwIfAborted();
  instance.exports._start();
  // A normal return ends both streams. Do not silently drop an incomplete
  // UTF-8 suffix, or run a callback over an earlier command failure.
  const tail = finish(stdout);
  if (tail) write(1, tail);
  const diagnostic = finish(decoders[2]);
  if (diagnostic) write(2, diagnostic);
  if (tail) throw Error("Incomplete WASI stdout");
}

function finish(decoder) {
  // With no more bytes, the only decoding error is a truncated suffix.
  // Preserve that residue for the reader's record check or the final write.
  try { return decoder.decode(); }
  catch { return "\ufffd"; }
}

// Check the two exports used by runWasi and its I/O without starting the command.
/** @param {Uint8Array<ArrayBuffer> | WebAssembly.Module} command */
export function hasWasiCommandExports(command) {
  const module = command instanceof WebAssembly.Module ? command : new WebAssembly.Module(command);
  const fields = new Map(WebAssembly.Module.exports(module).map(({ name, kind }) => [name, kind]));
  return fields.get("_start") === "function" && fields.get("memory") === "memory";
}

// Shipping the CLI and the browser with the same ABI gate means a mismatched
// reactor cannot receive even a single byte from the selected Home file.
export function verifyVideoReactor(module) {
  const exports = new Map(WebAssembly.Module.exports(module).map(({name,kind}) => [name,kind]));
  const wasi = new Set(["environ_get", "environ_sizes_get", "clock_time_get", "fd_close",
    "fd_fdstat_get", "fd_fdstat_set_flags", "fd_prestat_get", "fd_prestat_dir_name",
    "fd_read", "fd_seek", "fd_write", "path_open", "poll_oneoff", "proc_exit"]);
  const functions = ["_initialize", "cv_open", "cv_close", "cv_duration_us", "cv_has_audio",
    "cv_seek", "cv_next", "cv_pts_us", "cv_data", "cv_len", "cv_width", "cv_height"];
  // Older reactors report only a picture's start. If the end is available,
  // require a function before handing the reactor any input.
  if (exports.has("cv_video_end_us")) functions.push("cv_video_end_us");
  const imports = WebAssembly.Module.imports(module);
  if (exports.get("memory") !== "memory" || functions.some(name => exports.get(name) !== "function") ||
      imports.filter(entry => entry.module === "cavetto_media" && entry.name === "read_at").length !== 1 ||
      imports.some(entry => entry.kind !== "function" || (entry.module === "wasi_snapshot_preview1"
        ? !wasi.has(entry.name) : entry.module !== "cavetto_media" || entry.name !== "read_at"))) {
    throw Error("Unsupported Web video decoder ABI");
  }
}

// Validate the matching subtitle timeline before a development project
// starts. Inspect WASM exports only, without instantiating either module.
export function inspectWebHost(hostBytes, videoBytes) {
  const host = new WebAssembly.Module(hostBytes);
  const hostExports = WebAssembly.Module.exports(host)
    .filter(entry => entry.kind === "function").map(entry => entry.name);
  if (!videoBytes) return hostExports;
  verifyVideoReactor(new WebAssembly.Module(videoBytes));
  const symbols = new Set(hostExports.map(name => name.replace(/_[0-9a-f]{16}$/, "")));
  for (const name of ["cavettocaptions_new", "cavettocaptions_text_at", "__wbg_cavettocaptions_free"]) {
    if (!symbols.has(name)) throw Error("Missing subtitle timeline ABI " + name);
  }
  return hostExports;
}

// Reactors provide a bounded caller-owned input import and call _initialize
// instead of _start. The page never supplies imports from application code.
export async function instantiateWasi(module, input, write, imports = {}) {
  return (await createWasi(module, input, write, imports)).instance;
}

async function createWasi(module, input, write, imports = {}, stdout = new TextDecoder()) {
  let instance, offset = 0, bytes = new Uint8Array();
  const decoders = [null, stdout, new TextDecoder()];
  // A record-oriented command can finish decoding stdout before it blocks
  // for the next input. Other WASI streams can span arbitrary reads.
  const flushStdout = () => finish(stdout);
  const memory = () => instance.exports.memory.buffer;
  const view = () => new DataView(memory());
  const put = (p, n) => view().setUint32(p, n, true);
  const badFd = () => 8; // __WASI_ERRNO_BADF
  const unsupported = () => 52; // __WASI_ERRNO_NOSYS
  function transfer(fd, iov, count, size, read) {
    if (read ? fd !== 0 : (fd !== 1 && fd !== 2)) return badFd();
    // Validate the whole transfer before a read can publish a capability
    // or a write can feed a partial record into the stream decoder.
    const buffer = memory();
    const result = new DataView(buffer, size, 4);
    const vectors = new DataView(buffer, count ? iov : 0, count * 8);
    const blocks = [];
    for (let pos = 0; pos < vectors.byteLength; pos += 8) {
      const start = vectors.getUint32(pos, true);
      blocks.push(new Uint8Array(buffer, start, vectors.getUint32(pos + 4, true)));
    }
    let total = 0;
    for (const block of blocks) {
      if (read) {
        // Reading from the Worker mailbox can block and publish a turn.
        if (!block.length) continue;
        if (offset === bytes.length && total === 0) {
          bytes = input(flushStdout);
          offset = 0;
        }
        const slice = bytes.subarray(offset, offset + block.length);
        block.set(slice);
        offset += slice.length;
        total += slice.length;
        if (slice.length < block.length) break;
      } else {
        write(fd, decoders[fd].decode(block, {stream: true}));
        total += block.length;
      }
    }
    result.setUint32(0, total, true);
    return 0;
  }
  const wasi = {
    fd_read: input ? (...args) => transfer(...args, true) : badFd,
    fd_write: write ? (...args) => transfer(...args, false) : badFd,
    environ_sizes_get(n, size) { put(n, 0); put(size, 0); return 0; },
    environ_get: () => 0,
    clock_time_get(id, precision, out) {
      if (id > 1) return unsupported();
      const ms = id === 0 ? Date.now() : performance.now();
      view().setBigUint64(out, BigInt(Math.trunc(ms * 1e6)), true);
      return 0;
    },
    random_get(ptr, len) {
      for (let i = 0; i < len; i += 65536) {
        crypto.getRandomValues(new Uint8Array(memory(), ptr+i, Math.min(65536, len-i)));
      }
      return 0;
    },
    proc_exit(code) { throw new Error("WASI exit " + code); },
    fd_close: badFd, fd_fdstat_get: badFd, fd_fdstat_set_flags: badFd,
    fd_prestat_get: badFd, fd_prestat_dir_name: badFd, fd_seek: badFd,
    path_open: badFd, path_readlink: badFd, path_remove_directory: badFd,
    path_unlink_file: badFd, poll_oneoff: unsupported,
  };
  instance = await WebAssembly.instantiate(module, {...imports, wasi_snapshot_preview1: wasi});
  return {instance, decoders};
}
