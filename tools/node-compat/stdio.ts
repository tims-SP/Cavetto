// Spec: docs/specs/node-compat.md
// Default embedded apps have a logger and no interactive descriptors.
import {rpc, taskSync} from "./bridge.cjs";
import {attachTerminal} from "./tty-output.ts";
import {WriteStream} from "./tty.ts";
import {Readable, Writable} from "node:stream";
import {StringDecoder} from "node:string_decoder";

// Poll the same stream objects used by fd_read / fd_write. A replacement
// stream must not inherit the embedded input's EOF or an operator's handle.
const sources = new WeakMap<object, "empty" | "logger" | 1 | 2>();
export function standardReadiness(fd: number): "ready" | "pending" | "eof" | "error" {
  if (fd === 0) {
    const input = process.stdin;
    if (input.errored) return "error";
    if (input.readableLength > 0) return "ready";
    // The embedded source returns EOF on its first read. Polling it must
    // neither consume a byte nor trigger read(), resume() or a data event.
    if (input.readableEnded || sources.get(input) === "empty") return "eof";
    return input.destroyed ? "error" : "pending";
  }
  const output = fd === 1 ? process.stdout : process.stderr;
  if (output.errored || output.destroyed || output.writableEnded) return "error";
  if (!output.writable || output.writableNeedDrain) return "pending";
  const source = sources.get(output);
  if (source === "logger") return "ready";
  if (source === 1 || source === 2) {
    return taskSync("fs.fd.outputReady", [source]) === true ? "ready" : "pending";
  }
  return "pending";
}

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
  if (terminal) attachTerminal({
    write: chunk => writeDescriptor(2,chunk),
    size: () => rpc("entry_tty_size"),
  });
  function output(fd: 1 | 2, write: (text: string) => void) {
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
    sources.set(stream,piped ? fd : "logger");
    return Object.assign(stream, {fd});
  }
  const stdin = Object.assign(new Readable({read() { this.push(null); }}), {fd:0});
  sources.set(stdin,"empty");
  const stderr = terminal ? new WriteStream(2) : output(2,console.error.bind(console));
  if (terminal) sources.set(stderr,2);
  return {stdin, stdout: output(1,console.log.bind(console)), stderr,
    openStdin: () => stdin.resume()};
}
