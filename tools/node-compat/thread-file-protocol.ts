// Spec: docs/specs/node-compat.md
// A ticket is local to one worker. No host descriptor or pathname crosses the channel.
export type FileTicket={file:true;id:number;fd:number};
export type FileMetadata = Record<string,number|string|boolean>;
export type FileOperation =
  | {op:"stat";bigint:boolean}
  | {op:"truncate";length:number}
  | {op:"utimes";atime:number;mtime:number}
  | {op:"chmod";mode:number}
  | {op:"chown";uid:number;gid:number}
  | {op:"read";length:number;position:number|null}
  | {op:"write";data:string;position:number|null}
  | {op:"sync"|"datasync"|"close"|"probe"};
export type FileRequest={kind:"file";id:number;request:number} & FileOperation;
export type FileReply={kind:"file";request:number;metadata?:FileMetadata;more?:boolean;data?:string;bytesWritten?:number;error?:string};
export const fileChunk=24*1024;
export const fileInflight=8;
