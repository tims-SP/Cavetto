// Spec: docs/specs/node-compat.md
// These keys only index a per-worker table in the owner realm. Neither
// descriptor numbers nor application messages can address native handles.
import type {FileTicket} from "./thread-file-protocol.ts";
import type {Payload} from "./worker-data.ts";
export type Address = string | {address:string; port:number; family:string};
export type Ticket = {id:number; fd:number; address:Address};
export type Transfer = {kind:"bindings"; tickets:(Ticket|FileTicket)[]; data:Payload};
export type Returned = {kind:"returnBindings"; ids:number[]; data:Payload};
export type NetRequest = {kind:"net"; id:number} & (
  {op:"release"|"close"|"read"|"destroy"|"end"|"ref"|"unref"} |
  {op:"listen";referenced?:false} |
  {op:"write"; bytes:string}
);
export type NetReply = {kind:"net";id:number} & (
  {event:"listening"|"close"|"end"|"written"|"finished"} |
  {event:"connection"; socket:number; local:Address|null; remote:Address|null} |
  {event:"data";bytes:string} |
  {event:"error";message:string;code:string}
);
export const chunkLimit=24*1024;
