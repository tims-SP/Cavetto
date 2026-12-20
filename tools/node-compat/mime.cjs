// Spec: docs/specs/node-compat.md. Use the WHATWG parser and serializer;
// expose Node's live parameter view and coded syntax errors.
const Mime=require('whatwg-mimetype');
const backing=new WeakMap();
function syntax(e){
 const error=Object.assign(TypeError(e.message),{code:'ERR_INVALID_MIME_SYNTAX'});
 Object.defineProperty(error,'toString',{value(){return this.name+' ['+this.code+']: '+this.message}});
 throw error;
}
class MIMEParams {
 constructor(){backing.set(this,new Mime('text/plain'))}
 get(key){return backing.get(this).parameters.get(key)??null}
 has(key){return backing.get(this).parameters.has(key)}
 set(key,value){
  const name=String(key),text=String(value);
  if(!name)syntax(TypeError('Invalid MIME parameter name'));
  try{backing.get(this).parameters.set(name,text)}catch(e){syntax(e)}
 }
 delete(key){backing.get(this).parameters.delete(key)}
 entries(){return backing.get(this).parameters.entries()}
 keys(){return backing.get(this).parameters.keys()}
 values(){return backing.get(this).parameters.values()}
 [Symbol.iterator](){return this.entries()}
 toString(){const m=backing.get(this);return m.toString().slice(m.essence.length+1)}
 toJSON(){return this.toString()}
}
class MIMEType {
 #mime;
 #params;
 constructor(input){
  const text=String(input);
  try{this.#mime=new Mime(text)}catch(e){syntax(e)}
  this.#params=new MIMEParams();
  backing.set(this.#params,this.#mime);
 }
 static parse(input){const text=String(input);return Mime.parse(text)?new MIMEType(text):null}
 get type(){return this.#mime.type}
 set type(value){const text=String(value);try{this.#mime.type=text}catch(e){syntax(e)}}
 get subtype(){return this.#mime.subtype}
 set subtype(value){const text=String(value);try{this.#mime.subtype=text}catch(e){syntax(e)}}
 get essence(){return this.#mime.essence}
 get params(){return this.#params}
 toString(){return this.#mime.toString()}
 toJSON(){return this.toString()}
}
module.exports={MIMEType,MIMEParams};
