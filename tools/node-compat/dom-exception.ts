// Spec: docs/specs/node-compat.md
const names=["","IndexSize","DOMStringSize","HierarchyRequest","WrongDocument","InvalidCharacter",
  "NoDataAllowed","NoModificationAllowed","NotFound","NotSupported","InUseAttribute","InvalidState",
  "Syntax","InvalidModification","Namespace","InvalidAccess","Validation","TypeMismatch","Security",
  "Network","Abort","URLMismatch","QuotaExceeded","Timeout","InvalidNodeType","DataClone"];
const constantNames=["","INDEX_SIZE","DOMSTRING_SIZE","HIERARCHY_REQUEST","WRONG_DOCUMENT","INVALID_CHARACTER",
  "NO_DATA_ALLOWED","NO_MODIFICATION_ALLOWED","NOT_FOUND","NOT_SUPPORTED","INUSE_ATTRIBUTE","INVALID_STATE",
  "SYNTAX","INVALID_MODIFICATION","NAMESPACE","INVALID_ACCESS","VALIDATION","TYPE_MISMATCH","SECURITY",
  "NETWORK","ABORT","URL_MISMATCH","QUOTA_EXCEEDED","TIMEOUT","INVALID_NODE_TYPE","DATA_CLONE"];
const codes=new Map<string,number>();
type Init={name?:string,cause?:unknown};
type DomErrorState={name:string,message:string};
const states=new WeakMap<object,DomErrorState>();
function readState(receiver:object):DomErrorState {
  const state=states.get(receiver);
  if(state!==undefined) return state;
  const code="ERR_INVALID_THIS";
  const error=new TypeError('Value of "this" must be of DOMException');
  Object.defineProperty(error,"toString",{
    value:function toString(this:Error){return `${this.name} [${code}]: ${this.message}`;},
    configurable:true,writable:true
  });
  throw Object.assign(error,{code});
}
export interface DomError extends Omit<Error,"name"|"message"> {}
export class DomError {
  declare readonly [Symbol.toStringTag]:string;
  constructor(message="",init:string|Init="Error") {
    const instance=Object.setPrototypeOf(new Error(),new.target.prototype) as DomError;
    const options=init && typeof init==="object" ? init : undefined;
    const name=options===undefined ? init : options.name;
    states.set(instance,{message:`${message}`,name:`${name}`});
    if(options!==undefined && "cause" in options) {
      Object.defineProperty(instance,"cause",{value:options.cause,configurable:true,writable:true});
    }
    return instance;
  }
  get message(){return readState(this).message;}
  get name(){return readState(this).name;}
  get code(){return codes.get(readState(this).name)??0;}
  static branded(value:unknown):value is DomError {
    return value!==null && typeof value==="object" && states.has(value);
  }
}
Object.setPrototypeOf(DomError.prototype,Error.prototype);
Object.defineProperty(DomError,"name",{value:"DOMException",configurable:true});
Object.defineProperty(DomError.prototype,Symbol.toStringTag,{value:"DOMException",configurable:true});
for(const key of ["message","name","code"]) Object.defineProperty(DomError.prototype,key,{enumerable:true});
for(let i=1;i<names.length;i++) {
  if(i!==2 && i!==6 && i!==16) codes.set(names[i]+"Error",i);
  for(const owner of [DomError,DomError.prototype]) Object.defineProperty(owner,constantNames[i]+"_ERR",{value:i,enumerable:true});
}
