// Spec: docs/specs/node-compat.md
const buffer = require("buffer");
const {TextEncoderStream, TextDecoderStream} = require("./text-encoding.ts");
// Use the same constructors as Blob.stream() and the Node stream adapters.
const codecs = require("./web-codec.ts");
const {streams, ReadableStreamTee} = require("./web-streams.ts");
const web = {...streams, TextEncoderStream, TextDecoderStream,
  CompressionStream: codecs.CompressionStream, DecompressionStream: codecs.DecompressionStream};
const binary = require("./binary.ts");
Object.assign(globalThis, web, {Blob: binary.Blob, File: binary.File});
web.ReadableStreamTee = ReadableStreamTee;
Object.assign(buffer, binary, {atob: globalThis.atob, btoa: globalThis.btoa});
module.exports = {web,binary};
