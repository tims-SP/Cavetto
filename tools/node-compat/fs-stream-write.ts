// Spec: docs/specs/node-compat.md
import type {Buffer} from "node:buffer";
import {checkStreamWrite, streamDestroyed, view} from "./fs-write-args.cjs";

type State = {
  readonly destroyed:boolean;
  pos:number|undefined;
  position:number|null;
  bytesWritten:number;
};
type Writer =
  | {method:"write"; write:(chunk:Buffer,position:number|undefined)=>Promise<number>}
  | {method:"writev"; write:(chunks:Buffer[],position:number|undefined)=>Promise<number>};

// The owner selects the provider and its existing byte budget. Reserve pos
// synchronously, even if the descriptor is still opening. Short writes only
// advance the private cursor within that range.
export async function writeStreamChunks(
  owner:State,
  input:readonly NodeJS.ArrayBufferView[],
  limit:number,
  ready:()=>Writer|Promise<Writer>,
) {
  let position=owner.pos;
  let total=0;
  const chunks:Buffer[]=[];
  for (const item of input) {
    // Keep the original byte range even if a subclass shadows length,
    // byteOffset or subarray. Do not concatenate the whole write queue.
    const bytes:Buffer=view(item);
    if (bytes.length) chunks.push(bytes);
    total+=bytes.length;
  }
  if (position!==undefined) owner.pos=position+total;
  const writer=await ready();
  let index=0, retries=0;
  while (index<chunks.length) {
    if (owner.destroyed) throw streamDestroyed(writer.method);
    let requested=0, written=0;
    try {
      if (writer.method==="writev") {
        const batch:Buffer[]=[];
        for (let i=index; i<chunks.length && requested<limit; i++) {
          const piece=chunks[i]!.subarray(0,limit-requested);
          batch.push(piece);
          requested+=piece.length;
        }
        written=await writer.write(batch,position);
      } else {
        const chunk=chunks[index]!;
        requested=Math.min(limit,chunk.length);
        written=await writer.write(requested===chunk.length ? chunk : chunk.subarray(0,requested),position);
      }
    } catch (error) {
      if ((error as NodeJS.ErrnoException)?.code!=="EAGAIN") throw error;
    }
    retries=checkStreamWrite(writer.method,owner.destroyed,written,requested,retries);
    if (!written) continue;
    owner.bytesWritten+=written;
    if (position!==undefined) {
      position+=written;
      owner.position=position;
    }
    while (index<chunks.length && written>=chunks[index]!.length) written-=chunks[index++]!.length;
    if (written && index<chunks.length) chunks[index]=chunks[index]!.subarray(written);
  }
}
