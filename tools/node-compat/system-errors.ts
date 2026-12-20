// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";
type Entry = [string,string];
export function systemErrors(source: [number,Entry][], signals: Record<string,number>) {
  const table = new Map(source);
  function lookup(err: number,index: 0 | 1) {
    if (typeof err !== "number") {
      throw Object.assign(new TypeError('The "err" argument must be of type number. Received '+received(err)),
        {code:"ERR_INVALID_ARG_TYPE"});
    }
    if (!Number.isSafeInteger(err) || err >= 0) {
      throw Object.assign(new RangeError('The value of "err" is out of range. It must be a negative integer. Received '+err),
        {code:"ERR_OUT_OF_RANGE"});
    }
    return table.get(err)?.[index] ?? "Unknown system error "+err;
  }
  return {
    getSystemErrorName: (err: number)=>lookup(err,0),
    getSystemErrorMessage: (err: number)=>lookup(err,1),
    getSystemErrorMap: ()=>new Map(source.map(([k,[name,message]])=>[k,[name,message] as Entry])),
    convertProcessSignalToExitCode(signal: string) {
      if (typeof signal!=="string" || !Object.hasOwn(signals,signal)) {
        throw Object.assign(new TypeError("The argument 'signalCode' must be one of: "+
          Object.keys(signals).map(k=>"'"+k+"'").join(", ")+". Received "+received(signal)),
          {code:"ERR_INVALID_ARG_VALUE"});
      }
      return 128 + signals[signal]!;
    },
  };
}
