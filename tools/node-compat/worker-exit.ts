// Spec: docs/specs/node-compat.md
// A worker exit stops the current entry without terminating the host process.
const exitSignal=Object.freeze({});
let exiting=false;
let status=0;
export function hasExited(){return exiting}
export function exitCode(){
  return exiting?status:Number(process.exitCode??0)&255;
}
export function exit(code:unknown=process.exitCode??0):never{
  if(typeof code==="string"&&code.trim()!=="")code=Number(code);
  if(typeof code!=="number")throw Object.assign(new TypeError("Expected an integer exit code"),{code:"ERR_INVALID_ARG_TYPE"});
  if(!Number.isSafeInteger(code))throw Object.assign(new RangeError("Invalid exit code"),{code:"ERR_OUT_OF_RANGE"});
  if(!exiting){
    exiting=true;
    status=code&255;
    process.exitCode=code;
    process.emit("exit",status);
  }
  throw exitSignal;
}
export function runEntry(action:()=>void){
  if(exiting)return;
  try{action()}catch(e){if(e!==exitSignal)throw e}
}
