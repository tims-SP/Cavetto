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
export class DomError extends Error {
  #name:string;
  #message:string;
  constructor(message="",init:string|Init="Error") {
    super();
    this.#message=`${message}`;
    if(init && typeof init==="object") {
      this.#name=String(init.name);
      if("cause" in init) Object.defineProperty(this,"cause",{value:init.cause,configurable:true,writable:true});
    } else this.#name=`${init}`;
  }
  override get message(){return this.#message;}
  override get name(){return this.#name;}
  get code(){return codes.get(this.#name)??0;}
  get [Symbol.toStringTag](){return "DOMException";}
  static branded(value:unknown):value is DomError {
    return !!value && typeof value==="object" && #name in value;
  }
}
Object.defineProperty(DomError,"name",{value:"DOMException",configurable:true});
for(const key of ["message","name","code"]) Object.defineProperty(DomError.prototype,key,{enumerable:true});
for(let i=1;i<names.length;i++) {
  codes.set(names[i]+"Error",i);
  for(const owner of [DomError,DomError.prototype]) Object.defineProperty(owner,constantNames[i]+"_ERR",{value:i,enumerable:true});
}
