// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {once} from "node:events";
import {test} from "node:test";
import {StdioReader, StdioWriter, type StdioFrame} from "./worker-stdio.ts";

for (const channel of ["stdin", "stdout", "stderr"] as const) {
  test(channel + " waits for consumption before sending the next frame", async () => {
    const frames: StdioFrame[] = [];
    const writer = new StdioWriter(channel, frame => {
      frames.push(frame);
      return true;
    });
    const credits: StdioFrame[] = [];
    const reader = new StdioReader(channel, frame => {
      credits.push(frame);
      return true;
    });
    const payload = Buffer.alloc(96 * 1024, 31);
    let completed = 0;
    const finished = once(writer, "finish");
    writer.write(payload, () => completed++);
    writer.end();
    for (let i = 0; i < 4; i++) {
      assert.equal(frames.length, 1);
      assert.equal(completed, 0);
      reader.receive(frames.shift()!);
      if (i === 2) {
        assert.equal(credits.length, 0);
        assert.deepEqual(reader.read(), payload.subarray(0, 72 * 1024));
      }
      assert.deepEqual(credits.shift(), {kind: "stdio", channel, ack: true});
      writer.acknowledge();
    }
    await finished;
    assert.equal(completed, 1);
    assert.deepEqual(frames, [{kind: "stdio", channel, end: true}]);
    reader.receive(frames[0]!);
    assert.deepEqual(reader.read(), payload.subarray(72 * 1024));
    assert.equal(reader.waiting, false);
  });
}

test("closing a worker settles outstanding stdin and ignores a late acknowledgement", async () => {
  let frames = 0;
  const writer = new StdioWriter("stdin", () => {
    frames++;
    return true;
  });
  const result = new Promise<unknown>(resolve => writer.write("waiting", resolve));
  writer.disconnect();
  writer.acknowledge();
  assert.equal((await result as NodeJS.ErrnoException).code, "EPIPE");
  assert.equal(frames, 1);
});

test("a disconnected receiver fails the write instead of consuming it", async () => {
  const writer = new StdioWriter("stdin", () => false);
  const failed = once(writer, "error");
  writer.write("gone");
  const [error] = await failed;
  assert.equal(error.code, "EPIPE");
});
