// Spec: docs/specs/node-compat.md
// Capture once inside the prebundled Worker. No public module re-exports this.
import type {Result} from "./command-options";
type Control = {
  (op:"keys"|"buffers"): unknown[];
  (op:"post"|"service", message:string): boolean;
  (op:"post_clone", message:unknown, remaining:number, ...transfer:ArrayBuffer[]): number;
  (op:"post_port_clone", message:unknown, remaining:number, endpoint:number, ...transfer:ArrayBuffer[]): number;
  (op:"receive"): {message:unknown}|undefined;
  (op:"receive",endpoint:number): unknown;
  (op:"env", message:string): unknown;
  (op:"entry_spawn_sync", message:string): Result;
  (op:"cpu"): {kind:"cpu";user:number;system:number};
};
const host=globalThis as typeof globalThis & {__cavettoThreadControl?:Control};
const channel=host.__cavettoThreadControl;
delete host.__cavettoThreadControl;
if(!channel) throw new Error("Worker channel unavailable");
export const control:Control=channel;
