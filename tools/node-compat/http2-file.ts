// Spec: docs/specs/node-compat.md
// Stream through the same scoped file provider as node:fs. A path owns its
// descriptor, while a caller-supplied descriptor or FileHandle remains open.
import type {PathLike, Stats} from "node:fs";
import type {FileHandle} from "node:fs/promises";
import type {Duplex} from "node:stream";
import {inspect} from "node:util";
import {received} from "./argument-errors.ts";
import {Buffer} from "node:buffer";

type Fields=Record<string,string|number|string[]>;
type Output=Duplex & {headersSent:boolean;respond(headers:Fields):void};
type Options={
  offset?:number;
  length?:number;
  statCheck?:(stat:Stats,headers:Fields,range?:{offset:number;length:number})=>boolean|void;
  onError?:(error:Error)=>void;
};
type Descriptor=number|FileHandle;
export interface FileMethods {
  respondWithFile(path:PathLike,headers?:Fields,options?:Options):void;
  respondWithFD(fd:Descriptor,headers?:Fields,options?:Options):void;
}

function fail(code:string,message:string) { return Object.assign(new Error(message),{code}); }

export function fileMethods(stream:Output,headRequest:boolean):FileMethods {
  function send(source:PathLike|Descriptor,owned:boolean,fields:Fields={},options:Options={}) {
    const fs:typeof import("node:fs")=require("./fs.cjs");
    if(stream.destroyed) throw fail("ERR_HTTP2_INVALID_STREAM","The stream has been destroyed");
    if(stream.headersSent) throw fail("ERR_HTTP2_HEADERS_SENT","Response has already been initiated.");
    if(!owned && typeof source!=="number" && (typeof source!=="object" || !source || !("fd" in source) || typeof source.fd!=="number")) {
      throw Object.assign(new TypeError('The "fd" argument must be of type number or an instance of FileHandle. Received '+received(source)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    const headers:Fields=Object.assign(Object.create(null),fields);
    const status=Number(headers[":status"]??200);
    if(headRequest || [204,205,304].includes(status)) throw fail("ERR_HTTP2_PAYLOAD_FORBIDDEN",
      "Responses with "+status+" status must not have a payload");
    for(const key of ["offset","length","statCheck","onError"] as const) {
      const value=options[key];
      if(value===undefined) continue;
      if(key==="offset" || key==="length" ? Number.isSafeInteger(value) : typeof value==="function") continue;
      throw Object.assign(new TypeError("The property 'options."+key+"' is invalid. Received "+inspect(value)),
        {code:"ERR_INVALID_ARG_VALUE"});
    }
    let fd:number|undefined;
    let finished=false;
    let busy=false;
    let responded=false;
    function finish(error?:Error|null) {
      if(finished) return;
      finished=true;
      stream.off("close",cancel);
      function complete(closeError?:Error|null) {
        const reason=error??closeError;
        if(stream.destroyed) return;
        if(reason) {
          if(options.onError && !stream.headersSent) options.onError.call(stream,reason);
          else stream.destroy(reason);
        } else if(responded && !stream.writableEnded) stream.end();
      }
      if(owned && fd!==undefined) fs.close(fd,complete);
      else complete();
    }
    function cancel() { if(!busy) finish(); }
    function ready(err:Error|null,descriptor:number) {
      busy=false;
      if(err) {
        if(err instanceof Error && "code" in err && err.code==="EISDIR") return finish(fail("ERR_HTTP2_SEND_FILE","Directories cannot be sent"));
        if(owned && "code" in err && err.code==="ENOENT") return finish(fail("ENOENT","ENOENT: no such file or directory, open '"+String(source)+"'"));
        return finish(err);
      }
      fd=descriptor;
      if(stream.destroyed) return finish();
      // A caller-owned descriptor without statCheck sends the head first.
      // A subsequent read failure resets the stream on both endpoints.
      if(!owned && !options.statCheck) return transfer();
      busy=true;
      fs.fstat(descriptor,(error,stat)=>{
        busy=false;
        if(error || stream.destroyed) return finish(error);
        transfer(stat);
      });
      function transfer(stat?:Stats) {
        if(stat?.isDirectory()) return finish(fail("ERR_HTTP2_SEND_FILE","Directories cannot be sent"));
        let offset=options.offset??0;
        let remaining:number;
        try {
          const range={offset,length:options.length??-1};
          const checked=!stat ? undefined : owned ? options.statCheck?.call(stream,stat,headers) :
            options.statCheck?.call(stream,stat,headers,range);
          if(checked===false || stream.headersSent || stream.destroyed) return finish();
          offset=!owned && stat ? range.offset|0 : range.offset;
          const length=!owned && stat ? range.length|0 : range.length;
          if(offset < -1) throw fail("ERR_OUT_OF_RANGE","File position must be at least -1");
          remaining=owned && stat ? Math.max(0,stat.size-Math.max(0,offset)) : Infinity;
          if(length>=0) remaining=Math.min(remaining,length);
          if(owned) headers["content-length"]=remaining;
          for(const key of Object.keys(headers)) {
            if(key.startsWith(":") && key!==":status") throw fail("ERR_HTTP2_INVALID_PSEUDOHEADER","Invalid pseudoheader "+key);
          }
          stream.respond(headers);
          responded=true;
        } catch(e) { return finish(e instanceof Error ? e : new Error(String(e))); }
        function next(writeError?:Error|null) {
          if(writeError || !remaining || stream.destroyed || stream.writableEnded) return finish(writeError);
          const chunk=Buffer.allocUnsafe(Math.min(16384,remaining));
          busy=true;
          try {
            fs.read(descriptor,chunk,0,chunk.length,offset,(err,n)=>{
              busy=false;
              if(err) return finish(fail("ERR_HTTP2_STREAM_ERROR","Stream closed with error code NGHTTP2_INTERNAL_ERROR"));
              if(!n || stream.destroyed) return finish();
              if(offset!==-1) offset+=n;
              remaining-=n;
              try { stream.write(chunk.subarray(0,n),next); }
              catch(e) { finish(e instanceof Error ? e : new Error(String(e))); }
            });
          } catch(e) {
            busy=false;
            finish(e instanceof Error ? e : new Error(String(e)));
          }
        }
        next();
      }
    }
    stream.once("close",cancel);
    busy=true;
    if(owned) fs.open(source as PathLike,"r",ready);
    else ready(null,typeof source==="number"?source:(source as FileHandle).fd);
  }
  return {
    respondWithFile(path,headers,options) { send(path,true,headers,options); },
    respondWithFD(fd,headers,options) { send(fd,false,headers,options); },
  };
}
