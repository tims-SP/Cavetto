// Spec: docs/specs/node-compat.md
// Registered by the native fs implementation only. Use its private brand,
// never an object-supplied fd, to validate ownership ahead of worker startup.
import {DomError} from "./dom-exception.ts";
import type {FileHandle} from "node:fs/promises";
type Codec = {
  fd(value:unknown): number | undefined;
  move(value:object): FileHandle;
  probe(value:FileHandle): Promise<boolean>;
};
let files: Codec | undefined;
export function registerFiles(codec:Codec) { files = codec; }
export function transferFd(value:unknown) { return files?.fd(value); }
export function requireFileTransfer(value:object) {
  if(transferFd(value)!==undefined) throw new DomError("FileHandle must be listed in transferList","DataCloneError");
}
export function moveFile(value:object) { return files!.move(value); }
// Only a parent-held handle can check the current cursor. No offset or
// descriptor is supplied by the Worker.
export function probeFile(value:FileHandle) {
  if (!files) throw new Error("FileHandle provider unavailable");
  return files.probe(value);
}
