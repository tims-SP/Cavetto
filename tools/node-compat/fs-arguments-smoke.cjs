// Run unchanged under Node and the native SpiderMonkey fs smoke. The caller
// supplies its own temporary directory. No absolute host path is required.
const assert = require('assert');
const { EventEmitter } = require('events');
const fs = require('fs');
const fsp = fs.promises;

module.exports = async function checkFileArguments(directory) {
  const filename = directory + '/arguments.txt';
  const invalid = { code: 'ERR_INVALID_ARG_TYPE', name: 'TypeError' };
  const unexpected = () => assert.fail('callback on invalid input');
  const handle = await fsp.open(filename, 'w+');
  assert(handle instanceof EventEmitter);
  let closes = 0;
  handle.on('close', () => { closes++; });
  try {
    await handle.write('ab');
    for (const value of [false, 0, null, undefined, {}, Symbol(), new String('x')]) {
      await assert.rejects(handle.write(value), { code: invalid.code, message: /"buffer"/ });
      assert.throws(() => fs.readdir(value, unexpected), invalid);
      await assert.rejects(fsp.readdir(value), invalid);
    }
    const buffer = Buffer.alloc(4, 0x21);
    assert.strictEqual((await handle.read(buffer, 1, '1', 0)).bytesRead, 1);
    const result = await handle.read({ buffer, position: 1, offset: 2, length: '1' });
    assert.strictEqual(result.buffer, buffer);
    assert.strictEqual(result.bytesRead, 1);
    assert.strictEqual(buffer.toString(), '!ab!');
    await assert.rejects(handle.read(buffer, 2, '3', 0), { code: 'ERR_OUT_OF_RANGE' });
    for (const op of ['readv', 'writev']) {
      for (const bad of [undefined, 'string', {}, [null], Array(1)]) {
        assert.throws(() => fs[op](handle.fd, bad, unexpected), invalid);
        await assert.rejects(handle[op](bad), invalid);
      }
      assert.throws(() => fs[op]('bad fd', [buffer], unexpected), invalid);
      const vectors = op === 'writev' ? [] : [Buffer.alloc(1)];
      let returned = false;
      await new Promise((resolve, reject) => {
        fs[op](handle.fd, vectors, 0, (err, count, original) => {
          if (err) return reject(err);
          assert(returned);
          assert.strictEqual(count, vectors.length);
          assert.strictEqual(original, vectors);
          resolve();
        });
        returned = true;
      });
    }
    assert.strictEqual(fs.readFileSync(filename, 'utf8'), 'ab');
  } finally {
    const closed = handle.close();
    assert.strictEqual(closes, 1);
    await closed;
  }
  await handle.close();
  assert.strictEqual(closes, 1);
  assert.strictEqual(handle.fd, -1);
  await assert.rejects(handle.read(), { code: 'EBADF' });

  // A producer can refill the same slice once the consumer asks for more.
  function* chunks() {
    const scratch = Buffer.from('.A.');
    const slice = scratch.subarray(1, 2);
    yield slice;
    scratch[1] = 66;
    yield slice;
  }
  async function* asyncChunks() {
    const view = new DataView(new ArrayBuffer(3), 1, 1);
    view.setUint8(0, 65);
    yield view;
    view.setUint8(0, 66);
    yield view;
  }
  for (const source of [chunks, asyncChunks]) {
    for (const op of ['writeFile', 'appendFile']) {
      const append = op === 'appendFile';
      const expected = append ? '+AB' : 'AB';
      for (const flush of [false, true]) {
        fs.writeFileSync(filename, '+');
        await fsp[op](filename, source(), { flush });
        assert.strictEqual(fs.readFileSync(filename, 'utf8'), expected);
      }
      fs.writeFileSync(filename, '+');
      const file = await fsp.open(filename, append ? 'a' : 'w');
      try {
        await file[op](source());
      } finally {
        await file.close();
      }
      assert.throws(() => fs[op + 'Sync'](filename, source()), invalid);
      assert.throws(() => fs[op](filename, source(), unexpected), invalid);
      assert.strictEqual(fs.readFileSync(filename, 'utf8'), expected);
    }
  }
  await require('./fs-cursor-smoke.cjs')(filename);
  await fsp.unlink(filename);
};
