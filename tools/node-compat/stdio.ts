// Spec: docs/specs/node-compat.md
// Default embedded apps have a logger and no interactive descriptors.
import {rpc, taskSync} from "./bridge.cjs";
import {attachTerminal} from "./tty-output.ts";
import {WriteStream} from "./tty.ts";
import {Readable, Writable} from "node:stream";
import {StringDecoder} from "node:string_decoder";
export function stdio() {
  const piped = rpc("entry_piped");
  const terminal = !piped && rpc("entry_tty") === 2;
  function writeDescriptor(fd: number, chunk: Uint8Array) {
    for (let offset=0; offset<chunk.length;) {
      const n = taskSync("fs.fd.write",[fd,null],chunk.subarray(offset));
      if (!Number.isInteger(n) || n<=0) throw new Error("Incomplete descriptor write");
      offset+=n;
    }
  }
  if (terminal) attachTerminal(chunk => writeDescriptor(2,chunk));
  function output(fd: number, write: (text: string) => void) {
    const decoder = new StringDecoder();
    const stream = new Writable({
      write(chunk, _encoding, done) {
        // Preserve bytes across split UTF-8 sequences and non-text writes.
        // Only the operator-selected child has these two handles.
        if (piped) {
          try {
            writeDescriptor(fd,chunk);
          } catch (error) {
            done(error instanceof Error ? error : new Error(String(error)));
            return;
          }
          done();
          return;
        }
        const text = decoder.write(chunk);
        if (text) write(text.endsWith("\n") ? text.slice(0, -1) : text);
        done();
      },
      final(done) {
        const text = decoder.end();
        if (text) write(text);
        done();
      },
    });
    return Object.assign(stream, {fd});
  }
  const stdin = Object.assign(new Readable({read() { this.push(null); }}), {fd:0});
  return {stdin, stdout: output(1,console.log.bind(console)), stderr: terminal ? new WriteStream(2) : output(2,console.error.bind(console)),
    openStdin: () => stdin.resume()};
}
