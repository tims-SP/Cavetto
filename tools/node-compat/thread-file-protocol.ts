// Spec: docs/specs/node-compat.md
// A ticket is local to one worker. No host descriptor or pathname crosses the channel.
export type FileTicket={file:true;id:number;fd:number};
export type FileRequest={kind:"file";id:number;request:number} & (
  {op:"read";length:number;position:number|null} | {op:"close"}
);
export type FileReply={kind:"file";request:number;data?:string;error?:string};
export const fileChunk=24*1024;
