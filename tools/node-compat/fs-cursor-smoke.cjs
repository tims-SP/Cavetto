// Spec: docs/specs/node-compat.md
// Shared by the native descriptor smoke and the system Node comparison.
const assert = require('assert');
const { once } = require('events');

module.exports = async function checkFileCursors(filename, fs = require('fs')) {
  fs.writeFileSync(filename, 'ABCDE');
  const trace = [];
  const nextByte = fd => {
    const buffer = Buffer.alloc(1);
    assert.strictEqual(fs.readSync(fd, buffer, 0, 1, null), 1);
    return buffer.toString();
  };
  async function consume(stream) {
    const chunks = [];
    for await (const chunk of stream) chunks.push(chunk);
    return Buffer.concat(chunks).toString();
  }
  for (const [kind, start] of [['fd', undefined], ['handle', undefined], ['fd', 0], ['handle', 0], ['fd', 2], ['handle', 2]]) {
    const handle = kind === 'handle' ? await fs.promises.open(filename, 'r') : null;
    const fd = handle ? handle.fd : fs.openSync(filename, 'r');
    let stream;
    try {
      const first = Buffer.alloc(2);
      if (handle) assert.strictEqual((await handle.read(first, 0, 2, null)).bytesRead, 2);
      else assert.strictEqual(fs.readSync(fd, first, 0, 2, null), 2);
      const options = { autoClose: false, end: start === undefined ? 1 : start + 1, highWaterMark: 1, ...(start === undefined ? {} : { start }) };
      stream = handle ? handle.createReadStream(options) : fs.createReadStream(filename, { ...options, fd });
      const ranged = await consume(stream);
      const following = nextByte(fd);
      const expected = ['AB', start === 0 ? 'AB' : 'CD', start === undefined ? 'E' : 'C'];
      assert.deepStrictEqual([first.toString(), ranged, following], expected, kind + ' stream cursor');
      trace.push([kind + '-stream', start ?? null, first.toString(), ranged, following]);
    } finally {
      if (stream && !stream.closed) {
        const closed = once(stream, 'close');
        stream.destroy();
        await closed;
      } else if (!stream) {
        if (handle) await handle.close();
        else fs.closeSync(fd);
      }
    }
  }
  for (const kind of ['sync', 'callback', 'handle']) {
    for (const position of [null, 2]) {
      const handle = kind === 'handle' ? await fs.promises.open(filename, 'r') : null;
      const fd = handle ? handle.fd : fs.openSync(filename, 'r');
      try {
        const buffers = [Buffer.alloc(0), Buffer.alloc(2)];
        let count;
        if (handle) {
          const result = await handle.readv(buffers, position);
          assert.strictEqual(result.buffers, buffers);
          count = result.bytesRead;
        } else if (kind === 'sync') count = fs.readvSync(fd, buffers, position);
        else {
          let returned = false;
          const reading = new Promise((resolve, reject) => {
            fs.readv(fd, buffers, position, (error, bytesRead, original) => {
              if (error) return reject(error);
              try {
                assert(returned, 'readv callback must be asynchronous');
                assert.strictEqual(original, buffers);
                resolve(bytesRead);
              } catch (failure) { reject(failure); }
            });
          });
          returned = true;
          count = await reading;
        }
        const following = nextByte(fd);
        const expected = position === null ? ['AB', 'C'] : ['CD', 'A'];
        assert.strictEqual(count, 2, kind + ' empty leading vector');
        assert.strictEqual(buffers[0].length, 0);
        assert.deepStrictEqual([buffers[1].toString(), following], expected, kind + ' readv cursor');
        trace.push([kind + '-readv', position, count, buffers[1].toString(), following]);
      } finally {
        if (handle) await handle.close();
        else fs.closeSync(fd);
      }
    }
  }
  return trace;
};
