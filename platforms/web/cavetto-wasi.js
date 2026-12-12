// Restricted WASI Preview 1 imports. No ambient file, network or environment access.
export async function runWasi(module, input, write) {
  let instance, offset = 0, bytes = new Uint8Array();
  const decoders = [null, new TextDecoder(), new TextDecoder()];
  const memory = () => instance.exports.memory.buffer;
  const view = () => new DataView(memory());
  const put = (p, n) => view().setUint32(p, n, true);
  const badFd = () => 8; // __WASI_ERRNO_BADF
  const unsupported = () => 52; // __WASI_ERRNO_NOSYS
  function transfer(fd, iov, count, size, read) {
    if (read ? fd !== 0 : (fd !== 1 && fd !== 2)) return badFd();
    let total = 0;
    for (let i = 0; i < count; i++, iov += 8) {
      const block = new Uint8Array(memory(), view().getUint32(iov, true), view().getUint32(iov+4, true));
      if (read) {
        if (offset === bytes.length && total === 0) {
          bytes = input();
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
    put(size, total);
    return 0;
  }
  const wasi = {
    fd_read: (...args) => transfer(...args, true),
    fd_write: (...args) => transfer(...args, false),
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
  instance = await WebAssembly.instantiate(module, {wasi_snapshot_preview1: wasi});
  instance.exports._start();
}
