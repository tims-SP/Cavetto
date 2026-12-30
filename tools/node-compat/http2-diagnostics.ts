// Spec: docs/specs/node-compat.md
import {errorMonitor} from "node:events";
import type {Duplex} from "node:stream";
import {channel} from "./diagnostics.ts";

// The HTTP/2 stream can be closed before Duplex has destroyed its buffers.
// A reset can instead destroy the Duplex before either half finishes.
export function trackStream(
  stream:Duplex & {rstCode?:number;closedByUser?:boolean},
  side:"client"|"server",
  isClosing=()=>stream.closedByUser===true,
) {
  const closeChannel=channel("http2."+side+".stream.close");
  const errorChannel=channel("http2."+side+".stream.error");
  let closed=false;
  // Explicit close marks the stream before 'aborted', then publishes after
  // starting the shutdown. The Duplex may still have buffered input.
  Object.defineProperty(stream,"closed",{configurable:true,get:()=>closed || stream.destroyed || isClosing()});
  function close() {
    if(closed) return;
    closed=true;
    stream.rstCode ??= 0;
    if(closeChannel.hasSubscribers) closeChannel.publish({stream});
  }
  function finishHalf() {
    if(stream.readableEnded && stream.writableFinished) close();
  }
  stream.once("end",finishHalf);
  stream.once("finish",finishHalf);
  stream.once("close",close);
  stream.on(errorMonitor,(error:Error)=>{
    close();
    if(errorChannel.hasSubscribers) errorChannel.publish({stream,error});
  });
  return close;
}
