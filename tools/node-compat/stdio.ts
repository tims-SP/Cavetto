// Spec: docs/specs/node-compat.md
// An embedded app has a logger and no attached terminal or interactive stdin.
import {Readable, Writable} from "node:stream";
import {StringDecoder} from "node:string_decoder";
export function stdio() {
  function output(fd: number, write: (text: string) => void) {
    const decoder = new StringDecoder();
    const stream = new Writable({
      write(chunk, _encoding, done) {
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
  return {stdin, stdout: output(1,console.log.bind(console)), stderr: output(2,console.error.bind(console)),
    openStdin: () => stdin.resume()};
}
